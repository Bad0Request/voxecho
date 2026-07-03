#!/usr/bin/env bash
# Глобальный хоткей Alt+R -> voxctl toggle для GNOME (запустить один раз).
set -euo pipefail

VOXCTL="${1:-$HOME/.local/bin/voxctl}"
if ! command -v "$VOXCTL" >/dev/null 2>&1 && [ ! -x "$VOXCTL" ]; then
  echo "⚠ voxctl не найден по пути '$VOXCTL'."
  echo "  Использование: $0 [/путь/до/voxctl]"
  exit 1
fi

BASE="org.gnome.settings-daemon.plugins.media-keys"
KEYPATH="/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/"

# добавляем наш keybinding в список, не затирая существующие
current=$(gsettings get $BASE custom-keybindings)
if [[ "$current" != *"$KEYPATH"* ]]; then
  if [[ "$current" == "@as []" || "$current" == "[]" ]]; then
    new="['$KEYPATH']"
  else
    new="${current%]}, '$KEYPATH']"
  fi
  gsettings set $BASE custom-keybindings "$new"
fi

gsettings set "$BASE.custom-keybinding:$KEYPATH" name "voxecho toggle"
gsettings set "$BASE.custom-keybinding:$KEYPATH" command "$VOXCTL toggle"
gsettings set "$BASE.custom-keybinding:$KEYPATH" binding "<Alt>r"

echo "✅ Готово: Alt+R -> $VOXCTL toggle (работает глобально, в любом приложении)"
