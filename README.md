# voxecho — локальный голосовой ввод (аналог Wispr Flow)

Нажал хоткей → сказал → текст появился в поле, где стоял курсор.
Распознавание — **полностью локальное** (faster-whisper), никакого облака.

Целевая среда: **Manjaro Linux, Wayland** (Hyprland / Sway / GNOME / KDE).

```
хоткей композитора → voxctl → unix socket → voxecho-core (Tauri)
                                              ├─ overlay-«таблетка» (waveform)
                                              ├─ cpal (микрофон) + webrtc-vad
                                              ├─ stt_sidecar.py (faster-whisper)
                                              └─ wl-copy + ydotool (Ctrl+V)
```

> English version of this README: [README.en.md](README.en.md)

---

## 0. Быстрая установка на новой машине (Manjaro/Arch)

```bash
git clone <url-вашего-репозитория> voxecho
cd voxecho
./scripts/setup.sh
```

`setup.sh` делает всё разделы 1–5 одной командой: ставит пакеты, настраивает
ydotool (udev, группа, демон), создаёт python-venv, собирает, устанавливает
с ярлыком и готовит systemd-сервис. Скрипт идемпотентен — безопасно
запускать повторно. После первого запуска **перелогиньтесь** (группа `input`),
модель whisper скачается при первом распознавании.

Обновление до свежей версии из репозитория:

```bash
./scripts/update.sh   # git pull → пересборка → переустановка → перезапуск
```

Разделы 1–5 ниже — то же самое по шагам, если нужен ручной контроль.

## 1. Системные зависимости

```bash
# Manjaro / Arch
sudo pacman -S --needed rust webkit2gtk-4.1 gtk3 libappindicator-gtk3 \
    wl-clipboard ydotool python
```

| Пакет | Зачем |
|---|---|
| `rust` | сборка воркспейса |
| `webkit2gtk-4.1`, `gtk3` | рантайм Tauri |
| `libappindicator-gtk3` | иконка в трее |
| `wl-clipboard` | `wl-copy` — буфер обмена Wayland |
| `ydotool` | эмуляция Ctrl+V через `/dev/uinput` |

## 2. Настройка ydotool (один раз)

`ydotool` пишет в `/dev/uinput`, для этого нужен доступ без root.

```bash
# 1. Правило udev: доступ к uinput для группы input
sudo tee /etc/udev/rules.d/99-uinput.rules > /dev/null <<'EOF'
KERNEL=="uinput", GROUP="input", MODE="0660", OPTIONS+="static_node=uinput"
EOF

# 2. Добавить себя в группу input
sudo usermod -aG input "$USER"

# 3. Применить (или перелогиниться)
sudo udevadm control --reload-rules && sudo modprobe uinput
```

Демон `ydotoold` как **user systemd-сервис**:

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

⚠️ После добавления в группу `input` нужно **перелогиниться**. Проверка:
`ydotool key 29:1 29:0` — не должно быть ошибки Permission denied.

Если в пакете вашего дистрибутива клиент ищет сокет в другом месте, добавьте
в окружение сессии: `export YDOTOOL_SOCKET="$XDG_RUNTIME_DIR/.ydotool_socket"`.

## 3. Python-окружение для STT sidecar

```bash
mkdir -p ~/.local/share/voxecho
python -m venv ~/.local/share/voxecho/venv
~/.local/share/voxecho/venv/bin/pip install -r sidecar/requirements.txt
```

Ядро автоматически использует `~/.local/share/voxecho/venv/bin/python`, если
venv существует, иначе — системный `python3`. Модель whisper скачается при
первом запуске (для `small` ~500 МБ, кэш в `~/.cache/huggingface`).

Для GPU (CUDA): дополнительно нужны cuBLAS/cuDNN — см. документацию
faster-whisper; в конфиге поставьте `device = "cuda"`.

## 4. Сборка и установка

```bash
cd voxecho
cargo build --release
./scripts/install.sh
```

`install.sh` ставит бинарники в `~/.local/bin`, sidecar в
`~/.local/share/voxecho`, иконку и **ярлык в меню приложений** —
запускать voxecho можно как обычную программу. Приложение — single
instance: повторный запуск через ярлык откроет окно уже работающего
экземпляра, а не второй процесс.

## 5. Запуск и проверка

```bash
voxecho-core &      # появится иконка в трее, окон не будет
voxctl toggle       # из терминала: должна показаться таблетка и начаться запись
```

Автозапуск (user systemd-сервис):

```bash
tee ~/.config/systemd/user/voxecho.service > /dev/null <<'EOF'
[Unit]
Description=voxecho — локальный голосовой ввод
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

## 6. Глобальный хоткей

**GNOME: ничего делать не нужно.** При запуске voxecho сам прописывает
**оба** хоткея из конфига через gsettings: `<Alt>r` — диктовка,
`<Alt><Shift>r` — «распознай и переведи на английский». Сменить комбинации
можно в окне «Настройки» — применяются сразу при сохранении.

Команды для биндов (композитор или терминал):

| Команда | Действие |
|---|---|
| `voxctl toggle` | старт/стоп диктовки |
| `voxctl toggle-translate` | старт/стоп записи с переводом на английский |
| `voxctl push-start` / `voxctl push-stop` | push-to-talk (press/release) |
| `voxctl show` | показать главное окно |

Аналог без voxctl: `voxecho-core --toggle`, `voxecho-core --toggle-translate` и т.д.

На других композиторах приложения не могут перехватывать глобальные
хоткеи (ограничение Wayland) — хоткей биндится средствами композитора
на команду `voxctl`:

### Hyprland (`~/.config/hypr/hyprland.conf`)

```
# toggle-режим (Alt+R) и перевод на английский (Alt+Shift+R)
bind = ALT, R, exec, voxctl toggle
bind = ALT SHIFT, R, exec, voxctl toggle-translate

