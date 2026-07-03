//! Вставка распознанного текста: wl-copy (буфер обмена) + ydotool (Ctrl+V).
//! ydotool работает через /dev/uinput и не зависит от композитора, в отличие
//! от wtype (только wlroots). Требует запущенного ydotoold — см. README.

use anyhow::Context;
use std::io::Write;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectOutcome {
    /// Текст вставлен в активное поле (буфер + эмуляция Ctrl+V)
    Pasted,
    /// Текст остался только в буфере обмена (fallback или clipboard_only)
    ClipboardOnly,
}

pub fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .context("wl-copy не найден — установите wl-clipboard")?;
    child
        .stdin
        .take()
        .context("нет stdin у wl-copy")?
        .write_all(text.as_bytes())?;
    let status = child.wait()?;
    anyhow::ensure!(status.success(), "wl-copy завершился с ошибкой");
    Ok(())
}

/// mode: "auto" — буфер + Ctrl+V; "clipboard_only" — только буфер.
pub fn inject_text(text: &str, mode: &str) -> anyhow::Result<InjectOutcome> {
    // 1. Всегда кладём текст в буфер обмена — это и механизм вставки, и fallback.
    copy_to_clipboard(text)?;

    if mode == "clipboard_only" {
        return Ok(InjectOutcome::ClipboardOnly);
    }

    // 2. Небольшая пауза, чтобы буфер точно применился.
    std::thread::sleep(std::time::Duration::from_millis(50));

    // 3. Симулируем Ctrl+V: 29 = KEY_LEFTCTRL, 47 = KEY_V (коды evdev).
    //    Фокус остаётся у окна пользователя: overlay создан с focus:false.
    let status = Command::new("ydotool")
        .args(["key", "29:1", "47:1", "47:0", "29:0"]) // ctrl down, v down, v up, ctrl up
        .status();

    match status {
        Ok(s) if s.success() => Ok(InjectOutcome::Pasted),
        Ok(s) => {
            eprintln!("[inject] ydotool вернул {s}; текст остался в буфере обмена");
            Ok(InjectOutcome::ClipboardOnly)
        }
        Err(e) => {
            eprintln!("[inject] ydotool недоступен ({e}); текст остался в буфере обмена");
            Ok(InjectOutcome::ClipboardOnly)
        }
    }
}
