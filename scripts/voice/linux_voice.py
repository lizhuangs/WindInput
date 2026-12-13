#!/usr/bin/env python3
"""独占前缀的豆包听写宿主。默认只通过标准输入输出与 Fcitx5 通信。"""
import argparse
import ctypes
import fcntl
import json
import os
from pathlib import Path
import secrets
import select
import shutil
import subprocess
import sys
import tempfile
import time

from run_trial import check_build


VERSION = "DoubaoIME/versions/v1.1.3.7"
MARKER = ".wind-voice-v1"
QUIET = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def prepare(prefix, app, host, wine):
    check_build(app)
    if not host.is_file() or prefix.exists():
        raise ValueError("Expected a host executable and a new prefix")
    prefix.mkdir(mode=0o700, parents=True)
    drive = prefix / "drive_c"
    try:
        subprocess.run([wine, "wineboot", "-u"], check=True, timeout=90, **QUIET)
    except subprocess.CalledProcessError:
        # 单独解包 Debian Wine 时，安装触发器没有为新前缀补齐 zlib。
        source = Path("/usr/x86_64-w64-mingw32/lib/zlib1.dll")
        target = drive / "windows/system32/zlib1.dll"
        if target.exists() or not source.is_file() or not target.parent.is_dir():
            raise
        shutil.copyfile(source, target)
        subprocess.run([wine, "wineboot", "-u"], check=True, timeout=90, **QUIET)
    shutil.copytree(app, drive / VERSION)
    shutil.copyfile(host, drive / "wine_host.exe")
    for key, name, data in [(r"Explorer\Desktops", "Default", "1280x800"),
                            ("Explorer", "Desktop", "Default")]:
        subprocess.run([wine, "reg", "add", "HKCU\\Software\\Wine\\" + key,
                        "/v", name, "/d", data, "/f"], check=True, timeout=15, **QUIET)
    subprocess.run([wine, "regsvr32.exe", "/s", "tsf-oime-core.dll"],
                   cwd=drive / VERSION, check=True, timeout=20, **QUIET)
    # 等待注册表写回，再允许后续会话使用此前缀。
    server = shutil.which("wineserver") or shutil.which("wineserver64")
    if not server:
        raise RuntimeError("Missing wineserver")
    subprocess.run([server, "-w"], timeout=30, check=True, **QUIET)
    (prefix / MARKER).touch(exist_ok=False)


def private_display(directory):
    # 只有收到本进程创建的 Xvfb 就绪字节，才允许在这个 DISPLAY 中驱动按键。
    display = f":{1000 + secrets.randbelow(20000)}"
    authority = directory / "authority"
    authority.touch(mode=0o600)
    subprocess.run(["xauth", "-f", str(authority), "source", "-"],
                   input=f"add {display} . {secrets.token_hex(16)}\n".encode(),
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=3)
    reader, writer = os.pipe()
    try:
        server = subprocess.Popen(["Xvfb", display, "-displayfd", str(writer), "-auth", str(authority),
                                   "-nolisten", "tcp", "-screen", "0", "1280x800x24"],
                                  pass_fds=(writer,), **QUIET)
        if (not select.select([reader], [], [], 5)[0]
                or os.read(reader, 64).strip() != display[1:].encode() or server.poll() is not None):
            raise RuntimeError("Private display unavailable")
    finally:
        os.close(reader)
        os.close(writer)
    os.environ.update(DISPLAY=display, XAUTHORITY=str(authority), WIND_VOICE_XVFB=display)
    return server


def recording():
    raw = subprocess.check_output(["pactl", "-f", "json", "list", "source-outputs"],
                                  timeout=2, stderr=subprocess.DEVNULL)
    return any(s.get("properties", {}).get("application.name") == "ImeService.exe"
               and not s.get("corked", False) for s in json.loads(raw))


def control(timeout):
    if not select.select([0], [], [], timeout)[0]:
        return None
    # 管道关闭、取消、未知命令均终止。只认一次完整的 stop。
    if os.read(0, 64) != b"stop\n":
        raise RuntimeError("Cancelled")
    return "stop"


