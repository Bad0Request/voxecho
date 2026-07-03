//! Захват аудио через cpal, ресемплинг в 16kHz mono i16, RMS для waveform,
//! VAD-логика авто-остановки (webrtc-vad / libfvad).

use anyhow::Context;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use webrtc_vad::{SampleRate, Vad, VadMode};

pub const TARGET_RATE: u32 = 16_000;
const FRAME_MS: usize = 30; // VAD принимает фреймы 10/20/30 мс
const FRAME_SAMPLES: usize = TARGET_RATE as usize * FRAME_MS / 1000; // 480
const SILENCE_STOP_MS: u64 = 1500; // тишина -> авто-стоп
const MAX_RECORD_SECS: u64 = 60; // защита от зависшего хоткея

#[derive(Debug)]
pub enum AudioEvent {
    /// Нормированная громкость 0.0..1.0 текущего фрейма (для waveform)
    Level(f32),
    /// Запись завершена, PCM 16kHz mono i16
    Finished(Vec<i16>),
    Error(String),
}

pub struct RecordingSession {
    stop: Arc<AtomicBool>,
}

impl RecordingSession {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// Стартует запись в отдельном потоке. `vad_auto_stop` = false для push-to-talk
/// (остановка только по push-stop или 60с лимиту).
pub fn start_recording(vad_auto_stop: bool, events: Sender<AudioEvent>) -> RecordingSession {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    std::thread::spawn(move || {
        if let Err(e) = record_loop(vad_auto_stop, &events, stop_thread) {
            let _ = events.send(AudioEvent::Error(format!("{e:#}")));
        }
    });
    RecordingSession { stop }
}

fn record_loop(
    vad_auto_stop: bool,
    events: &Sender<AudioEvent>,
    stop: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .context("нет входного аудиоустройства (микрофона)")?;
    let supported = device
        .default_input_config()
        .context("не удалось получить конфигурацию микрофона")?;
    let in_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    let stream_config: cpal::StreamConfig = supported.clone().into();

    // Callback cpal шлёт сырые чанки в канал; обработка — в этом потоке.
    let (raw_tx, raw_rx): (Sender<Vec<f32>>, Receiver<Vec<f32>>) = std::sync::mpsc::channel();
    let err_fn = |e| eprintln!("[audio] ошибка потока: {e}");

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[f32], _| {
                    let _ = tx.send(data.to_vec());
                },
                err_fn,
                None,
            )?
        }
        cpal::SampleFormat::I16 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[i16], _| {
                    let _ = tx.send(data.iter().map(|s| *s as f32 / 32768.0).collect());
                },
                err_fn,
                None,
            )?
        }
        cpal::SampleFormat::U16 => {
            let tx = raw_tx.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[u16], _| {
                    let _ = tx.send(
                        data.iter()
                            .map(|s| (*s as f32 - 32768.0) / 32768.0)
                            .collect(),
                    );
                },
                err_fn,
                None,
            )?
        }
        other => anyhow::bail!("неподдерживаемый формат сэмплов: {other:?}"),
    };
    drop(raw_tx); // остаётся только копия внутри callback
    stream.play().context("не удалось запустить захват аудио")?;

    let mut vad = Vad::new_with_rate_and_mode(SampleRate::Rate16kHz, VadMode::Aggressive);
    let step = in_rate as f64 / TARGET_RATE as f64; // шаг линейного ресемплинга
    let mut mono_in: Vec<f32> = Vec::new(); // моно-буфер на входной частоте
    let mut resample_pos: f64 = 0.0;
    let mut pending: Vec<i16> = Vec::new(); // 16k-сэмплы, ещё не набравшие полный VAD-фрейм
    let mut pcm: Vec<i16> = Vec::new(); // итоговая запись

    // Авто-стоп считаем только после первого голосового фрейма: иначе пауза,
    // пока пользователь набирает воздух перед фразой, обрывала бы запись.
    let mut voice_started = false;
    let mut silence_ms: u64 = 0;
    let started = Instant::now();

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if started.elapsed().as_secs() >= MAX_RECORD_SECS {
            eprintln!("[audio] достигнут лимит {MAX_RECORD_SECS}с — принудительная остановка");
            break;
        }

        let chunk = match raw_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };

        // downmix каналов в моно
        mono_in.extend(
            chunk
                .chunks(channels.max(1))
                .map(|f| f.iter().sum::<f32>() / channels.max(1) as f32),
        );

        // линейный ресемплинг in_rate -> 16kHz
        while (resample_pos as usize) + 1 < mono_in.len() {
            let i = resample_pos as usize;
            let frac = resample_pos - i as f64;
            let s = mono_in[i] as f64 * (1.0 - frac) + mono_in[i + 1] as f64 * frac;
            pending.push((s.clamp(-1.0, 1.0) * 32767.0) as i16);
            resample_pos += step;
        }
        let consumed = (resample_pos as usize).min(mono_in.len());
        mono_in.drain(..consumed);
        resample_pos -= consumed as f64;

        // обрабатываем полные VAD-фреймы (30 мс)
        while pending.len() >= FRAME_SAMPLES {
            let frame: Vec<i16> = pending.drain(..FRAME_SAMPLES).collect();

            let rms = (frame
                .iter()
                .map(|s| (*s as f64) * (*s as f64))
                .sum::<f64>()
                / frame.len() as f64)
                .sqrt()
                / 32768.0;
            // лёгкая компрессия, чтобы тихая речь была видна на waveform
            let level = (rms.sqrt() * 2.0).min(1.0) as f32;
            let _ = events.send(AudioEvent::Level(level));

            let is_voice = vad.is_voice_segment(&frame).unwrap_or(false);
            if is_voice {
                voice_started = true;
                silence_ms = 0;
            } else if voice_started {
                silence_ms += FRAME_MS as u64;
            }
            pcm.extend_from_slice(&frame);

            if vad_auto_stop && voice_started && silence_ms >= SILENCE_STOP_MS {
                eprintln!("[audio] тишина {SILENCE_STOP_MS}мс — авто-остановка");
                stop.store(true, Ordering::SeqCst);
            }
        }
    }

    drop(stream); // останавливаем захват
    events
        .send(AudioEvent::Finished(pcm))
        .context("контроллер недоступен")?;
    Ok(())
}
