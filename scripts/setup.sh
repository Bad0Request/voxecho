#!/usr/bin/env bash
# Полная установка voxecho на чистой Manjaro/Arch: системные зависимости,
# ydotool (udev + группа + демон), python-venv, сборка, установка, ярлык.
# Идемпотентен — можно запускать повторно. Использование:
#   git clone <repo> && cd voxecho && ./scripts/setup.sh
set -euo pipefail
cd "$(dirname "$0")/.."

bold() { printf '\033[1m%s\033[0m\n' "$*"; }

# ---------------------------------------------------------------- 1. пакеты
bold "→ [1/6] Системные зависимости (pacman)"
sudo pacman -S --needed --noconfirm \
  rust webkit2gtk-4.1 gtk3 libappindicator-gtk3 \
  wl-clipboard ydotool python git

# ---------------------------------------------------------------- 2. ydotool
bold "→ [2/6] ydotool: доступ к /dev/uinput + демон"

if [ ! -f /etc/udev/rules.d/99-uinput.rules ]; then
  sudo tee /etc/udev/rules.d/99-uinput.rules > /dev/null <<'EOF'
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
EOF
  sudo udevadm control --reload-rules
  sudo modprobe uinput || true
  echo "  udev-правило создано"
fi

NEED_RELOGIN=0
if ! id -nG "$USER" | grep -qw input; then
  sudo usermod -aG input "$USER"
  NEED_RELOGIN=1
  echo "  пользователь добавлен в группу input"
fi

mkdir -p ~/.config/systemd/user
if [ ! -f ~/.config/systemd/user/ydotoold.service ]; then
  tee ~/.config/systemd/user/ydotoold.service > /dev/null <<'EOF'
[Unit]
Description=ydotool daemon (uinput backend)

[Service]
ExecStart=/usr/bin/ydotoold --socket-path=%t/.ydotool_socket --socket-own=%U:%G
Restart=on-failure

[Install]
WantedBy=default.target
EOF
fi
systemctl --user daemon-reload
systemctl --user enable --now ydotoold.service || true

# ---------------------------------------------------------------- 3. python
bold "→ [3/6] Python-окружение для faster-whisper"
VENV="$HOME/.local/share/voxecho/venv"
if [ ! -d "$VENV" ]; then
  mkdir -p "$(dirname "$VENV")"
  python -m venv "$VENV"
fi
"$VENV/bin/pip" install --upgrade -q -r sidecar/requirements.txt
echo "  venv: $VENV"

# ---------------------------------------------------------------- 4. сборка
bold "→ [4/6] Сборка (cargo build --release, первый раз — минут 5-10)"
cargo build --release

# ---------------------------------------------------------------- 5. установка
bold "→ [5/6] Установка бинарников и ярлыка"
./scripts/install.sh

# ---------------------------------------------------------------- 6. автозапуск
bold "→ [6/6] Автозапуск (systemd user-сервис)"
if [ ! -f ~/.config/systemd/user/voxecho.service ]; then
  tee ~/.config/systemd/user/voxecho.service > /dev/null <<EOF
[Unit]
Description=voxecho — локальный голосовой ввод
After=graphical-session.target ydotoold.service

[Service]
ExecStart=$HOME/.local/bin/voxecho-core
Restart=on-failure

[Install]
WantedBy=graphical-session.target
EOF
  systemctl --user daemon-reload
fi
echo "  включить автозапуск: systemctl --user enable --now voxecho.service"

echo ""
bold "✅ Установка завершена."
echo "   Запуск: ярлык «voxecho» в меню приложений (или voxecho-core в терминале)."
echo "   Хоткеи в GNOME пропишутся автоматически при первом запуске."
echo "   Модель whisper скачается при первом распознавании (~500 МБ для small)."
if [ "$NEED_RELOGIN" = 1 ]; then
  echo ""
  echo "⚠  ВАЖНО: вы добавлены в группу input — ПЕРЕЛОГИНЬТЕСЬ,"
  echo "   иначе вставка текста (ydotool) не заработает."
fi
