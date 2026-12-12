#!/bin/sh
# 真实 Fcitx5 + 私有 DBus + 固定文字，既不采音也不启动 Wine 或清风服务。
set -eu
export REP="$(cd "$(dirname "$0")/../.." && pwd)"
build="$(realpath "${1:?Pass the wind_linux CMake build directory}")"
test -s "$build/libwindinput.so"
export W="$(mktemp -d)"
trap 'rm -rf -- "$W"' EXIT
mkdir -p "$W/fcitx" "$W/run" "$W/home"
chmod 700 "$W/run"
export XDG_RUNTIME_DIR="$W/run" HOME="$W/home" XDG_CONFIG_HOME="$W/config" XDG_DATA_HOME="$W/data" XDG_CACHE_HOME="$W/cache"
export FCITX_CONFIG_HOME="$W/fcitx"
export FCITX_ADDON_DIRS="$build:$(pkg-config --variable=libdir Fcitx5Core)/fcitx5"
export FCITX_DATA_DIRS="$build/share/fcitx5:$(pkg-config --variable=prefix Fcitx5Core)/share/fcitx5"
export PYTHONDONTWRITEBYTECODE=1
unset WIND_INPUT_VOICE_KEY PYTHONOPTIMIZE
unset DISPLAY WAYLAND_DISPLAY
export WIND_INPUT_VOICE="$W/fake" WIND_INPUT_SERVICE="$W/no-service"
printf '#!/bin/sh\nexec python3 "$REP/scripts/linux/voice_e2e.py" --fixture\n' >"$W/fake"
chmod 700 "$W/fake"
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
    timeout 25s python3 "$REP/scripts/linux/voice_e2e.py" --private-bus || rc=$?
    kill "$p" 2>/dev/null || true
    wait "$p" 2>/dev/null || true
    if [ "$rc" -ne 0 ]; then tail -30 "$W/log"; fi
    exit "$rc"
'
