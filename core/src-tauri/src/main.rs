//! voxecho-core: фоновое Tauri-приложение голосового ввода.
//! Поток: voxctl -> unix socket -> state machine (idle/recording/processing)
//! -> cpal+VAD -> faster-whisper sidecar -> wl-copy + ydotool -> overlay hide.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod config;
mod hotkey;
mod inject;
mod sidecar;
mod socket;

use serde::Serialize;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State};

const TRAY_ID: &str = "voxecho-tray";
const HISTORY_LIMIT: usize = 200;
/// Записи короче 0.3с не отправляем на распознавание — это случайный тап хоткея.
const MIN_AUDIO_SAMPLES: usize = (audio::TARGET_RATE as usize) * 3 / 10;

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
struct HistoryItem {
    timestamp: String,
    text: String,
}

/// Загрузка истории из ~/.local/share/voxecho/history.json (если файла нет
/// или он битый — просто пустая история, приложение не падает).
fn load_history() -> Vec<HistoryItem> {
    match std::fs::read_to_string(config::history_path()) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Сохранение истории на диск (перезаписывает файл целиком — история короткая, ≤200 записей).
fn save_history(items: &[HistoryItem]) {
    let path = config::history_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match serde_json::to_string_pretty(items) {
        Ok(json) => {
            if let Err(e) = std::fs::write(&path, json) {
                eprintln!("[history] не удалось сохранить {}: {e}", path.display());
            }
        }
        Err(e) => eprintln!("[history] не удалось сериализовать: {e}"),
    }
}

/// Общее состояние, доступное Tauri-командам и контроллеру.
struct Shared {
    config: RwLock<config::Config>,
    history: Mutex<Vec<HistoryItem>>,
    sidecar: Arc<sidecar::SidecarManager>,
    /// Канал контроллера — кнопка записи и Alt+R в главном окне шлют toggle сюда же.
    ctrl_tx: Mutex<Sender<CtrlMsg>>,
}

/// Задача STT для текущей записи: обычная диктовка или перевод на английский.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SttTask {
    Transcribe,
    Translate,
}

impl SttTask {
    fn as_str(self) -> &'static str {
        match self {
            SttTask::Transcribe => "transcribe",
            SttTask::Translate => "translate",
        }
    }
}

/// Сообщения контроллера: команды хоткея, события аудио, результат STT.
enum CtrlMsg {
    Cmd(socket::Command),
    Audio(audio::AudioEvent),
    Transcribed(anyhow::Result<String>),
}

// ---------------------------------------------------------------- Tauri commands

#[tauri::command]
fn get_config(shared: State<'_, Arc<Shared>>) -> config::Config {
    shared.config.read().unwrap().clone()
}

#[tauri::command]
fn set_config(shared: State<'_, Arc<Shared>>, new_config: config::Config) -> Result<(), String> {
    config::save(&new_config).map_err(|e| e.to_string())?;
    let (stt_changed, bindings_changed) = {
        let mut cfg = shared.config.write().unwrap();
        let stt = cfg.stt != new_config.stt;
        let bindings = cfg.hotkey.binding != new_config.hotkey.binding
            || cfg.hotkey.binding_translate != new_config.hotkey.binding_translate;
        *cfg = new_config.clone();
        (stt, bindings)
    };
    if stt_changed {
        // модель/устройство поменялись — sidecar перезапустится с новыми env
        shared.sidecar.update_config(new_config.stt);
    }
    if bindings_changed && hotkey::should_autoregister() {
        // хоткеи поменялись — сразу перепрописываем в GNOME
        match hotkey::apply_gnome_hotkeys(
            &new_config.hotkey.binding,
            &new_config.hotkey.binding_translate,
        ) {
            Ok(msg) => eprintln!("[hotkey] обновлены: {msg}"),
            Err(e) => eprintln!("[hotkey] не удалось применить: {e:#}"),
        }
    }
    Ok(())
}

#[tauri::command]
fn get_history(shared: State<'_, Arc<Shared>>) -> Vec<HistoryItem> {
    shared.history.lock().unwrap().clone()
}

