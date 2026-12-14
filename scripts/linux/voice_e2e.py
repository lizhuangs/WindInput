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
        MessageBus, kimpanel_watch, new_ctx,
    )
    bus = await MessageBus().connect()
    intro = await bus.introspect(SERVICE, IM_PATH)
    manager = bus.get_proxy_object(SERVICE, IM_PATH, intro).get_interface(IM_IFACE)
    context = await new_ctx(bus, manager, "voice-lab")
    writer = await asyncio.wait_for(connected, timeout=5)
    server.close()

    async def configure(vk, *, native=False, community=False, hold=False, managed=True):
        flags = 0x08000000 | (0x00800000 if managed else 0)
        flags |= 0x04000000 if native else 0x02000000 if community else 0
        flags |= 0x01000000 if hold else 0
        payload = struct.pack("<IIII", 1, 1, 0, flags | (0x30000 | vk if vk else 0))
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
    # 原生宿主在就绪前退出时，按住右 Alt 能看到启动失败提示。
    panel = await kimpanel_watch(bus)
    (work / "native-unavailable").touch()
    key = context.ic.call_process_key_event
    assert not await key(0xFFEA, 108, 0, False, 0)
    async with asyncio.timeout(4):
        while not any("原生听写启动失败" in text for text in panel.panel_texts):
            await asyncio.sleep(0.05)
    assert not context.commits and not (work / "ready").exists()
    await key(0xFFEA, 108, 8, True, 0)
    (work / "native-unavailable").unlink()
    await shortcut(True)
    await wait_ready()
    assert not context.commits
    await shortcut()
    async with asyncio.timeout(3):
        while not context.commits:
            await asyncio.sleep(0.1)
    assert context.commits == ["外部听写"]
    context.commits.clear()
    # 同一快捷键切回桥接模式，必须撤销进行中的原生会话。
    await shortcut()
    await wait_ready()
    await configure(0x77)
    async with asyncio.timeout(3):
        while not (work / "native-cancelled").exists():
            await asyncio.sleep(0.05)
    assert not context.commits
    (work / "native-cancelled").unlink()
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
    controller = await bus.introspect(SERVICE, "/controller")
    ctl = bus.get_proxy_object(SERVICE, "/controller", controller).get_interface(
        "org.fcitx.Fcitx.Controller1")
    uri = "fcitx://config/addon/windinput"
    _, desc = await ctl.call_get_config(uri)
    assert [opt[0] for opt in desc[0][1]] == ["WindSetting"]
    # 旧配置对旧服务仍有效，但不能覆盖新服务的模式或独立长按。
    legacy = Path(os.environ["FCITX_CONFIG_HOME"]) / "conf/windinput.conf"
    legacy.parent.mkdir(exist_ok=True)
    legacy.write_text("VoiceMode=清风原生模式\nVoiceSessionFile=/fixture/session\nNativeHold=True\n")
    await ctl.call_reload_addon_config("windinput")

    key = context.ic.call_process_key_event

    async def hold_alt(expected, preview=""):
        assert not await key(0xFFEA, 108, 0, False, 0)
        await wait_ready()
        assert context.preedit == preview, context.preedit
        assert not context.commits
        # Qt 菜单栏收到松键会移走焦点，导致最终结果被取消。
        assert await key(0xFFEA, 108, 8, True, 0)
        async with asyncio.timeout(5):
            while not context.commits:
                await asyncio.sleep(0.05)
        assert context.commits == [expected]
        context.commits.clear()

    # 按住期间切换后端，不能在新后端启动录音。
    await key(0xFFEA, 108, 0, False, 0)
    await configure(0x77, community=True)
    await asyncio.sleep(0.55)
    await key(0xFFEA, 108, 8, True, 0)
    assert not context.commits and not (work / "ready").exists()
    # 短按仍交给应用激活菜单。
    assert not await key(0xFFEA, 108, 0, False, 0)
    assert not await key(0xFFEA, 108, 8, True, 0)
    # Alt+F 仍由应用处理，按住 Alt 也不再启动听写。
    assert not await key(0xFFEA, 108, 0, False, 0)
    assert not await key(ord("f"), 41, 8, False, 0)
    assert not await key(ord("f"), 41, 8, True, 0)
    await asyncio.sleep(0.55)
    assert not await key(0xFFEA, 108, 8, True, 0)
    assert not (work / "ready").exists()
    await hold_alt("外部听写", "草稿")
    # Notepad-- 首次回报的正文可能已含草稿，光标按字节计并截至字符数。
    await context.ic.call_focus_out()
    context = await new_ctx(bus, manager, "Notepad--", CAP_PREEDIT | (1 << 6))
    key = context.ic.call_process_key_event
    (work / "stream").touch()
    assert not await key(0xFFEA, 108, 0, False, 0)
    await wait_ready()
    assert context.preedit == "草稿"
    await context.ic.call_set_surrounding_text("中草稿abcdefg", 9, 9)
    (work / "stream").unlink()
    async with asyncio.timeout(3):
        while context.preedit != "草稿文本":
            await asyncio.sleep(0.05)
    await context.ic.call_set_surrounding_text("中草稿文本abcdefg", 12, 12)
    assert not context.commits
    assert await key(0xFFEA, 108, 8, True, 0)
    async with asyncio.timeout(3):
        while not context.commits:
            await asyncio.sleep(0.05)
    assert context.commits == ["外部听写"] and not context.preedit
    context.commits.clear()
    # Qt 长按 F8 会成对发送带 Repeat 的松键和按键，只有真正松开后再按才能结束。
    mods = STATE_CTRL | STATE_SHIFT
    repeat = 1 << 31
    assert await key(0xFFC5, 74, mods, False, 100)
    await wait_ready()
    # 上轮清空预览后，编辑器直到新草稿出现才再次回报正文。
    await context.ic.call_set_surrounding_text("中外部听写草稿abcdefg", 14, 14)
    for timestamp in (760, 800, 840):
        assert await key(0xFFC5, 74, mods | repeat, True, timestamp)
        assert await key(0xFFC5, 74, mods | repeat, False, timestamp)
    assert await key(0xFFC5, 74, mods, True, 870)
    await asyncio.sleep(0.3)
    assert not context.commits and not (work / "ready").exists()
    await shortcut()
    assert context.commits == ["外部听写"]
    context.commits.clear()
    # 无服务快捷键时，只有显式选择独立宿主并开启长按才可启动。
    for options in (dict(community=True), dict(native=True), dict(hold=True)):
        await configure(0, **options)
        await key(0xFFEA, 108, 0, False, 0)
        await asyncio.sleep(0.55)
        await key(0xFFEA, 108, 8, True, 0)
        assert not context.commits and not (work / "ready").exists()
    await configure(0, native=True, hold=True)
    await unbound()
    await hold_alt("外部听写", "草稿")
    # 长按尚未触发时关闭开关，已排队的定时器必须失效。
    await key(0xFFEA, 108, 0, False, 0)
    await configure(0, community=True)
    await asyncio.sleep(0.55)
    await key(0xFFEA, 108, 8, True, 0)
    assert not context.commits and not (work / "ready").exists()
    await configure(0x77, community=True)
    await key(0xFFEA, 108, 0, False, 0)
    await wait_ready()
    await configure(0x77)
    await key(0xFFEA, 108, 8, True, 0)
    async with asyncio.timeout(3):
        # 收到取消时宿主仍在运行，等插件回收该进程后再模拟下一次长按。
        cancelled = work / "native-cancelled"
        while not cancelled.exists() or not cancelled.stat().st_size:
            await asyncio.sleep(0.05)
        while Path(f"/proc/{int(cancelled.read_text())}").exists():
            await asyncio.sleep(0.05)
    assert not context.commits
    await hold_alt("清风语音")
    await configure(0x77, native=True)
    await hold_alt("外部听写", "草稿")
    await configure(0x77)
    await hold_alt("清风语音")
    await configure(0x77, managed=False)
    await hold_alt("外部听写", "草稿")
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
    if sys.argv[1:] == ["--native-fixture"]:
        assert os.environ.get("WIND_VOICE_PREVIEW") == "1"
        assert "WIND_VOICE_SESSION" not in os.environ
        if (Path(os.environ["W"]) / "native-unavailable").exists():
            sys.exit(1)
        print("ready", flush=True)
        print("partial 草稿", flush=True)
        (Path(os.environ["W"]) / "ready").touch()
        stream = Path(os.environ["W"]) / "stream"
        if stream.exists():
            import time
            while stream.exists():
                time.sleep(0.02)
            print("partial 草稿文本", flush=True)
        command = sys.stdin.readline()
        if command == "stop\n":
            sys.stdout.write("final 外部听写")
        elif command == "cancel\n":
            marker = Path(os.environ["W"]) / "native-cancelled"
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
