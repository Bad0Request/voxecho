//! Регистрация глобального хоткея. На Wayland глобальные хоткеи отдаёт только
//! композитор: для GNOME прописываем custom keybinding через gsettings
//! (идемпотентно, не трогая чужие бинды). Для Hyprland/Sway — вручную, README §6.

use std::path::PathBuf;
use std::process::Command;

const BASE: &str = "org.gnome.settings-daemon.plugins.media-keys";
const KEYPATH: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/";
const KEYPATH_TRANSLATE: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho-translate/";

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
/// иначе — сам voxecho-core в режиме клиента (`--<cmd>`): путь к работающему
/// бинарнику гарантированно существует, «voxctl не установлен» перестаёт быть
/// причиной неработающего хоткея.
fn client_command(cmd: &str) -> String {
    if let Some(voxctl) = find_voxctl() {
        return format!("{} {cmd}", voxctl.display());
    }
    if let Ok(exe) = std::env::current_exe() {
        return format!("{} --{cmd}", exe.display());
    }
    format!("voxctl {cmd}")
}

/// Регистрирует один custom keybinding GNOME (идемпотентно, чужие не трогает)
/// и возвращает фактически записанные значения (чтение обратно = верификация).
fn register_keybinding(keypath: &str, name: &str, cmd: &str, binding: &str) -> anyhow::Result<String> {
    // добавляем наш keybinding в список, не затирая существующие
    let list = gsettings(&["get", BASE, "custom-keybindings"])?;
    if !list.contains(keypath) {
        let new_list = if list == "@as []" || list == "[]" {
            format!("['{keypath}']")
        } else {
            format!("{}, '{keypath}']", list.trim_end_matches(']'))
        };
        gsettings(&["set", BASE, "custom-keybindings", &new_list])?;
    }

    let schema = format!("{BASE}.custom-keybinding:{keypath}");
    gsettings(&["set", &schema, "name", name])?;
    gsettings(&["set", &schema, "command", cmd])?;
    gsettings(&["set", &schema, "binding", binding.trim()])?;

    let actual_binding = gsettings(&["get", &schema, "binding"])?;
    let actual_cmd = gsettings(&["get", &schema, "command"])?;
    Ok(format!("{actual_binding} → {actual_cmd}"))
}

/// Прописывает оба глобальных хоткея в GNOME:
/// обычная диктовка (`toggle`) и «распознай + переведи на английский»
/// (`toggle-translate`). Возвращает описание того, что реально записалось.
pub fn apply_gnome_hotkeys(binding: &str, binding_translate: &str) -> anyhow::Result<String> {
    validate_binding(binding)?;
    validate_binding(binding_translate)?;
    anyhow::ensure!(
        binding.trim() != binding_translate.trim(),
        "хоткей диктовки и хоткей перевода совпадают — задайте разные комбинации"
    );

    let main = register_keybinding(KEYPATH, "voxecho toggle", &client_command("toggle"), binding)?;
    let translate = register_keybinding(
        KEYPATH_TRANSLATE,
        "voxecho translate",
        &client_command("toggle-translate"),
        binding_translate,
    )?;

    let mut msg = format!("{main}; перевод: {translate}");
    if !is_gnome() {
        msg.push_str(" ⚠ сессия не похожа на GNOME: если хоткеи не сработают — биндите в композиторе (README §6)");
    }
    Ok(msg)
}