/// Полностью очищает историю — и в памяти, и на диске (~/.local/share/voxecho/history.json).
#[tauri::command]
fn clear_history(app: AppHandle, shared: State<'_, Arc<Shared>>) {
    shared.history.lock().unwrap().clear();
    save_history(&[]);
    let _ = app.emit_to("main", "history-updated", ());
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    inject::copy_to_clipboard(&text).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_socket_paths() -> serde_json::Value {
    serde_json::json!({
        "command": config::command_socket_path().display().to_string(),
        "stt": config::stt_socket_path().display().to_string(),
    })
}

/// Старт/стоп записи из UI (кнопка или Alt+R в окне) — тот же путь, что voxctl toggle.
#[tauri::command]
fn trigger_toggle(shared: State<'_, Arc<Shared>>) {
    let _ = shared
        .ctrl_tx
        .lock()
        .unwrap()
        .send(CtrlMsg::Cmd(socket::Command::Toggle));
}

/// Старт записи с переводом на английский — тот же путь, что voxctl toggle-translate.
#[tauri::command]
fn trigger_toggle_translate(shared: State<'_, Arc<Shared>>) {
    let _ = shared
        .ctrl_tx
        .lock()
        .unwrap()
        .send(CtrlMsg::Cmd(socket::Command::ToggleTranslate));
}

#[tauri::command]
fn open_settings(app: AppHandle) {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Применить глобальные хоткеи из конфига (GNOME — через gsettings).
#[tauri::command]
fn apply_hotkey(shared: State<'_, Arc<Shared>>) -> Result<String, String> {
    let (binding, binding_translate) = {
        let cfg = shared.config.read().unwrap();
        (cfg.hotkey.binding.clone(), cfg.hotkey.binding_translate.clone())
    };
    hotkey::apply_gnome_hotkeys(&binding, &binding_translate).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- overlay helpers

/// Показывает таблетку по центру снизу экрана.
/// ⚠️ На Wayland композитор может игнорировать set_position для toplevel-окон
/// (позиционирование — привилегия композитора). Для точного размещения
/// используйте windowrule (пример для Hyprland в README).
fn show_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        if let Ok(Some(mon)) = w.primary_monitor() {
            let size = mon.size();
            let pos = mon.position();
            let sf = mon.scale_factor();
            let ww = 280.0 * sf;
            let wh = 56.0 * sf;
            let x = pos.x as f64 + (size.width as f64 - ww) / 2.0;
            let y = pos.y as f64 + size.height as f64 - wh - 24.0 * sf;
            let _ = w.set_position(tauri::PhysicalPosition::new(x as i32, y as i32));
        }
        let _ = w.show();
    }
}

fn hide_overlay(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("overlay") {
        let _ = w.hide();
    }
}

/// Состояние для главного окна: idle | recording | processing.
fn set_app_state(app: &AppHandle, state: &str) {
    let _ = app.emit_to("main", "app-state", state);
}

fn set_tray_recording(app: &AppHandle, recording: bool) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let bytes: &[u8] = if recording {
            include_bytes!("../icons/tray-recording.png")
        } else {
            include_bytes!("../icons/tray-idle.png")
        };
        if let Ok(img) = Image::from_bytes(bytes) {
            let _ = tray.set_icon(Some(img));
        }
    }
}

// ---------------------------------------------------------------- controller

