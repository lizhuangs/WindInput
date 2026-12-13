#!/usr/bin/python3
"""清风单次听写宿主。仅复用社区录音与识别模块，由清风持有输入焦点。"""

import asyncio
import fcntl
import os
from pathlib import Path
import sys


async def dictate(session):
    loop = asyncio.get_running_loop()
    control = bytearray()

    def read_command():
        data = os.read(0, 64)
        control.extend(data)
        # 协议仅允许一次 stop，其他命令、断开或重复停止均取消。
        if data and not session.stop.is_set() and b"stop\n".startswith(control):
            if control == b"stop\n":
                session.stop.set()
            return
        session.cancel.set()
        loop.remove_reader(0)

    loop.add_reader(0, read_command)
    try:
        result = await session.run()
    finally:
        loop.remove_reader(0)
    text = result.get("text")
    if session.cancel.is_set() or not session.stop.is_set() or not text or not text.strip():
        return 1
    if len(text.encode()) > 65536 or any(ord(c) < 32 or ord(c) == 127 for c in text):
        return 1
    sys.stdout.buffer.write(b"final " + text.encode())
    sys.stdout.buffer.flush()
    return 0


def main():
    config = Path(os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config")
    root = (config / "WindInput/voice-bridge").resolve(strict=True)
    if not (root / "bridge/audio.py").is_file():
        return 1
    sys.path.insert(0, str(root / "bridge"))
    from audio import Session

    def on_event(kind, _):
        if kind == "recording":
            print("ready", flush=True)

    # 同一用户同时只允许一个清风听写会话访问录音设备与凭据缓存。
    lock = Path(os.environ["XDG_RUNTIME_DIR"]) / "windinput-native-voice.lock"
    with lock.open("a") as stream:
        fcntl.flock(stream, fcntl.LOCK_EX | fcntl.LOCK_NB)
        session = Session(on_event, os.getenv("DOUBAO_AUDIO_SOURCE"), organize=False)
        return asyncio.run(dictate(session))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        print(f"Native voice failed ({type(error).__name__})", file=sys.stderr)
        sys.exit(1)
