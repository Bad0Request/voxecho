#!/usr/bin/env bash
# Установка voxecho: бинарники, sidecar, иконка и ярлык в меню приложений.
# Запускать из корня проекта или откуда угодно — путь определяется сам.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f target/release/voxecho-core ] || [ ! -f target/release/voxctl ]; then
  echo "⚠ Сначала соберите проект: cargo build --release"
  exit 1
fi

echo "→ бинарники в ~/.local/bin"
install -Dm755 target/release/voxecho-core "$HOME/.local/bin/voxecho-core"
install -Dm755 target/release/voxctl "$HOME/.local/bin/voxctl"

echo "→ sidecar в ~/.local/share/voxecho"
install -Dm644 sidecar/stt_sidecar.py "$HOME/.local/share/voxecho/stt_sidecar.py"

echo "→ иконка"
install -Dm644 core/src-tauri/icons/icon.png \
  "$HOME/.local/share/icons/hicolor/256x256/apps/voxecho.png"

echo "→ ярлык приложения (.desktop)"
mkdir -p "$HOME/.local/share/applications"
cat > "$HOME/.local/share/applications/voxecho.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=voxecho
GenericName=Голосовой ввод
Comment=Локальный голосовой ввод (Whisper): хоткей — и текст в любом поле
Exec=$HOME/.local/bin/voxecho-core
Icon=voxecho
Terminal=false
Categories=Utility;Accessibility;AudioVideo;
Keywords=voice;speech;whisper;диктовка;голос;stt;
StartupWMClass=voxecho
SingleMainWindow=true
EOF

# обновляем кэши (не критично, если утилит нет)
update-desktop-database "$HOME/.local/share/applications" 2>/dev/null || true
gtk-update-icon-cache -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

echo ""
echo "✅ Установлено. Ярлык «voxecho» появился в меню приложений."
echo "   Повторный запуск через ярлык при работающем приложении просто откроет окно."
echo "   Глобальный хоткей в GNOME пропишется автоматически при первом запуске."
