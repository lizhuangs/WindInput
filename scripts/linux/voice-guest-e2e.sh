#!/bin/sh
# 在新 Wine 前缀中运行官方客户端。只接收用户明确指定的合成语音。
set -eu
if [ "$#" -ne 5 ] || [ "$1" != --allow-online-synthetic ]; then
    echo "Usage: sh voice-guest-e2e.sh --allow-online-synthetic BUILD APP HOST SYNTHETIC_WAV" >&2
    exit 2
fi
root="$(cd "$(dirname "$0")/../.." && pwd)"
build="$(realpath "$2")"
app="$(realpath "$3")"
host="$(realpath "$4")"
wav="$(realpath "$5")"
test -x "$build/wind_input_voice_bridge" || exit 2
test -s "$build/libwindinput.so" && test -s "$app/ImeService.exe" || exit 2
test -s "$host" && test -s "$wav" || exit 2
umask 077
lab="$(mktemp -d /tmp/wi-guest.XXXXXXXX)"
trap 'rmdir "$lab"' EXIT
cd "$root"
unshare --user --map-root-user --mount --pid --mount-proc --fork --kill-child \
    sh -eu -s -- "$lab" "$build" "$app" "$host" "$wav" <<'SH'
test "$$" -eq 1
lab="$1"
# 前缀、音频服务和测试配置随挂载命名空间一起销毁。
mount -t tmpfs -o size=3500m,mode=0700 tmpfs "$lab"
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS WIND_VOICE_SESSION WIND_VOICE_SESSION_PROVIDER WIND_VOICE_AUTO_GUEST
export TMPDIR="$lab" HOME="$lab/home" XDG_RUNTIME_DIR="$lab/run" LC_ALL=zh_CN.UTF-8
export XDG_DATA_HOME="$HOME/.local/share" XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/.cache"
export WIND_VOICE_PREFIX="$lab/guest" PYTHONDONTWRITEBYTECODE=1
export PULSE_RUNTIME_PATH="$lab/pulse" PULSE_SOURCE=synthetic PULSE_SINK=test_out
export PULSE_SERVER="unix:$lab/pulse/native" PULSE_COOKIE="$lab/cookie" PULSE_CLIENTCONFIG="$lab/client.conf"
mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR" "$PULSE_RUNTIME_PATH"
echo 'autospawn = no' >"$PULSE_CLIENTCONFIG"
head -c 256 /dev/urandom >"$PULSE_COOKIE"
pulseaudio -n --daemonize=yes --exit-idle-time=-1 --log-target="file:$lab/pulse.log" \
    -L "module-native-protocol-unix socket=$lab/pulse/native auth-cookie=$lab/cookie" \
    -L "module-null-sink sink_name=test_out rate=16000 channels=1 channel_map=mono" \
    -L "module-remap-source master=test_out.monitor source_name=synthetic"
test "$(pactl list short sources | cut -f2 | sort | paste -sd,)" = "synthetic,test_out.monitor"
"$2/wind_input_voice_bridge" --prepare "$3" "$4"
exec sh scripts/linux/voice-e2e.sh "$2" --allow-online-synthetic "$5"
SH
