# voxecho — local voice dictation for Linux (a Wispr Flow alternative)

Press a hotkey → speak → the transcribed text appears wherever your cursor was.
Speech recognition runs **fully locally** (faster-whisper) — no cloud, no accounts.

Target environment: **Manjaro Linux, Wayland** (Hyprland / Sway / GNOME / KDE).

```
compositor hotkey → voxctl → unix socket → voxecho-core (Tauri)
                                              ├─ overlay "pill" (waveform)
                                              ├─ cpal (microphone) + webrtc-vad
                                              ├─ stt_sidecar.py (faster-whisper)
                                              └─ wl-copy + ydotool (Ctrl+V)
```

> Русскоязычная версия этого README (с подробной инструкцией): [README.md](README.md)

---

## 0. Quick install on a new machine (Manjaro/Arch)

```bash
git clone <your-repo-url> voxecho
cd voxecho
./scripts/setup.sh
```

`setup.sh` runs steps 1–5 below in one command: installs packages, sets up
ydotool (udev rule, group, daemon), creates the Python venv, builds the
project, installs it with a desktop shortcut, and prepares the systemd
service. The script is idempotent — safe to run again. After the first run,
**log out and back in** (for the `input` group to take effect); the Whisper
model downloads on first transcription.

Updating to the latest version from the repo:

```bash
./scripts/update.sh   # git pull → rebuild → reinstall → restart
```

Sections 1–5 below walk through the same steps manually, if you want more control.

## 1. System dependencies

```bash
# Manjaro / Arch
sudo pacman -S --needed rust webkit2gtk-4.1 gtk3 libappindicator-gtk3 \
    wl-clipboard ydotool python
```

| Package | Purpose |
|---|---|
| `rust` | building the workspace |
| `webkit2gtk-4.1`, `gtk3` | Tauri runtime |
| `libappindicator-gtk3` | tray icon |
| `wl-clipboard` | `wl-copy` — Wayland clipboard |
| `ydotool` | Ctrl+V emulation via `/dev/uinput` |

## 2. Setting up ydotool (one-time)

`ydotool` writes to `/dev/uinput`, which requires non-root access.

```bash
# 1. udev rule: uinput access for the input group
sudo tee /etc/udev/rules.d/99-uinput.rules > /dev/null <<'EOF'
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
EOF

# 2. Add yourself to the input group
sudo usermod -aG input "$USER"

# 3. Apply (or log out and back in)
sudo udevadm control --reload-rules && sudo modprobe uinput
```

Run the `ydotoold` daemon as a **user systemd service**:

```bash
mkdir -p ~/.config/systemd/user
tee ~/.config/systemd/user/ydotoold.service > /dev/null <<'EOF'
[Unit]
Description=ydotool daemon (uinput backend)

[Service]
ExecStart=/usr/bin/ydotoold --socket-path=%t/.ydotool_socket --socket-own=%U:%G
Restart=on-failure

[Install]
WantedBy=default.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now ydotoold.service
```

⚠️ After being added to the `input` group you need to **log out and back
in**. Check with: `ydotool key 29:1 29:0` — should not report Permission denied.

If your distro's client looks for the socket somewhere else, add this to
your session environment: `export YDOTOOL_SOCKET="$XDG_RUNTIME_DIR/.ydotool_socket"`.

## 3. Python environment for the STT sidecar

```bash
mkdir -p ~/.local/share/voxecho
python -m venv ~/.local/share/voxecho/venv
~/.local/share/voxecho/venv/bin/pip install -r sidecar/requirements.txt
```

The core automatically uses `~/.local/share/voxecho/venv/bin/python` if the
venv exists, otherwise falls back to the system `python3`. The Whisper model
downloads on first run (~500 MB for `small`, cached in `~/.cache/huggingface`).

For GPU (CUDA): you'll additionally need cuBLAS/cuDNN — see the
faster-whisper docs; set `device = "cuda"` in the config.

## 4. Build and install

```bash
cd voxecho
cargo build --release
./scripts/install.sh
```

`install.sh` installs the binaries to `~/.local/bin`, the sidecar to
`~/.local/share/voxecho`, an icon, and an **entry in the application menu**
— voxecho can then be launched like a regular app. The app is single
instance: launching it again from the shortcut just focuses the window of
the already-running process instead of starting a second one.

## 5. Run and verify

```bash
voxecho-core &      # tray icon appears, no window shown
voxctl toggle       # from a terminal: the pill should appear and recording should start
```

Autostart (user systemd service):

```bash
tee ~/.config/systemd/user/voxecho.service > /dev/null <<'EOF'
[Unit]
Description=voxecho — local voice dictation
After=graphical-session.target ydotoold.service

[Service]
ExecStart=%h/.local/bin/voxecho-core
Restart=on-failure

[Install]
WantedBy=graphical-session.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now voxecho.service
```

## 6. Global hotkey

**GNOME: nothing to do.** On startup, voxecho registers **both** hotkeys
from the config via gsettings: `<Alt>r` — dictation, `<Alt><Shift>r` —
"transcribe and translate to English". You can change the combinations in
the Settings window — they apply immediately on save.

Commands for bindings (compositor or terminal):

| Command | Action |
|---|---|
| `voxctl toggle` | start/stop dictation |
| `voxctl toggle-translate` | start/stop recording with translation to English |
| `voxctl push-start` / `voxctl push-stop` | push-to-talk (press/release) |
| `voxctl show` | show the main window |

Equivalent without voxctl: `voxecho-core --toggle`, `voxecho-core --toggle-translate`, etc.