/// State machine приложения. Работает в собственном потоке, все внешние
/// события приходят через один канал — гонки исключены по построению.
fn controller_loop(app: AppHandle, shared: Arc<Shared>, rx: Receiver<CtrlMsg>, tx: Sender<CtrlMsg>) {
    let mut recording: Option<audio::RecordingSession> = None;
    let mut processing = false;
    // задача текущей записи; задаётся при старте (toggle vs toggle-translate)
    let mut task = SttTask::Transcribe;

    let start_recording = |app: &AppHandle, shared: &Shared, tx: &Sender<CtrlMsg>| -> audio::RecordingSession {
        let mode = shared.config.read().unwrap().hotkey.mode.clone();
        // в push-to-talk остановка приходит от push-stop, VAD-авто-стоп не нужен
        let vad_auto_stop = mode != "push_to_talk";
        show_overlay(app);
        set_tray_recording(app, true);
        set_app_state(app, "recording");
        let _ = app.emit_to("overlay", "recording-start", ());

        // форвардер: события аудио-потока -> общий канал контроллера
        let (atx, arx) = std::sync::mpsc::channel::<audio::AudioEvent>();
        let tx2 = tx.clone();
        std::thread::spawn(move || {
            for ev in arx {
                if tx2.send(CtrlMsg::Audio(ev)).is_err() {
                    break;
                }
            }
        });
        audio::start_recording(vad_auto_stop, atx)
    };

    for msg in rx {
        match msg {
            CtrlMsg::Cmd(cmd) => match cmd {
                socket::Command::Toggle => {
                    if let Some(session) = &recording {
                        session.stop(); // Finished придёт из аудио-потока
                    } else if !processing {
                        task = SttTask::Transcribe;
                        recording = Some(start_recording(&app, &shared, &tx));
                    }
                }
                socket::Command::ToggleTranslate => {
                    // повторное нажатие любого из двух хоткеев останавливает запись
                    if let Some(session) = &recording {
                        session.stop();
                    } else if !processing {
                        task = SttTask::Translate;
                        recording = Some(start_recording(&app, &shared, &tx));
                    }
                }
                socket::Command::PushStart => {
                    if recording.is_none() && !processing {
                        task = SttTask::Transcribe;
                        recording = Some(start_recording(&app, &shared, &tx));
                    }
                }
                socket::Command::PushStop => {
                    if let Some(session) = &recording {
                        session.stop();
                    }
                }
                socket::Command::Show => {
                    // второй экземпляр (запуск через ярлык) просит показать окно
                    if let Some(w) = app.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                }
            },

            CtrlMsg::Audio(ev) => match ev {
                audio::AudioEvent::Level(level) => {
                    let _ = app.emit_to("overlay", "volume-level", level);
                }
                audio::AudioEvent::Error(e) => {
                    eprintln!("[controller] ошибка аудио: {e}");
                    recording = None;
                    set_tray_recording(&app, false);
                    set_app_state(&app, "idle");
                    let _ = app.emit_to("overlay", "recognized-text", format!("⚠ {e}"));
                    schedule_hide(&app, 2000);
                }
                audio::AudioEvent::Finished(pcm) => {
                    recording = None;
                    set_tray_recording(&app, false);
                    if pcm.len() < MIN_AUDIO_SAMPLES {
                        set_app_state(&app, "idle");
                        hide_overlay(&app); // случайный тап — молча скрываем
                        continue;
                    }
                    processing = true;
                    set_app_state(&app, "processing");
                    let _ = app.emit_to("overlay", "processing", ());
                    // транскрибация блокирующая — уносим в отдельный поток
                    let lang = shared.config.read().unwrap().stt.language.clone();
                    let task_str = task.as_str();
                    let tx2 = tx.clone();
                    std::thread::spawn(move || {
                        let result = sidecar::transcribe(&pcm, &lang, task_str);
                        let _ = tx2.send(CtrlMsg::Transcribed(result));
                    });
                }
            },

            CtrlMsg::Transcribed(result) => {
                processing = false;
                set_app_state(&app, "idle");
                match result {
                    Ok(text) if !text.trim().is_empty() => {
                        let text = text.trim().to_string();

                        // история для окна-диктофона — в памяти и на диске (переживает перезапуск)
                        {
                            let mut h = shared.history.lock().unwrap();
                            h.insert(
                                0,
                                HistoryItem {
                                    timestamp: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                                    text: text.clone(),
                                },
                            );
                            h.truncate(HISTORY_LIMIT);
                            save_history(&h);
                        }
                        let _ = app.emit_to("main", "history-updated", ());

                        // вставка в активное поле (или fallback в буфер)
                        let mode = shared.config.read().unwrap().injection.mode.clone();
                        let outcome = inject::inject_text(&text, &mode)
                            .unwrap_or(inject::InjectOutcome::ClipboardOnly);
                        let shown = match outcome {
                            inject::InjectOutcome::Pasted => text,
                            inject::InjectOutcome::ClipboardOnly => format!("📋 {text}"),
                        };
                        let _ = app.emit_to("overlay", "recognized-text", shown);
                        schedule_hide(&app, 1500); // авто-скрытие через 1.5с
                    }
                    Ok(_) => {
                        let _ = app.emit_to("overlay", "recognized-text", "…ничего не расслышал");
                        schedule_hide(&app, 1500);
                    }
                    Err(e) => {
                        eprintln!("[controller] ошибка STT: {e:#}");
                        let _ = app.emit_to("overlay", "recognized-text", "⚠ ошибка распознавания");
                        schedule_hide(&app, 2000);
                    }
                }
            }
        }
    }
}

/// Скрыть overlay через delay_ms (не блокируя контроллер).
fn schedule_hide(app: &AppHandle, delay_ms: u64) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        let _ = app.emit_to("overlay", "overlay-hide", ());
        hide_overlay(&app);
    });
}

// ---------------------------------------------------------------- main

