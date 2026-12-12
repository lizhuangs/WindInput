"""私有 Fcitx5 总线上的语音按键与上屏测试。宿主只返回固定文字。"""

import asyncio
import sys


async def run():
    from e2e_client import (
        CAP_PASSWORD, CAP_PREEDIT, IM_IFACE, IM_PATH, SERVICE, STATE_CTRL, STATE_SHIFT,
        MessageBus, new_ctx,
    )
    bus = await MessageBus().connect()
    intro = await bus.introspect(SERVICE, IM_PATH)
    manager = bus.get_proxy_object(SERVICE, IM_PATH, intro).get_interface(IM_IFACE)
    context = await new_ctx(bus, manager, "voice-lab")

    async def shortcut(repeat=False):
        key = context.ic.call_process_key_event
        args = (0xFFC5, 74, STATE_CTRL | STATE_SHIFT)
        assert await key(*args, False, 0)
        if repeat:
            assert await key(*args, False, 0)
        assert await key(*args, True, 0)
        await asyncio.sleep(0.45)

    await shortcut(True)
    assert not context.commits
    await shortcut()
    for _ in range(30):
        if context.commits:
            break
        await asyncio.sleep(0.1)
    assert context.commits == ["清风语音"]
    context.commits.clear()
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
    if sys.argv[1:] == ["--fixture"]:
        print("ready", flush=True)
        if sys.stdin.readline() == "stop\n":
            sys.stdout.write("final 清风语音")
    elif sys.argv[1:] == ["--private-bus"]:
        asyncio.run(run())
    else:
        sys.exit("Run only in an isolated test session")