# push-to-talk: press -> старт, release -> стоп
bind  = ALT, T, exec, voxctl push-start
bindr = ALT, T, exec, voxctl push-stop

# точное позиционирование таблетки (композитор управляет размещением окон):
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

### GNOME — вручную (если авто-регистрация не сработала)

```bash
./scripts/setup-hotkey-gnome.sh              # voxctl в ~/.local/bin
./scripts/setup-hotkey-gnome.sh /путь/voxctl # или явный путь
```

Скрипт делает то же, что приложение при старте: добавляет custom keybinding
`<Alt>r` → `voxctl toggle`, не затирая уже существующие хоткеи.
Проверка: `gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings`
— в списке должен быть путь `.../voxecho/`.

⚠️ GNOME не поддерживает бинды на press/release — push-to-talk доступен
только на Hyprland/Sway; на GNOME используйте toggle-режим.

### KDE Plasma

Параметры системы → Сочетания клавиш → Свои сочетания → Команда: `voxctl toggle`.

## 7. Конфигурация

`~/.config/voxecho/config.toml` (создаётся автоматически, редактируется
также через окно «Настройки» из трея):

```toml
[stt]
model = "small"        # tiny | base | small | medium | large-v3
device = "auto"        # cpu | cuda | auto
language = "ru"        # "auto" для автоопределения

[hotkey]
mode = "toggle"                    # toggle | push_to_talk
binding = "<Alt>r"                 # диктовка; в GNOME применяется автоматически
binding_translate = "<Alt><Shift>r" # распознать и перевести на английский

[injection]
mode = "auto"          # auto (буфер + ydotool paste) | clipboard_only

[ui]
accent_color = "#7C5CFF"
```

Сокеты: `~/.local/share/voxecho/voxecho.sock` (команды),
`~/.local/share/voxecho/stt.sock` (STT).

## 8. Поведение

- При запуске открывается **главное окно**: большая кнопка записи, статус
  и история распознаваний с кнопкой «Скопировать» (режим диктофона).
  Закрытие окна (✕) прячет его в трей — запись по хоткею продолжает работать
  фоном; вернуть окно: клик по пункту «Открыть voxecho» в трее.
- **Alt+R** работает двумя способами: внутри окна приложения — всегда;
  глобально (в любом приложении) — после бинда в композиторе (раздел 6,
  для GNOME — готовый скрипт).
- **Toggle**: тап хоткея — запись; повторный тап **или тишина 1.5с** — стоп.
- **Перевод (Alt+Shift+R / `voxctl toggle-translate`)**: то же самое, но
  результат — английский текст независимо от языка речи (встроенная задача
  `translate` в Whisper, отдельная модель не нужна). Повторное нажатие
  любого из двух хоткеев останавливает запись.
- **Push-to-talk**: запись, пока хоткей зажат.
- Максимум 60с на одну запись (защита от зависшего хоткея).
- После распознавания текст вставляется в поле, где стоял курсор
  (буфер + Ctrl+V). Если вставить не удалось (ydotool не настроен) —
  текст остаётся в буфере обмена, на таблетке значок 📋.

## 9. Диагностика

| Симптом | Причина / решение |
|---|---|
| `voxctl: не удалось подключиться` | voxecho-core не запущен |
| Хоткей работает только при активном окне | глобальный бинд не зарегистрирован — см. чек-лист ниже |
| Текст в буфере, но не вставляется | ydotoold не запущен / нет прав на uinput — раздел 2 |
| Долгое «обрабатываю» при первом запуске | скачивается/загружается модель whisper |
| Таблетка не по центру снизу | композитор игнорирует set_position — добавьте windowrule (раздел 6) |
| Нет иконки в трее (GNOME) | нужно расширение AppIndicator (`gnome-shell-extension-appindicator`) |

### Чек-лист: глобальный хоткей не срабатывает (GNOME)

```bash
# 1. Цепочка «сокет → запись» вообще жива? Должна начаться запись:
voxctl toggle          # или: ~/.local/bin/voxecho-core --toggle

# 2. Бинд зарегистрирован?
gsettings get org.gnome.settings-daemon.plugins.media-keys custom-keybindings
# в списке должен быть путь .../voxecho/

# 3. Что именно прописано?
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/ binding
gsettings get org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/voxecho/ command
# команда должна указывать на существующий бинарник (проверьте ls по этому пути)

# 4. Принудительно перерегистрировать: Настройки → «Применить хоткей сейчас»
#    (кнопка показывает фактически записанные binding и command)
```

Если п.1 работает, а хоткей нет — комбинация занята системой
(Настройки GNOME → Клавиатура → Комбинации клавиш → поиск по Alt+R)
или запись в gsettings отсутствует/указывает на несуществующий путь (п.2–3).

Логи: `journalctl --user -u voxecho -f` (или stderr при запуске из терминала) —
туда же пишет sidecar; регистрация хоткея логируется строками `[hotkey] …`.
