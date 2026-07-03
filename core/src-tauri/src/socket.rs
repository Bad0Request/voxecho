//! Unix-socket листенер команд от voxctl: {"cmd":"toggle"} | push-start | push-stop.

use serde::Deserialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixListener;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "cmd")]
pub enum Command {
    #[serde(rename = "toggle")]
    Toggle,
    /// Как toggle, но результат переводится на английский (whisper task=translate)
    #[serde(rename = "toggle-translate")]
    ToggleTranslate,
    #[serde(rename = "push-start")]
    PushStart,
    #[serde(rename = "push-stop")]
    PushStop,
    /// Показать главное окно (шлёт второй экземпляр при запуске через ярлык)
    #[serde(rename = "show")]
    Show,
}

/// Слушает сокет и пересылает распарсенные команды в канал контроллера.
/// std::sync::mpsc::Sender безопасен из async-контекста: send() не блокирует
/// (канал неограниченный).
pub async fn run_command_socket(
    socket_path: std::path::PathBuf,
    tx: std::sync::mpsc::Sender<Command>,
) -> anyhow::Result<()> {
    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // сокет мог остаться от предыдущего запуска
    let _ = std::fs::remove_file(&socket_path);
    let listener = UnixListener::bind(&socket_path)?;
    eprintln!("[socket] слушаю команды на {}", socket_path.display());

    loop {
        let (stream, _) = listener.accept().await?;
        let tx = tx.clone();
        tokio::spawn(async move {
            let reader = BufReader::new(stream);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                match serde_json::from_str::<Command>(&line) {
                    Ok(cmd) => {
                        let _ = tx.send(cmd);
                    }
                    Err(e) => eprintln!("[socket] непонятная команда {line:?}: {e}"),
                }
            }
        });
    }
}
