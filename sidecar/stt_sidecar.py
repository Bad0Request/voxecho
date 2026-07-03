#!/usr/bin/env python3
"""STT sidecar для voxecho.

Держит модель faster-whisper загруженной в памяти постоянно (никаких холодных
стартов на каждую фразу), слушает unix-сокет, принимает PCM (16kHz mono i16,
base64) построчным JSON и отвечает {"text": "..."}.

Конфигурация — через переменные окружения, которые выставляет Rust-ядро
из ~/.config/voxecho/config.toml:
  VOXECHO_MODEL     tiny | base | small | medium | large-v3   (default: small)
  VOXECHO_DEVICE    cpu | cuda | auto                          (default: auto)
  VOXECHO_STT_SOCK  путь до сокета (default: ~/.local/share/voxecho/stt.sock)
"""

import base64
import json
import os
import socket
import sys

import numpy as np
from faster_whisper import WhisperModel

MODEL_NAME = os.environ.get("VOXECHO_MODEL", "small")
DEVICE = os.environ.get("VOXECHO_DEVICE", "auto")
SOCK_PATH = os.environ.get("VOXECHO_STT_SOCK") or os.path.expanduser(
    "~/.local/share/voxecho/stt.sock"
)


def log(msg: str) -> None:
    # stderr наследуется Rust-ядром — сообщения видны в его логах
    print(f"[stt_sidecar] {msg}", file=sys.stderr, flush=True)


def load_model() -> WhisperModel:
    # int8 — лучший компромисс скорость/качество на CPU;
    # float16 — стандарт для CUDA
    compute_type = "float16" if DEVICE == "cuda" else "int8"
    log(f"загружаю модель '{MODEL_NAME}' (device={DEVICE}, compute={compute_type})…")
    model = WhisperModel(MODEL_NAME, device=DEVICE, compute_type=compute_type)
    log("модель загружена")
    return model


MODEL = load_model()  # загружается ОДИН раз при старте процесса


def transcribe(audio_bytes: bytes, lang: str | None, task: str = "transcribe") -> str:
    audio = np.frombuffer(audio_bytes, dtype=np.int16).astype(np.float32) / 32768.0
    segments, _ = MODEL.transcribe(
        audio,
        language=lang,        # для task=translate это язык ИСХОДНОЙ речи (или None=авто)
        task=task,            # "transcribe" | "translate" (перевод на английский, встроен в whisper)
        beam_size=1,          # скорость важнее на диктовке
        vad_filter=True,      # второй VAD-проход режет остаточную тишину
    )
    return " ".join(seg.text.strip() for seg in segments).strip()


def handle_connection(conn: socket.socket) -> None:
    data = b""
    while chunk := conn.recv(1 << 16):
        data += chunk
        if data.endswith(b"\n"):
            break
    if not data.strip():
        return
    try:
        req = json.loads(data)
        if req.get("cmd") == "ping":
            resp = {"ok": True}
        else:
            lang = req.get("lang")
            if lang in (None, "", "auto"):
                lang = None  # None -> автоопределение языка whisper-ом
            task = req.get("task") or "transcribe"
            if task not in ("transcribe", "translate"):
                task = "transcribe"
            text = transcribe(base64.b64decode(req["audio_b64"]), lang, task)
            log(f"{task}: {len(text)} символов")
            resp = {"text": text}
    except Exception as e:  # noqa: BLE001 — sidecar не должен умирать от кривого запроса
        log(f"ошибка обработки запроса: {e}")
        resp = {"error": str(e)}
    conn.sendall((json.dumps(resp, ensure_ascii=False) + "\n").encode())


def main() -> None:
    os.makedirs(os.path.dirname(SOCK_PATH), exist_ok=True)
    if os.path.exists(SOCK_PATH):
        os.remove(SOCK_PATH)  # сокет мог остаться от предыдущего запуска
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(SOCK_PATH)
    os.chmod(SOCK_PATH, 0o600)  # сокет доступен только владельцу
    srv.listen(1)
    log(f"слушаю {SOCK_PATH}")
    while True:
        conn, _ = srv.accept()
        with conn:
            handle_connection(conn)


if __name__ == "__main__":
    main()
