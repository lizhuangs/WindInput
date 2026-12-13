"""在私有总线上验证 Fcitx5 听写。默认宿主只返回固定文字。"""

import asyncio
import json
import os
from pathlib import Path
import struct
import subprocess
import sys


async def synthetic(context, shortcut, wav):
    # 从私有音频服务独立观察采音状态，测试驱动不加载被测程序。
    def recording():
        raw = subprocess.check_output(["pactl", "-f", "json", "list", "source-outputs"], timeout=2)
        return any(s.get("properties", {}).get("application.name") == "ImeService.exe"
                   and not s.get("corked", False) for s in json.loads(raw))

    sources = subprocess.check_output(["pactl", "list", "short", "sources"], timeout=5)
    names = sorted(line.split()[1] for line in sources.splitlines() if line.strip())
    if (names != [b"synthetic", b"test_out.monitor"] or os.environ.get("PULSE_SOURCE") != "synthetic"
            or not os.environ.get("PULSE_SERVER", "").startswith("unix:") or recording()):
        raise RuntimeError("Private synthetic audio required")

    async def wait_mic(active, seconds):
        async with asyncio.timeout(seconds):
            while recording() != active:
                await asyncio.sleep(0.1)

    await shortcut(True)
    await wait_mic(True, 40)
    assert await context.key("Escape")
    await wait_mic(False, 3)
    await asyncio.sleep(0.6)
    assert not context.commits
    await shortcut()
    await wait_mic(True, 40)
    await asyncio.sleep(1)
    subprocess.run(["paplay", "--device=test_out", wav], check=True, timeout=12)
    assert not context.commits
    await shortcut()
    await wait_mic(False, 3)
    async with asyncio.timeout(17):
        while not context.commits:
            await asyncio.sleep(0.1)
    await asyncio.sleep(0.5)
    assert len(context.commits) == 1
    assert all(part in context.commits[0] for part in ("你好", "星期", "语音"))
    print("voice_synthetic_e2e=passed")


