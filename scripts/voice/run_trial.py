"""在独立 PID 命名空间内执行一次 Wine 语音实验，退出时由内核回收整组进程。"""
import argparse
import hashlib
import os
from pathlib import Path
import selectors
import subprocess
import sys
import time


def check_build(app):
    for name, expected in (
        ("ImeService.exe", "d47bde1bf082d8a67d3a34673bfeeb7f46f8ce25283cc314352d94e9eb8d2813"),
        ("tsf-oime-core.dll", "9bf6cfa08468d9149cb39ee4bd499e50c3b6b1507ad1054f8bf50b190a8dd543"),
        ("doubaoime-rpc-new.dll", "97b233b8cf15617b954d6820acb3594cbde9963d8fb4be1be674b4f26093ba95"),
    ):
        if hashlib.sha256((app / name).read_bytes()).hexdigest() != expected:
            raise ValueError(f"Wrong build of {name}")


def check_environment(env, pid, sources):
    if pid != 1 or not env.get("WINEPREFIX") or not env.get("DISPLAY"):
        raise ValueError("Isolated PID namespace, Wine prefix and X display required")
    if not env.get("PULSE_SERVER", "").startswith("unix:") or env.get("PULSE_SOURCE") != "synthetic":
        raise ValueError("Private PulseAudio socket and synthetic source required")
    if sorted(sources) != ["synthetic", "test_out.monitor"]:
        raise ValueError("Unexpected recording devices")
    disabled = env.get("WINEDLLOVERRIDES", "").split(";")
    if not any(
        {"winealsa.drv", "wineoss.drv"} <= set(rule[:-2].split(","))
        for rule in disabled if rule.endswith("=d")
    ):
        raise ValueError("Disable Wine ALSA and OSS drivers")


def wait_line(process, prefix, timeout):
    deadline = time.monotonic() + timeout
    with selectors.DefaultSelector() as selector:
        selector.register(process.stdout, selectors.EVENT_READ)
        while selector.select(max(0, deadline - time.monotonic())):
            line = process.stdout.readline()
            if not line:
                break
            if line.startswith(prefix):
                print(line.decode("ascii").strip(), flush=True)
                return
    raise RuntimeError(f"Missing marker {prefix.decode('ascii')}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wine", default="wine64")
    parser.add_argument("--allow-online-synthetic", action="store_true", required=True)
    parser.add_argument("action", choices=("stop", "cancel"))
    parser.add_argument("wav", type=Path, nargs="?")
    args = parser.parse_args()
    if (args.action == "stop") != (args.wav is not None):
        parser.error("Provide a synthetic WAV for stop only")
    wav = args.wav.resolve(strict=True) if args.wav else None
    sources = subprocess.check_output(["pactl", "list", "short", "sources"], timeout=5)
    names = [line.split()[1].decode() for line in sources.splitlines() if line.strip()]
    check_environment(os.environ, os.getpid(), names)
    drive = Path(os.environ["WINEPREFIX"]).resolve(strict=True) / "drive_c"
    app = drive / "DoubaoIME/versions/v1.1.3.7"
    check_build(app)

    # 服务端可能静默忽略停止请求。每轮必须从空闲的独立前缀启动。
    wine = args.wine
    dll = "C:/DoubaoIME/versions/v1.1.3.7/doubaoime-rpc-new.dll"
    probe = [wine, "C:/lab.exe", dll]
    quiet = {"cwd": app, "stderr": subprocess.DEVNULL}
    baseline = subprocess.run(probe + ["--query"], capture_output=True, timeout=40, cwd=app)
    if baseline.returncode != 5 or b"pipe_unavailable=2" not in baseline.stderr:
        raise RuntimeError("Expected absent service")
    subprocess.run([wine, "regsvr32.exe", "/s", "tsf-oime-core.dll"], check=True, timeout=15, **quiet)
    service = subprocess.Popen([wine, "ImeService.exe"], stdout=subprocess.DEVNULL, **quiet)
    for _ in range(20):
        if service.poll() is not None:
            raise RuntimeError("Service exited during startup")
        if subprocess.run(probe + ["--query"], stdout=subprocess.DEVNULL, timeout=5, **quiet).returncode == 0:
            break
        time.sleep(0.5)
    else:
        raise RuntimeError("Service unavailable")
    host = subprocess.Popen([wine, "C:/wine_host.exe"], stdout=subprocess.PIPE, bufsize=0, **quiet)
    wait_line(host, b"host_focus=ready", 10)
    time.sleep(1)
    if host.poll() is not None or service.poll() is not None:
        raise RuntimeError("Lost test host before start")
    trial = subprocess.Popen(probe + ["--trial-" + args.action], stdout=subprocess.PIPE,
                             bufsize=0, **quiet)
    wait_line(trial, b"start_rc=", 5)
    if wav:
        time.sleep(1)
        if host.poll() is not None or service.poll() is not None or trial.poll() is not None:
            raise RuntimeError("Lost test host before playback")
        subprocess.run(["paplay", "--device=test_out", str(wav)], timeout=8, check=True)
    wait_line(trial, b"observed_mask=", 16)
    if host.poll() is not None or service.poll() is not None:
        raise RuntimeError("Lost test host during trial")
    return trial.wait(timeout=3)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
