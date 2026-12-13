#!/bin/sh
# 默认用固定文字。合成语音模式需要隔离 PID 命名空间及显式联网参数。
set -eu
export REP="$(cd "$(dirname "$0")/../.." && pwd)"
build="$(realpath "${1:?Pass the wind_linux CMake build directory}")"
test -s "$build/libwindinput.so"
export W="$(mktemp -d)"
cleanup() {
    # 私有 DBus 可能激活文档门户；它退出前，临时运行目录仍含 FUSE 挂载。
    if mountpoint -q "$W/run/doc"; then
        fusermount3 -uz "$W/run/doc" 2>/dev/null || fusermount -uz "$W/run/doc"
    fi
    rm -rf -- "$W"
}
trap cleanup EXIT
mkdir -p "$W/fcitx" "$W/run" "$W/home"
chmod 700 "$W/run"
export XDG_RUNTIME_DIR="$W/run" HOME="$W/home" XDG_CONFIG_HOME="$W/config" XDG_DATA_HOME="$W/data" XDG_CACHE_HOME="$W/cache"
export FCITX_CONFIG_HOME="$W/fcitx"
export WIND_INPUT_RUNTIME_DIR="$W/run/WindInput"
export FCITX_ADDON_DIRS="$build:$(pkg-config --variable=libdir Fcitx5Core)/fcitx5"
export FCITX_DATA_DIRS="$build/share/fcitx5:$(pkg-config --variable=prefix Fcitx5Core)/share/fcitx5"
export PYTHONDONTWRITEBYTECODE=1
unset WIND_INPUT_VOICE_KEY WIND_VOICE_SESSION WIND_VOICE_SESSION_PROVIDER WIND_VOICE_AUTO_GUEST PYTHONOPTIMIZE
unset DISPLAY WAYLAND_DISPLAY
export WIND_INPUT_VOICE="$W/host" WIND_INPUT_SERVICE="$W/no-service" WIND_INPUT_NATIVE_VOICE="$W/external"
export WIND_SYNTHETIC_WAV="" TEST_TIMEOUT=25
if [ "$#" -eq 1 ] || { [ "$#" -eq 2 ] && [ "$2" = "--native-only" ]; }; then
    printf '#!/bin/sh\nexec python3 "$REP/scripts/linux/voice_e2e.py" --fixture\n' >"$W/host"
    export WIND_INPUT_SERVICE="$W/service" WIND_VOICE_SESSION=offline-fixture
    printf '#!/bin/sh\n[ "$#" -eq 1 ] && [ "$1" = "--voice-native" ] || exit 1\nexec python3 "$REP/scripts/linux/voice_e2e.py" --native-fixture\n' >"$W/service"
    printf '#!/bin/sh\n[ "$#" -eq 0 ] || exit 1\nexec python3 "$REP/scripts/voice/native_voice.py"\n' >"$W/external"
    # 实际运行外部宿主，仅替换未随仓库分发的社区录音模块。
    bridge="$XDG_CONFIG_HOME/WindInput/voice-bridge/bridge"
    mkdir -p "$bridge"
    cat >"$bridge/audio.py" <<'PY'
import asyncio
import os
from pathlib import Path


class Session:
    def __init__(self, on_event, source, *, organize):
        assert not organize
        self.on_event = on_event
        self.stop = asyncio.Event()
        self.cancel = asyncio.Event()

    async def run(self):
        self.on_event("recording", None)
        work = Path(os.environ["W"])
        (work / "ready").touch()
        while not self.stop.is_set() and not self.cancel.is_set():
            await asyncio.sleep(0.01)
        if self.cancel.is_set():
            (work / "external-cancelled").touch()
        return {"text": "外部听写"}
PY
    chmod 700 "$W/service" "$W/external"
    if [ "$#" -eq 2 ]; then export WIND_INPUT_VOICE="$W/absent"; fi
elif [ "$#" -eq 3 ] && [ "$2" = "--allow-online-synthetic" ] && [ "$$" -eq 1 ]; then
    export WIND_SYNTHETIC_WAV="$(realpath "$3")" TEST_TIMEOUT=120
    test -s "$WIND_SYNTHETIC_WAV"
    printf '#!/bin/sh\nexec python3 "$REP/scripts/voice/linux_voice.py"\n' >"$W/host"
else
    echo "Expected BUILD [--native-only] or isolated PID 1 with BUILD --allow-online-synthetic WAV" >&2
    exit 1
fi
chmod 700 "$W/host"
cat >"$W/fcitx/profile" <<'EOF'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=windinput

[Groups/0/Items/0]
Name=keyboard-us
Layout=

[Groups/0/Items/1]
Name=windinput
Layout=

[GroupOrder]
0=Default
EOF
cat >"$W/fcitx/config" <<'EOF'
[Hotkey]
EnumerateWithTriggerKeys=True

[Hotkey/TriggerKeys]

[Hotkey/ActivateKeys]

[Hotkey/DeactivateKeys]

[Behavior]
ActiveByDefault=True
ShareInputState=No
EOF

dbus-run-session -- sh -eu -c '
    fcitx5 --disable=all --enable=keyboard,dbus,dbusfrontend,kimpanel,windinput >"$W/log" 2>&1 &
    p=$!
    for i in $(seq 1 50); do
        if gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
                --method org.freedesktop.DBus.NameHasOwner org.fcitx.Fcitx5 | grep -q true; then
            break
        fi
        sleep 0.1
    done
    rc=0
    timeout "${TEST_TIMEOUT}s" python3 "$REP/scripts/linux/voice_e2e.py" --private-bus || rc=$?
    kill "$p" 2>/dev/null || true
    wait "$p" 2>/dev/null || true
    if [ "$rc" -ne 0 ]; then tail -30 "$W/log"; fi
    exit "$rc"
'