async def run():
    # 隔离的服务端推送，完整状态帧包含配置编译后的 keyDown 表。
    sock = Path(os.environ["WIND_INPUT_RUNTIME_DIR"]) / "bridge_push.sock"
    sock.parent.mkdir(parents=True, exist_ok=True)
    connected = asyncio.get_running_loop().create_future()
    server = await asyncio.start_unix_server(
        lambda reader, writer: connected.set_result(writer), path=sock)
    from e2e_client import (
        CAP_PASSWORD, CAP_PREEDIT, IM_IFACE, IM_PATH, SERVICE, STATE_CTRL, STATE_SHIFT,
        MessageBus, new_ctx,
    )
    bus = await MessageBus().connect()
    intro = await bus.introspect(SERVICE, IM_PATH)
    manager = bus.get_proxy_object(SERVICE, IM_PATH, intro).get_interface(IM_IFACE)
    context = await new_ctx(bus, manager, "voice-lab")
    writer = await asyncio.wait_for(connected, timeout=5)
    server.close()

    async def configure(vk, *, native=False):
        payload = struct.pack("<III", 1, int(bool(vk)), 0)
        if vk:
            payload += struct.pack("<I", (0x0C030000 if native else 0x08030000) | vk)
        writer.write(struct.pack("<HHI", 0x1001, 0x020C, len(payload)) + payload)
        await writer.drain()
        await asyncio.sleep(0.2)

    async def unbound():
        for released in (False, True):
            assert not await context.ic.call_process_key_event(
                0xFFC5, 74, STATE_CTRL | STATE_SHIFT, released, 0)

    await configure(0)
    await unbound()
    await configure(0x78)  # Ctrl+Shift+F9
    await unbound()
    await configure(0x77)  # Ctrl+Shift+F8

    async def shortcut(repeat=False, f9=False):
        key = context.ic.call_process_key_event
        args = (0xFFC5 + int(f9), 74 + int(f9), STATE_CTRL | STATE_SHIFT)
        assert await key(*args, False, 0)
        if repeat:
            assert await key(*args, False, 0)
        assert await key(*args, True, 0)
        await asyncio.sleep(0.45)

    if wav := os.environ.get("WIND_SYNTHETIC_WAV"):
        await synthetic(context, shortcut, wav)
        return
    work = Path(os.environ["W"])

    async def wait_ready():
        async with asyncio.timeout(4):
            while not (work / "ready").exists():
                await asyncio.sleep(0.05)
        (work / "ready").unlink()
        await asyncio.sleep(0.1)

    await configure(0x77, native=True)
    await shortcut(True)
    await wait_ready()
    assert not context.commits
    await shortcut()
    async with asyncio.timeout(3):
        while not context.commits:
            await asyncio.sleep(0.1)
    assert context.commits == ["清风原生"]
    context.commits.clear()
    # 同一快捷键切回桥接模式，必须撤销进行中的原生会话。
    await shortcut()
    await wait_ready()
    await configure(0x77)
    async with asyncio.timeout(3):
        while not (work / "native-cancelled").exists():
            await asyncio.sleep(0.05)
    assert not context.commits
    if not Path(os.environ["WIND_INPUT_VOICE"]).is_file():
        await unbound()
        print("voice_native_e2e=passed")
        return
    # 宿主暂不发送 ready，启动阶段第二次按键必须发 cancel。
    (work / "starting").touch()
    await shortcut()
    async with asyncio.timeout(3):
        while not (work / "waiting").exists():
            await asyncio.sleep(0.05)
    await shortcut()
    assert (work / "cancelled").exists() and not context.commits
    await shortcut(True)
    await wait_ready()
    assert not context.commits
    await shortcut()
    for _ in range(30):
        if context.commits:
            break
        await asyncio.sleep(0.1)
    assert context.commits == ["清风语音"]
    context.commits.clear()
    from dbus_next import Variant
    controller = await bus.introspect(SERVICE, "/controller")
    ctl = bus.get_proxy_object(SERVICE, "/controller", controller).get_interface(
        "org.fcitx.Fcitx.Controller1")
    uri = "fcitx://config/addon/windinput"
    backend, _ = await ctl.call_get_config(uri)
    assert backend.value["VoiceMode"].value == "跟随清风设置"
    assert backend.value["NativeHold"].value == "False"

    async def select_backend(mode, *, native_hold=False):
        await ctl.call_set_config(uri, Variant("a{sv}", {
            "VoiceMode": Variant("s", mode),
            "VoiceSessionFile": Variant("s", "/fixture/session" if mode == "清风原生模式" else ""),
            "NativeHold": Variant("s", str(native_hold)),
        }))
        current, _ = await ctl.call_get_config(uri)
        assert current.value["VoiceMode"].value == mode
        assert current.value["NativeHold"].value == str(native_hold)

    key = context.ic.call_process_key_event

    async def hold_alt(expected):
        await key(0xFFEA, 108, 0, False, 0)
        await wait_ready()
        assert not context.commits
        await key(0xFFEA, 108, 8, True, 0)
        async with asyncio.timeout(5):
            while not context.commits:
                await asyncio.sleep(0.05)
        assert context.commits == [expected]
        context.commits.clear()

    # 按住期间切换后端，不能在新后端启动录音。
    await key(0xFFEA, 108, 0, False, 0)
    await select_backend("社区豆包桥接")
    await asyncio.sleep(0.55)
    await key(0xFFEA, 108, 8, True, 0)
    assert not context.commits and not (work / "ready").exists()
    await hold_alt("外部听写")
    # 无服务快捷键时，只有显式选择独立宿主并开启长按才可启动。
    await configure(0)
    for mode, enabled in (("社区豆包桥接", False), ("跟随清风设置", True), ("桥接模式", True)):
        await select_backend(mode, native_hold=enabled)
        await key(0xFFEA, 108, 0, False, 0)
        await asyncio.sleep(0.55)
        await key(0xFFEA, 108, 8, True, 0)
        assert not context.commits and not (work / "ready").exists()
    await select_backend("社区豆包桥接", native_hold=True)
    await unbound()
    await hold_alt("外部听写")
    # 长按尚未触发时关闭开关，已排队的定时器必须失效。
    await key(0xFFEA, 108, 0, False, 0)
    await select_backend("社区豆包桥接")
    await asyncio.sleep(0.55)
    await key(0xFFEA, 108, 8, True, 0)
    assert not context.commits and not (work / "ready").exists()
    await configure(0x77, native=True)
    await key(0xFFEA, 108, 0, False, 0)
    await wait_ready()
    await select_backend("桥接模式")
    await key(0xFFEA, 108, 8, True, 0)
    async with asyncio.timeout(3):
        # 收到取消时宿主仍在运行，等插件回收该进程后再模拟下一次长按。
        cancelled = work / "external-cancelled"
        while not cancelled.exists() or not cancelled.stat().st_size:
            await asyncio.sleep(0.05)
        while Path(f"/proc/{int(cancelled.read_text())}").exists():
            await asyncio.sleep(0.05)
    assert not context.commits
    await hold_alt("清风语音")
    await select_backend("跟随清风设置")
    await hold_alt("清风原生")
    await configure(0x77)
    await hold_alt("清风语音")
    await select_backend("清风原生模式")
    await hold_alt("指定会话")
    await select_backend("跟随清风设置")
    await configure(0x78)
    await shortcut(f9=True)
    await configure(0)
    await unbound()
    assert not context.commits
    await configure(0x77)
    await shortcut()
    await context.ic.call_reset()
    await asyncio.sleep(0.4)
    assert not context.commits
    await shortcut()
    assert await context.key("Escape")
    await asyncio.sleep(0.4)
    assert not context.commits
    await shortcut()
    await context.ic.call_set_capability(CAP_PASSWORD | CAP_PREEDIT)
    await asyncio.sleep(0.4)
    assert not await context.ic.call_process_key_event(0xFFC5, 74, STATE_CTRL | STATE_SHIFT, False, 0)
    await context.ic.call_set_capability(CAP_PREEDIT)
    await shortcut()
    await context.ic.call_focus_out()
    other = await new_ctx(bus, manager, "voice-other")
    await asyncio.sleep(0.4)
    assert not context.commits and not other.commits
    print("voice_e2e=passed")


