#!/usr/bin/env bash
# Обновление voxecho из git-репозитория: pull -> пересборка -> переустановка
# -> перезапуск. Запускать из любого места: ./scripts/update.sh
set -euo pipefail
cd "$(dirname "$0")/.."

bold() { printf '\033[1m%s\033[0m\n' "$*"; }

if [ ! -d .git ]; then
  echo "❌ Это не git-репозиторий. Обновление работает только для установки через git clone."
  exit 1
fi

# ---------------------------------------------------------------- 1. git pull
bold "→ Проверяю обновления"
git fetch --quiet
LOCAL=$(git rev-parse @)
REMOTE=$(git rev-parse '@{u}' 2>/dev/null) || {
  echo "❌ У текущей ветки нет upstream. Настройте: git branch --set-upstream-to=origin/main"
  exit 1
}

if [ "$LOCAL" = "$REMOTE" ]; then
  echo "✅ Уже актуальная версия ($(git rev-parse --short @))."
  exit 0
fi

echo "  доступно обновление: $(git rev-parse --short @) → $(git rev-parse --short '@{u}')"
git log --oneline "@..@{u}" | head -20

# --ff-only: если были локальные правки кода — обновление честно упадёт,
# а не создаст тихий merge; тогда разбираться вручную (git stash / commit)
git pull --ff-only

# ---------------------------------------------------------------- 2. зависимости sidecar
bold "→ Обновляю python-зависимости"
VENV="$HOME/.local/share/voxecho/venv"
if [ -d "$VENV" ]; then
  "$VENV/bin/pip" install --upgrade -q -r sidecar/requirements.txt
fi

# ---------------------------------------------------------------- 3. пересборка + установка
bold "→ Пересобираю"
cargo build --release

bold "→ Переустанавливаю"
./scripts/install.sh

# ---------------------------------------------------------------- 4. перезапуск
bold "→ Перезапускаю voxecho"
if systemctl --user is-active --quiet voxecho.service; then
  systemctl --user restart voxecho.service
  echo "  перезапущен systemd-сервис"
elif pgrep -x voxecho-core > /dev/null; then
  pkill -x voxecho-core
  sleep 1
  nohup "$HOME/.local/bin/voxecho-core" > /dev/null 2>&1 &
  echo "  процесс перезапущен"
else
  echo "  voxecho не был запущен — просто запустите его"
fi

echo ""
bold "✅ Обновлено до $(git rev-parse --short @)."
