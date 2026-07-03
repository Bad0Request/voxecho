//! Регистрация глобального хоткея. На Wayland глобальные хоткеи отдаёт только
//! композитор: для GNOME прописываем custom keybinding через gsettings
//! (идемпотентно, не трогая чужие бинды). Для Hyprland/Sway — вручную, README §6.

use std::path::PathBuf;
use std::process::Command;

const BASE: &str = "org.gnome.settings-daemon.plugins.media-keys";
const KEYPATH: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/";

pub fn is_gnome() -> bool {
    // XDG_CURRENT_DESKTOP может отсутствовать (запуск из systemd/ярлыка) —
    // проверяем несколько переменных сессии
    ["XDG_CURRENT_DESKTOP", "ORIGINAL_XDG_CURRENT_DESKTOP", "DESKTOP_SESSION"]
        .iter()
        .any(|var| {
            std::env::var(var)
                .map(|v| v.to_uppercase().contains("GNOME"))
                .unwrap_or(false)
        })
}

/// Пытаться ли авто-регистрировать хоткей при старте: GNOME-сессия либо
/// окружение вообще не сообщает о десктопе (типично для запуска из systemd —
/// попытка безвредна, при ошибке просто пишем в лог).
pub fn should_autoregister() -> bool {
    is_gnome() || std::env::var("XDG_CURRENT_DESKTOP").is_err()
}

/// Ищем voxctl: рядом с voxecho-core → ~/.local/bin → PATH.
pub fn find_voxctl() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("voxctl");
            if p.exists() {
                return Some(p);
            }
        }
    }
    if let Some(home) = dirs::home_dir() {
        let p = home.join(".local/bin/voxctl");
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(out) = Command::new("sh").args(["-c", "command -v voxctl"]).output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
    }
    None
}

fn gsettings(args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("gsettings").args(args).output()?;
    anyhow::ensure!(
        out.status.success(),
        "gsettings {:?}: {}",
        args,
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Проверка формата бинда: "<Alt>r", "<Super><Shift>v" и т.п.
pub fn validate_binding(binding: &str) -> anyhow::Result<()> {
    let b = binding.trim();
    anyhow::ensure!(!b.is_empty(), "хоткей пустой");
    anyhow::ensure!(
        b.starts_with('<') && b.contains('>'),
        "формат: <Модификатор>клавиша, например <Alt>r или <Super><Shift>v"
    );
    Ok(())
}

/// Команда для глобального бинда. Приоритет: voxctl (тонкий клиент),
/// иначе — сам voxecho-core в режиме клиента (`--toggle`): путь к работающему
/// бинарнику гарантированно существует, «voxctl не установлен» перестаёт быть
/// причиной неработающего хоткея.
fn toggle_command() -> String {
    if let Some(voxctl) = find_voxctl() {
        return format!("{} toggle", voxctl.display());
    }
    if let Ok(exe) = std::env::current_exe() {
        return format!("{} --toggle", exe.display());
    }
    "voxctl toggle".into()
}

/// Прописывает `binding` → команду toggle в GNOME. Возвращает то, что реально
/// записалось (читаем значения обратно — это и есть проверка регистрации).
pub fn apply_gnome_hotkey(binding: &str) -> anyhow::Result<String> {
    validate_binding(binding)?;

    // добавляем наш keybinding в список, не затирая существующие
    let list = gsettings(&["get", BASE, "custom-keybindings"])?;
    if !list.contains(KEYPATH) {
        let new_list = if list == "@as []" || list == "[]" {
            format!("['{KEYPATH}']")
        } else {
            format!("{}, '{KEYPATH}']", list.trim_end_matches(']'))
        };
        gsettings(&["set", BASE, "custom-keybindings", &new_list])?;
    }

    let schema = format!("{BASE}.custom-keybinding:{KEYPATH}");
    let cmd = toggle_command();
    gsettings(&["set", &schema, "name", "voxecho toggle"])?;
    gsettings(&["set", &schema, "command", &cmd])?;
    gsettings(&["set", &schema, "binding", binding.trim()])?;

    // верификация: читаем обратно фактические значения
    let actual_binding = gsettings(&["get", &schema, "binding"])?;
    let actual_cmd = gsettings(&["get", &schema, "command"])?;
    let mut msg = format!("{actual_binding} → {actual_cmd}");
    if !is_gnome() {
        msg.push_str(" ⚠ сессия не похожа на GNOME: если хоткей не сработает — биндите в композиторе (README §6)");
    }
    Ok(msg)
}