def alt_key():
    x11 = ctypes.CDLL("libX11.so.6")
    xtest = ctypes.CDLL("libXtst.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    display = ctypes.c_void_p(x11.XOpenDisplay(None))
    if not display:
        raise RuntimeError("Cannot open private display")
    # xdotool 的 Alt_R 在部分键盘映射上还会发出左 Alt，直接投递右侧硬件键。
    right = x11.XKeysymToKeycode(display, ctypes.c_ulong(0xffea))
    if not right:
        raise RuntimeError("No right Alt key")

    def send(down):
        if not xtest.XTestFakeKeyEvent(display, right, int(down), ctypes.c_ulong(0)):
            raise RuntimeError("Key dispatch failed")
        x11.XSync(display, 0)

    return send


def start_host(wine, app, service):
    # 冷启动时服务和 TSF 初始化可能相撞。只在发送首个按键前，对已退出的宿主再试一次。
    deadline = time.monotonic() + 26
    for attempt in range(2):
        if control(0.3):
            raise RuntimeError("Stopped during startup")
        if service.poll() is not None:
            raise RuntimeError(f"Service unavailable ({service.returncode})")
        host = subprocess.Popen([wine, "C:/wine_host.exe", "--private-capture"], cwd=app,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, bufsize=0)
        assert host.stdout
        active = select.select([0, host.stdout], [], [], max(0, deadline - time.monotonic()))[0]
        if 0 in active or host.stdout not in active:
            raise RuntimeError("Startup cancelled or timed out")
        line = host.stdout.readline(64).strip()
        if line == b"host_focus=ready":
            return host
        code = host.wait(timeout=1)
        host.stdout.close()
        if line or attempt or code not in (2, 3, 4, 5, 6, 8):
            raise RuntimeError(f"Host unavailable ({code})")
    raise RuntimeError("Host unavailable")


def start_service(wine, app):
    # 先由只读查询等待 Wine 桌面初始化，避免两个进程同时冷启动。
    for attempt in range(2):
        if control(0):
            raise RuntimeError("Stopped during startup")
        desktop = subprocess.run([wine, "reg", "query", r"HKCU\Software\Wine\Explorer", "/v", "Desktop"],
                                 timeout=10, **QUIET)
        if desktop.returncode:
            if attempt:
                raise RuntimeError("Wine desktop unavailable")
            continue
        service = subprocess.Popen([wine, "ImeService.exe"], cwd=app, **QUIET)
        if control(0.5):
            raise RuntimeError("Stopped during startup")
        if service.poll() is None:
            return service
    raise RuntimeError("Service exited before recording")


def capture(prefix, wine, display):
    app = prefix / "drive_c" / VERSION
    check_build(app)
    if recording() or control(0):
        raise RuntimeError("Busy or cancelled")
    service = start_service(wine, app)
    host = start_host(wine, app, service)
    # 服务第一次启动时，命名管道早于语音热键注册就绪。
    if control(1.5):
        raise RuntimeError("Stopped during startup")
    subprocess.run(["xdotool", "mousemove", "140", "160", "click", "1"],
                   timeout=3, check=True, **QUIET)
    if control(0.35) or recording() or host.poll() is not None:
        raise RuntimeError("Host lost")
    alt = alt_key()
    if control(0) or display.poll() is not None or service.poll() is not None:
        raise RuntimeError("Stopped before keypress")
    alt(True)
    try:
        deadline = time.monotonic() + 8
        while not recording():
            if control(0.08) or time.monotonic() >= deadline or host.poll() is not None:
                raise RuntimeError("Recording unavailable")
        print("ready", flush=True)
        deadline = time.monotonic() + 65
        while not control(0.25):
            if (time.monotonic() >= deadline or display.poll() is not None
                    or service.poll() is not None or host.poll() is not None):
                raise RuntimeError("Session ended")
    finally:
        alt(False)
    deadline = time.monotonic() + 16
    reply = None
    while time.monotonic() < deadline:
        if control(0.05) or service.poll() is not None or display.poll() is not None:
            break
        if reply is None:
            if host.stdout not in select.select([host.stdout], [], [], 0)[0]:
                continue
            reply, _ = host.communicate(timeout=2)
            if host.returncode or not reply.startswith(b"final ") or len(reply) > 65542:
                break
            text = reply[6:].decode("utf-8")
            if not text.strip() or any(ord(c) < 32 or c == "\x7f" for c in text):
                break
        # 最终文字和音频状态来自两个进程，任一先到都要在同一截止时间内等到另一项。
        if recording():
            continue
        if time.monotonic() >= deadline or control(0):
            break
        sys.stdout.buffer.write(reply)
        sys.stdout.buffer.flush()
        return
    raise RuntimeError("No final text")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", nargs=2, type=Path, metavar=("APP", "HOST"))
    parser.add_argument("--worker", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if not args.worker:
        os.execvp("unshare", ["unshare", "--user", "--map-root-user", "--mount",
                               "--pid", "--mount-proc", "--fork", "--kill-child", sys.executable,
                               os.path.abspath(__file__), "--worker", *sys.argv[1:]])
    if os.getpid() != 1:
        raise RuntimeError("Private PID namespace required")
    os.umask(0o077)
    data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
    prefix = Path(os.environ.get("WIND_VOICE_PREFIX") or data / "WindInput/voice-wine")
    if not prefix.is_absolute():
        raise ValueError("Expected absolute prefix")
    wine = shutil.which("wine64") or shutil.which("wine") or "/usr/lib/wine/wine64"
    for name in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS", "TMPDIR"):
        os.environ.pop(name, None)
    os.environ.update(LC_ALL="zh_CN.UTF-8", WINEPREFIX=str(prefix), WINEDEBUG="-all",
                      WINEDLLOVERRIDES="mscoree,mshtml,winemenubuilder.exe,winealsa.drv,wineoss.drv,winedbg.exe=d")
    with tempfile.TemporaryDirectory() as work:
        display = private_display(Path(work))
        try:
            if args.prepare:
                prepare(prefix, *args.prepare, wine)
                return
            with (prefix / MARKER).open("rb") as lock:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                capture(prefix, wine, display)
        finally:
            display.terminate()
            display.wait(timeout=1)


if __name__ == "__main__":
    try:
        main()
    except (KeyError, OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        reason = str(error) if isinstance(error, RuntimeError) else type(error).__name__
        print(f"Voice session failed ({reason})", file=sys.stderr)
        sys.exit(1)