if __name__ == "__main__":
    if sys.argv[1:] in (["--native-fixture"], ["--external-fixture"]):
        external = sys.argv[1] == "--external-fixture"
        print("ready", flush=True)
        (Path(os.environ["W"]) / "ready").touch()
        command = sys.stdin.readline()
        if command == "stop\n":
            if os.environ.get("WIND_VOICE_SESSION") == "/fixture/session":
                assert not external
                sys.stdout.write("final 指定会话")
            else:
                sys.stdout.write("final 外部听写" if external else "final 清风原生")
        elif command == "cancel\n":
            marker = Path(os.environ["W"]) / ("external-cancelled" if external else "native-cancelled")
            marker.write_text(str(os.getpid()))
    elif sys.argv[1:] == ["--fixture"]:
        work = Path(os.environ["W"])
        if (work / "starting").exists():
            (work / "starting").unlink()
            (work / "waiting").touch()
            if sys.stdin.readline() == "cancel\n":
                (work / "cancelled").touch()
            sys.exit(0)
        print("ready", flush=True)
        (work / "ready").touch()
        if sys.stdin.readline() == "stop\n":
            sys.stdout.write("final 清风语音")
    elif sys.argv[1:] == ["--private-bus"]:
        asyncio.run(run())
    else:
        sys.exit("Run only in an isolated test session")
