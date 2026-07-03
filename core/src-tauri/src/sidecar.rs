//! Управление Python-sidecar-ом (faster-whisper): спавн, мониторинг с
//! перезапуском (экспоненциальный backoff 1s→10s), клиент unix-сокета STT.

use anyhow::Context;
use base64::Engine;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::config::{self, SttConfig};

pub struct SidecarManager {
    stt: RwLock<SttConfig>,
    restart_requested: AtomicBool,
}

impl SidecarManager {
    pub fn new(stt: SttConfig) -> Arc<Self> {
        Arc::new(Self {
            stt: RwLock::new(stt),
            restart_requested: AtomicBool::new(false),
        })
    }

    /// Новые STT-настройки (модель/устройство) — sidecar будет перезапущен.
    pub fn update_config(&self, stt: SttConfig) {
        *self.stt.write().unwrap() = stt;
        self.restart_requested.store(true, Ordering::SeqCst);
    }

    /// Фоновый цикл: держит sidecar живым, перезапускает при падении
    /// с экспоненциальной задержкой (1s, 2s, 4s, максимум 10s).
    pub fn run_monitor(self: Arc<Self>) {
        std::thread::spawn(move || {
            let mut backoff = Duration::from_secs(1);
            loop {
                let stt = self.stt.read().unwrap().clone();
                let mut child = match spawn_sidecar(&stt) {
                    Ok(c) => {
                        eprintln!("[sidecar] запущен (model={}, device={})", stt.model, stt.device);
                        c
                    }
                    Err(e) => {
                        eprintln!("[sidecar] не удалось запустить: {e:#}; повтор через {backoff:?}");
                        std::thread::sleep(backoff);
                        backoff = (backoff * 2).min(Duration::from_secs(10));
                        continue;
                    }
                };
                let started = Instant::now();

                // следим за процессом
                loop {
                    if self.restart_requested.swap(false, Ordering::SeqCst) {
                        eprintln!("[sidecar] настройки изменились — перезапуск");
                        let _ = child.kill();
                        let _ = child.wait();
                        backoff = Duration::from_secs(1);
                        break;
                    }
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            eprintln!("[sidecar] процесс завершился ({status}); перезапуск через {backoff:?}");
                            std::thread::sleep(backoff);
                            backoff = (backoff * 2).min(Duration::from_secs(10));
                            break;
                        }
                        Ok(None) => {
                            // прожил минуту — считаем стабильным, сбрасываем backoff
                            if started.elapsed() > Duration::from_secs(60) {
                                backoff = Duration::from_secs(1);
                            }
                            std::thread::sleep(Duration::from_millis(500));
                        }
                        Err(e) => {
                            eprintln!("[sidecar] ошибка try_wait: {e}");
                            std::thread::sleep(Duration::from_secs(1));
                        }
                    }
                }
            }
        });
    }
}

/// Поиск stt_sidecar.py: env → рядом с бинарником (dev-режим) → ~/.local/share/voxecho.
fn sidecar_script() -> anyhow::Result<PathBuf> {
    if let Ok(p) = std::env::var("VOXECHO_SIDECAR") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Ok(p);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        // target/release/voxecho-core -> корень workspace -> sidecar/
        for up in 1..=4 {
            let mut base = exe.clone();
            for _ in 0..up {
                base = base.parent().map(PathBuf::from).unwrap_or(base);
            }
            candidates.push(base.join("sidecar/stt_sidecar.py"));
        }
    }
    candidates.push(config::data_dir().join("stt_sidecar.py"));
    candidates
        .into_iter()
        .find(|p| p.exists())
        .context("stt_sidecar.py не найден (см. README: установка sidecar)")
}

/// Python: venv приложения, если создан по README, иначе системный python3.
fn python_bin() -> PathBuf {
    let venv = config::data_dir().join("venv/bin/python");
    if venv.exists() {
        venv
    } else {
        PathBuf::from("python3")
    }
}

fn spawn_sidecar(stt: &SttConfig) -> anyhow::Result<Child> {
    let script = sidecar_script()?;
    std::fs::create_dir_all(config::data_dir())?;
    Command::new(python_bin())
        .arg(&script)
        .env("VOXECHO_MODEL", &stt.model)
        .env("VOXECHO_DEVICE", &stt.device)
        .env("VOXECHO_STT_SOCK", config::stt_socket_path())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit()) // ошибки sidecar видно в логах основного процесса
        .spawn()
        .context("не удалось запустить python3")
}

/// Синхронная транскрибация: отправляет PCM (16kHz mono i16) в sidecar.
/// `task`: "transcribe" — текст на языке речи; "translate" — перевод на английский
/// (встроенная задача whisper, отдельная модель не нужна).
/// Модель может ещё загружаться после старта/перезапуска — подключение с ретраями.
pub fn transcribe(audio: &[i16], lang: &str, task: &str) -> anyhow::Result<String> {
    let sock_path = config::stt_socket_path();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut stream = loop {
        match UnixStream::connect(&sock_path) {
            Ok(s) => break s,
            Err(e) if Instant::now() < deadline => {
                eprintln!("[stt] сокет недоступен ({e}), жду загрузку модели…");
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => anyhow::bail!("sidecar не отвечает на {}: {e}", sock_path.display()),
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;

    // i16 -> little-endian bytes -> base64
    let mut bytes = Vec::with_capacity(audio.len() * 2);
    for s in audio {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let lang_value = if lang == "auto" {
        serde_json::Value::Null
    } else {
        serde_json::Value::String(lang.to_string())
    };
    let req = serde_json::json!({ "cmd": "transcribe", "audio_b64": b64, "lang": lang_value, "task": task });
    stream.write_all(req.to_string().as_bytes())?;
    stream.write_all(b"\n")?;

    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    let resp: serde_json::Value = serde_json::from_str(line.trim()).context("некорректный ответ sidecar")?;
    if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
        anyhow::bail!("ошибка распознавания: {err}");
    }
    Ok(resp
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string())
}