fn main() {
    // Режим тонкого клиента: `voxecho-core --toggle` (а также --toggle-translate/
    // --push-start/--push-stop/--show) шлёт команду работающему экземпляру и выходит.
    // Используется глобальным хоткеем GNOME как самодостаточная замена voxctl:
    // путь к этому бинарнику гарантированно существует.
    if let Some(arg) = std::env::args().nth(1) {
        let cmd = arg.trim_start_matches("--");
        if ["toggle", "toggle-translate", "push-start", "push-stop", "show"].contains(&cmd) {
            use std::io::Write;
            match std::os::unix::net::UnixStream::connect(config::command_socket_path()) {
                Ok(mut s) => {
                    let _ = writeln!(s, r#"{{"cmd":"{cmd}"}}"#);
                }
                Err(e) => eprintln!("voxecho-core: основной экземпляр не запущен? ({e})"),
            }
            return;
        }
        eprintln!("voxecho-core: неизвестный аргумент '{arg}' — игнорирую");
    }

    // single instance: если сокет уже слушается — просим показать окно и выходим
    if let Ok(mut s) = std::os::unix::net::UnixStream::connect(config::command_socket_path()) {
        use std::io::Write;
        let _ = writeln!(s, r#"{{"cmd":"show"}}"#);
        eprintln!("[voxecho] уже запущен — показываю окно существующего экземпляра");
        return;
    }

    let cfg = config::load();
    std::fs::create_dir_all(config::data_dir()).expect("не удалось создать ~/.local/share/voxecho");

    // Канал контроллера создаётся до Shared: команды в него шлют и voxctl
    // (через unix socket), и UI (кнопка записи / Alt+R).
    let (tx, rx) = std::sync::mpsc::channel::<CtrlMsg>();

    let sidecar_mgr = sidecar::SidecarManager::new(cfg.stt.clone());
    let shared = Arc::new(Shared {
        config: RwLock::new(cfg),
        history: Mutex::new(load_history()),
        sidecar: sidecar_mgr.clone(),
        ctrl_tx: Mutex::new(tx.clone()),
    });

    tauri::Builder::default()
        .manage(shared.clone())
        .invoke_handler(tauri::generate_handler![
            get_config,
            set_config,
            get_history,
            clear_history,
            copy_text,
            get_socket_paths,
            trigger_toggle,
            trigger_toggle_translate,
            open_settings,
            apply_hotkey
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            // --- трей ---
            let show_main =
                MenuItem::with_id(app, "main", "Открыть voxecho", true, None::<&str>)?;
            let show_settings =
                MenuItem::with_id(app, "settings", "Настройки", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Выход", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_main, &show_settings, &quit])?;

            TrayIconBuilder::with_id(TRAY_ID)
                .icon(Image::from_bytes(include_bytes!("../icons/tray-idle.png"))?)
                .tooltip("voxecho — голосовой ввод")
                .menu(&menu)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "main" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "settings" => {
                        if let Some(w) = app.get_webview_window("settings") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .build(app)?;

            // --- sidecar: спавн + мониторинг с перезапуском ---
            sidecar_mgr.clone().run_monitor();

            // --- глобальный хоткей: применяем автоматически при старте.
            // Регистрация идёт через сокет-listener, поэтому хоткей работает,
            // когда окно свёрнуто/скрыто и даже когда все окна закрыты в трей.
            if hotkey::should_autoregister() {
                let (binding, binding_translate) = {
                    let cfg = shared.config.read().unwrap();
                    (cfg.hotkey.binding.clone(), cfg.hotkey.binding_translate.clone())
                };
                std::thread::spawn(move || {
                    match hotkey::apply_gnome_hotkeys(&binding, &binding_translate) {
                        Ok(msg) => eprintln!("[hotkey] зарегистрированы: {msg}"),
                        Err(e) => eprintln!("[hotkey] не удалось применить ({e:#}) — настройте вручную, README §6"),
                    }
                });
            } else {
                eprintln!("[hotkey] не GNOME: бинд хоткея делается в композиторе (README §6)");
            }

            // --- слушатель команд от voxctl (канал создан в main) ---
            let cmd_tx = tx.clone();
            let (raw_tx, raw_rx) = std::sync::mpsc::channel::<socket::Command>();
            std::thread::spawn(move || {
                // адаптер: Command -> CtrlMsg
                for cmd in raw_rx {
                    if cmd_tx.send(CtrlMsg::Cmd(cmd)).is_err() {
                        break;
                    }
                }
            });
            tauri::async_runtime::spawn(async move {
                if let Err(e) =
                    socket::run_command_socket(config::command_socket_path(), raw_tx).await
                {
                    eprintln!("[socket] листенер упал: {e:#}");
                }
            });

            // --- контроллер (state machine) ---
            let shared_ctl = shared.clone();
            std::thread::spawn(move || controller_loop(handle, shared_ctl, rx, tx));

            eprintln!(
                "[voxecho] запущен. Сокет команд: {}",
                config::command_socket_path().display()
            );
            Ok(())
        })
        // окна настроек/истории не закрываем, а прячем — приложение живёт в трее
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .run(tauri::generate_context!())
        .expect("ошибка запуска voxecho");
}
