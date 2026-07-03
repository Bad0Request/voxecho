//! Чтение/запись TOML-конфига ~/.config/voxecho/config.toml и пути данных.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SttConfig {
    /// tiny | base | small | medium | large-v3
    pub model: String,
    /// cpu | cuda | auto
    pub device: String,
    /// "auto" — автоопределение языка
    pub language: String,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            model: "small".into(),
            device: "auto".into(),
            language: "ru".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    /// toggle | push_to_talk
    pub mode: String,
    /// Глобальный хоткей в формате GNOME: "<Alt>r", "<Super><Shift>v"…
    /// В GNOME применяется автоматически; в других композиторах — README §6.
    pub binding: String,
    /// Хоткей «распознай и переведи на английский» (whisper task=translate).
    pub binding_translate: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            mode: "toggle".into(),
            binding: "<Alt>r".into(),
            binding_translate: "<Alt><Shift>r".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InjectionConfig {
    /// auto (буфер + ydotool paste) | clipboard_only
    pub mode: String,
}

impl Default for InjectionConfig {
    fn default() -> Self {
        Self { mode: "auto".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub accent_color: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self { accent_color: "#7C5CFF".into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub stt: SttConfig,
    pub hotkey: HotkeyConfig,
    pub injection: InjectionConfig,
    pub ui: UiConfig,
}

/// ~/.config/voxecho/config.toml
pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .expect("не удалось определить XDG config dir")
        .join("voxecho")
        .join("config.toml")
}

/// ~/.local/share/voxecho — сокеты и данные приложения.
/// Развилка промпта (XDG_RUNTIME_DIR vs ~/.local/share) решена в пользу
/// ~/.local/share/voxecho: так требуют разделы «Поток данных» и «Жёсткие ограничения».
pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .expect("не удалось определить XDG data dir")
        .join("voxecho")
}

pub fn command_socket_path() -> PathBuf {
    data_dir().join("voxecho.sock")
}

pub fn stt_socket_path() -> PathBuf {
    data_dir().join("stt.sock")
}

/// ~/.local/share/voxecho/history.json — сохранённая история распознаваний
/// (переживает перезапуск приложения).
pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

/// Загрузка конфига; если файла нет — создаём с дефолтами.
pub fn load() -> Config {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(raw) => toml::from_str(&raw).unwrap_or_else(|e| {
            eprintln!("[config] ошибка парсинга {}: {e}; использую значения по умолчанию", path.display());
            Config::default()
        }),
        Err(_) => {
            let cfg = Config::default();
            let _ = save(&cfg); // первая запись дефолтного конфига
            cfg
        }
    }
}

pub fn save(cfg: &Config) -> anyhow::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, toml::to_string_pretty(cfg)?)?;
    Ok(())
}
