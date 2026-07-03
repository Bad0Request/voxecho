//! voxctl — тонкий клиент: шлёт команду в unix-сокет voxecho-core и выходит.
//! Пользователь биндит его на хоткей средствами своего композитора:
//!   Hyprland:  bind = $mod, R, exec, voxctl toggle
//!   push-to-talk: bind (press) -> voxctl push-start, bindr (release) -> voxctl push-stop

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::exit;

const ALLOWED: &[&str] = &["toggle", "toggle-translate", "push-start", "push-stop", "show"];

fn socket_path() -> String {
    // Тот же путь, что использует voxecho-core (config::command_socket_path):
    // сокеты живут в ~/.local/share/voxecho согласно контракту приложения.
    let data_home = std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| {
        let home = std::env::var("HOME").expect("не задана переменная HOME");
        format!("{home}/.local/share")
    });
    format!("{data_home}/voxecho/voxecho.sock")
}

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "toggle".into());
    if !ALLOWED.contains(&cmd.as_str()) {
        eprintln!("voxctl: неизвестная команда '{cmd}'");
        eprintln!("использование: voxctl [toggle|toggle-translate|push-start|push-stop|show]");
        exit(2);
    }
    match UnixStream::connect(socket_path()) {
        Ok(mut stream) => {
            if let Err(e) = writeln!(stream, r#"{{"cmd":"{cmd}"}}"#) {
                eprintln!("voxctl: не удалось отправить команду: {e}");
                exit(1);
            }
        }
        Err(e) => {
            eprintln!("voxctl: не удалось подключиться к voxecho-core (он запущен?): {e}");
            exit(1);
        }
    }
}