On other compositors, apps cannot intercept global hotkeys (a Wayland
limitation) — the hotkey is bound by the compositor itself to run `voxctl`:

### Hyprland (`~/.config/hypr/hyprland.conf`)

```
# toggle mode (Alt+R) and translate-to-English (Alt+Shift+R)
bind = ALT, R, exec, voxctl toggle
bind = ALT SHIFT, R, exec, voxctl toggle-translate

# push-to-talk: press -> start, release -> stop
bind  = ALT, T, exec, voxctl push-start
bindr = ALT, T, exec, voxctl push-stop

# precise pill positioning (the compositor controls window placement):
windowrulev2 = float, title:^(voxecho overlay)$
windowrulev2 = pin, title:^(voxecho overlay)$
windowrulev2 = noborder, title:^(voxecho overlay)$
windowrulev2 = move 50%-140 100%-92, title:^(voxecho overlay)$
```

### Sway (`~/.config/sway/config`)

```
bindsym $mod+r exec voxctl toggle

# push-to-talk
bindsym --no-repeat $mod+t exec voxctl push-start
bindsym --release   $mod+t exec voxctl push-stop

for_window [title="^voxecho overlay$"] floating enable, sticky enable, border none
```

### GNOME — manual (if auto-registration didn't work)

```bash
./scripts/setup-hotkey-gnome.sh              # voxctl in ~/.local/bin
./scripts/setup-hotkey-gnome.sh /path/voxctl # or an explicit path
```

The script does the same thing the app does on startup: it adds a custom
keybinding `<Alt>r` → `voxctl toggle` without clobbering existing hotkeys.
Verify with: `gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings`
— the list should contain the `.../voxecho/` path.

⚠️ GNOME does not support press/release bindings — push-to-talk is only
available on Hyprland/Sway; use toggle mode on GNOME.

### KDE Plasma

System Settings → Shortcuts → Custom Shortcuts → Command: `voxctl toggle`.

## 7. Configuration

`~/.config/voxecho/config.toml` (created automatically, also editable from
the "Settings" window via the tray icon):

```toml
[stt]
model = "small"        # tiny | base | small | medium | large-v3
device = "auto"        # cpu | cuda | auto
language = "ru"        # "auto" for auto-detection

[hotkey]
mode = "toggle"                    # toggle | push_to_talk
binding = "<Alt>r"                 # dictation; applied automatically on GNOME
binding_translate = "<Alt><Shift>r" # transcribe and translate to English

[injection]
mode = "auto"          # auto (clipboard + ydotool paste) | clipboard_only

[ui]
accent_color = "#7C5CFF"
```

Sockets: `~/.local/share/voxecho/voxecho.sock` (commands),
`~/.local/share/voxecho/stt.sock` (STT).

## 8. Behavior

- On launch, the **main window** opens: a large record button, status, and
  a recognition history with a "Copy" button (dictaphone mode). Closing the
  window (✕) hides it to the tray — hotkey recording keeps working in the
  background; bring the window back via "Open voxecho" in the tray menu.
- **Alt+R** works two ways: inside the app window — always; globally (in
  any app) — after binding it in the compositor (section 6; a ready-made
  script is provided for GNOME).
- **Toggle**: tap the hotkey — starts recording; tap again **or 1.5s of
  silence** — stops.
- **Translate (Alt+Shift+R / `voxctl toggle-translate`)**: same as above,
  but the result is English text regardless of the spoken language (uses
  Whisper's built-in `translate` task, no separate model needed). Pressing
  either hotkey again stops the recording.
- **Push-to-talk**: records while the hotkey is held down.
- 60s max per recording (protects against a stuck hotkey).
- After recognition, the text is inserted into the field that had focus
  (clipboard + Ctrl+V). If pasting fails (ydotool not set up), the text
  stays in the clipboard and the pill shows a 📋 icon.
- **History**: the last 200 recognized phrases are saved to
  `~/.local/share/voxecho/history.json` and survive an app restart. Use the
  "Clear" button in the main window to wipe it (with a confirmation prompt).

## 9. Troubleshooting

| Symptom | Cause / fix |
|---|---|
| `voxctl: failed to connect` | voxecho-core isn't running |
| Hotkey only works while the window is focused | global binding isn't registered — see the checklist below |
| Text is in the clipboard but doesn't paste | ydotoold isn't running / no uinput permissions — section 2 |
| Long "processing" spinner on first run | the Whisper model is downloading/loading |
| Pill isn't centered at the bottom | the compositor ignores `set_position` — add a windowrule (section 6) |
| No tray icon (GNOME) | you need the AppIndicator extension (`gnome-shell-extension-appindicator`) |

### Checklist: global hotkey doesn't fire (GNOME)

```bash
# 1. Is the "socket -> recording" chain even alive? This should start recording:
voxctl toggle          # or: ~/.local/bin/voxecho-core --toggle

# 2. Is the binding registered?
gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings
# the list should contain the .../voxecho/ path

# 3. What's actually set?
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/ binding
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/ command
# the command should point to a binary that actually exists (check with ls)

# 4. Force re-registration: Settings → "Apply hotkey now"
#    (the button shows the binding/command that were actually written)
```

If step 1 works but the hotkey doesn't — the combination is taken by the
system (GNOME Settings → Keyboard → Keyboard Shortcuts → search for Alt+R),
or the gsettings entry is missing/points to a non-existent path (steps 2–3).

Logs: `journalctl --user -u voxecho -f` (or stderr when launched from a
terminal) — the sidecar logs there too; hotkey registration logs lines
starting with `[hotkey] …`.
