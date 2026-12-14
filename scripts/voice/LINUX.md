# Linux 豆包语音输入开发版

使用 Windows 版豆包输入法时，请先看 [Wine 桥接安装、听写与故障排查](WINE-QUICKSTART.md)。

语音输入默认关闭。在「清风设置 → 按键 → 语音输入」启用听写并绑定快捷键。Fcitx5 负责接收按键。各模式都会联网发送音频，取消无法撤回已发送的数据。

## Linux 后端与长按听写

在同一页选择听写模式。Fcitx5 的清风插件配置保留打开清风设置的入口。

| 语音输入模式 | 实际使用的听写程序 |
|---|---|
| 原生模式（实验性） | 使用清风核心的 `wind_input --voice-native`。在清风设置填写[授权会话文件](README.md#原生模式的当前限制)的绝对路径，留空则使用 `WIND_VOICE_SESSION`。只填写路径，不要粘贴凭据。路径随配置同步，授权文件需在本机单独准备。 |
| 社区豆包桥接 | 使用 Linux 安装包自带的独立 Rust 宿主 `wind_input_voice`。见下文[社区豆包桥接](#社区豆包桥接)。 |
| 桥接模式（默认） | 使用 Wine 与 Windows 版豆包输入法。 |

Linux 正式安装版首次升级会继承旧 Fcitx5 选项。「原生模式」对应社区豆包桥接，「清风原生模式」对应授权会话，「跟随清风设置」保留清风所选模式。切换后端会取消当前听写，组件缺失或启动失败时不会自动改用其他后端。

在清风激活的空闲输入框内单独按住右 Alt，约 400 毫秒后启动选定的听写程序。看到「正在听写」再说话，松开后识别结果提交到原输入框。启动期间松开会取消。右 Alt 短按、AltGr 和已有组合键按原路径处理。

使用快捷键（默认 Ctrl+Shift+F8）时，按一次开始听写，松开后听写继续，再按一次结束。按住快捷键期间的自动重复不会切换听写状态。

### 社区豆包桥接

「单独启用社区桥接右 Alt 听写」默认关闭。在社区豆包桥接模式下，打开此项后即使清风语音开关关闭或快捷键未绑定，也能按住右 Alt 听写。如需完全关闭听写，请同时关闭此项和清风语音开关。

「智能整理」单独显示，当前社区桥接尚未接通豆包的整理结果，开关暂不可用。实时预览与多遍转写仍可使用。

独立宿主来自 `wind_input/apps/voice`，替代旧的 Python 脚本，使用 `parec` 采音，无需 Wine。默认使用系统输入设备，支持 `DOUBAO_AUDIO_SOURCE` 指定 PulseAudio 源。它通过[社区协议](../../docs/design/doubao-linux-asr.md)联网处理设备注册和语音识别。录音期间会上传音频，取消无法撤回已发送的数据。

支持 Fcitx5 内嵌预编辑的输入框会边说边显示草稿。识别服务可能修改前面的字词和标点。松开右 Alt 后，清风用最终结果替换草稿并上屏一次。按 Esc 或切换输入框会清除草稿。不支持预编辑的应用只显示最终结果。单次录音上限为 60 秒，请在到时前松键。社区模式尚未接入豆包的「智能整理」。

Notepad-- 会把内嵌草稿作为正文回报给输入法，因此清风在该编辑器中只显示听写状态，松开右 Alt 后直接插入最终文字。长按启动听写后，清风会拦截这次右 Alt 松键，避免菜单栏抢走焦点。短按右 Alt 仍可激活菜单。

打包时可通过 CMake 变量 `WIND_NATIVE_VOICE_HELPER` 指定兼容宿主的安装绝对路径。运行时环境变量 `WIND_INPUT_NATIVE_VOICE` 优先。外部宿主无参数启动，通过标准输入接收停止或取消指令。新版插件为社区宿主设置 `WIND_VOICE_PREVIEW=1`，允许它按[听写协议](../../docs/design/doubao-linux-asr.md#清风的社区豆包桥接)输出预览。只返回最终文字的旧宿主仍可用。

## Wine 桥接环境

以下步骤仅适用于桥接。使用独立 Wine x64 前缀与用户自备的豆包输入法 1.1.3.7。前缀保留第三方客户端的本地状态，按个人数据管理。桥接按 `PATH`、`/usr/lib/wine`、`/opt/deepin-wine11-stable/bin`、`/opt/deepin-wine10-stable/bin` 的顺序查找同目录的 Wine 和 wineserver。使用自选版本时，将其 bin 目录置于 `PATH` 最前，并让 Fcitx5 继承同一环境。

桥接程序 `wind_input_voice_bridge` 来自 `wind_input/apps/voice_bridge`。它负责初始化独立 Wine 前缀、管理私有 Xvfb 桌面、检测采音状态和返回最终文本。默认前缀为 `${XDG_DATA_HOME:-$HOME/.local/share}/WindInput/voice-wine`，兼容已初始化的同版前缀。无需 Python。如果旧开发包的 `WIND_INPUT_VOICE` 仍指向 `linux_voice.py`，插件会改用同目录的 `wind_input_voice_bridge`。程序缺失时不会运行旧脚本。

## 准备程序

- 需要 x86_64 Linux、Fcitx5、支持语音设置的清风服务和设置程序。桥接依赖 `zh_CN.UTF-8`、`pactl`、`Xvfb`、`xauth`、`unshare`、Wine x64 和 wineserver。PipeWire 需提供 PulseAudio 兼容服务，未在实体机验收。用户命名空间、挂载命名空间和 PID 命名空间必须可用。受限系统上若不能建立隔离，保持关闭。
- 自行构建时，在 Windows x64 MSVC 开发者终端运行以下命令，再将产物复制到 Linux。文件不含豆包代码。使用已有的 Linux 开发包可跳过该步。

```powershell
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 /Fe:wine_host.exe scripts/voice/wine_host.cpp
```

也可在 Linux 上用 MinGW-w64 构建独立宿主。

```sh
x86_64-w64-mingw32-g++-posix -std=c++17 -O2 -static -s scripts/voice/wine_host.cpp -o wine_host.exe -lole32 -luser32 -luuid
```

- 给 CMake 指定 `WIND_VOICE_HOST` 后，构建会调用 Cargo 编译 Rust 桥接程序，并将它和 `wine_host.exe` 安装到同一目录。也可用 `WIND_VOICE_BRIDGE_BIN` 指定预编译的 Linux 可执行文件绝对路径。单独构建插件时，未指定 `WIND_VOICE_HOST` 则不附带 Wine 桥接组件。
- DEB/RPM 打包脚本另行安装 Rust 桥接程序到 `/usr/lib/windinput`。构建时可设置环境变量 `WIND_VOICE_HOST` 附带自建的 x64 宿主。使用这种包时，下文的 `voice` 设为 `/usr/lib/windinput`，未附带宿主时自行指定 `wine_host.exe` 路径。

```sh
cmake -S wind_linux -B build/voice -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$HOME/.local/opt/windinput-voice" \
  -DWIND_VOICE_HOST="$PWD/wine_host.exe"
cmake --build build/voice -j4
ctest --test-dir build/voice --output-on-failure
cmake --install build/voice
```

## 仅对当前会话试用

保留系统已安装的同版 WindInput 服务、词库和 Fcitx5。开发包使用上面的暂存目录布局。不要复制带个人账号、配置、录音或词库的前缀。初始化可选用安装包或已有版本目录，两种方式都校验 `ImeService.exe`、`tsf-oime-core.dll` 和 `doubaoime-rpc-new.dll` 的 SHA-256。

先检查隔离与音频。初始化仅接受尚不存在的目标前缀，不触发听写。目标位置预留约 1.5 GB。若失败请先定位缺少的依赖，重新准备时换一个空位置。

```sh
root="$HOME/.local/opt/windinput-voice"
voice="$root/libexec/windinput/voice"
export WIND_VOICE_PREFIX="${XDG_DATA_HOME:-$HOME/.local/share}/WindInput/voice-wine"
unshare --user --map-root-user --mount --pid --mount-proc --fork --kill-child true
pactl get-default-source
```

使用安装包时，将 `DOUBAO_INSTALLER` 设为可信的 `DoubaoIME_Installer_1.1.3.7_release.exe` 路径。桥接先校验安装包副本，再在独立网络命名空间和临时 Wine 前缀内静默运行安装器。此步骤需要 `unshare --net` 可用，且 `/tmp` 另有约 1.5 GB 空间。仅复制版本目录，随后在目标前缀重新注册 DLL。临时前缀不会隔离用户文件访问。

```sh
"$voice/wind_input_voice_bridge" --prepare-installer "${DOUBAO_INSTALLER:?Set DOUBAO_INSTALLER}" "$voice/wine_host.exe"
```

已有完整的 x64 版本目录时可跳过安装包。将 `DOUBAO_DIR` 设为包含上述三个文件、其余依赖、`files` 和 `Assets` 的 `versions/v1.1.3.7` 目录。

```sh
"$voice/wind_input_voice_bridge" --prepare "${DOUBAO_DIR:?Set DOUBAO_DIR}" "$voice/wine_host.exe"
```

让 Fcitx5 在启动时继承以下变量。若通过软件包已安装同一版本的插件，跳过两条 `FCITX_*` 路径设置。临时测试使用同一终端运行命令，保存编辑中的内容后再重启 Fcitx5。请按本机布局调整原有模块目录，确保同时能加载键盘和 DBus 模块。

```sh
export WIND_INPUT_VOICE="$voice/wind_input_voice_bridge"
export FCITX_ADDON_DIRS="$root/lib/fcitx5:${FCITX_ADDON_DIRS:-/usr/lib/x86_64-linux-gnu/fcitx5}"
export FCITX_DATA_DIRS="$root/share/fcitx5:${FCITX_DATA_DIRS:-/usr/share/fcitx5}"
fcitx5 -rd
```

需要配套的新清风核心、设置程序和 Fcitx5 插件。在清风设置的「按键 → 语音输入」启用豆包语音输入并保存。快捷键由服务下发，默认 Ctrl+Shift+F8。旧的 `WIND_INPUT_VOICE_KEY` 已停用。未收到支持语音的服务状态时不占用快捷键。

选择清风，点入没有选区的普通输入框。在没有组字或候选时按一次 **Ctrl+Shift+F8**。看到“正在听写”再说话，第二次按同一快捷键结束。按 **Esc** 放弃。启动期间再按快捷键也会放弃。首次启动有等待时间，输入框若不显示辅助面板，请通过系统录音指示确认采音是否开始。录音上限为 60 秒。单行结果通过 Fcitx5 原输入上下文提交一次。收不到最终文字时不会重试写入。

首次确认豆包开始采音后，桥接在此前缀写入空标记 `.wind-voice-capture-ready-v1`。以后宿主确认焦点后会跳过合计 1.85 秒的等待，仍须检测到实际采音才显示“正在听写”。快速启动等待采音超时时会尝试移除标记，下次手动触发恢复首次启动流程，不会自动重录。升级前已使用过的前缀也需先成功采音一次。

选择 Wine 桥接并启用快捷键后，Fcitx5 会后台启动 Wine 和豆包客户端。客户端可能联网，待机期间不触发录音。新宿主复用私有桌面、服务和窗口，每轮清空私有剪贴板。每轮就绪时重新计时，连续空闲 4 小时后自动退出。取消或出错也会结束会话。回收后首次触发需重新启动。原生和社区模式不参与预热。

已初始化的前缀保留其原有 `drive_c/wine_host.exe`。旧宿主仅支持短暂预热和单次听写。要在当前会话尝试复用，可在启动 Fcitx5 时将 `WIND_VOICE_SESSION_HOST` 设为可信新版 `wine_host.exe` 的 Linux 绝对路径。该路径须能被 Wine 访问。日常停用可在清风设置关闭开关，改键或停用会取消当前听写。移除组件时清除 `WIND_INPUT_VOICE` 和 `WIND_VOICE_SESSION_HOST` 并恢复原有 Fcitx5 模块路径后重启 Fcitx5。

## 隔离、协议与限制

- 插件只执行配置的绝对路径，不解析 shell 参数。只配置自己信任的程序。通过私有 socket 传输标准输入输出。`--standby` 每轮先报告 `armed\n`，等用户触发后插件发送 `start\n`。宿主报告 `ready\n` 后可以接收 `stop\n`，启动期间也可能收到 `cancel\n`。停止后的 `final ` 加一条非空 UTF-8 正文，待机协议以 LF 结束，单次协议要求 EOF 和成功退出。最大 65536 字节，拒绝 ASCII 控制字符（含 Tab、换行、Esc 和 DEL）。启动、录音、收尾的超时分别为 45、60、20 秒。
- 每个桥接进程启动独立的 Xvfb 和 PID 命名空间。仅私有显示器上合成右 Alt，只有观察到豆包的 PulseAudio 采音流才报告就绪。松键后从独立 Wine 剪贴板读取本轮新增文本，确认采音流消失后交给 Fcitx5。正常桌面剪贴板不参与。没有修改或绕过豆包的授权和联网检查。该隔离用于避免与桌面串扰，Wine 仍能访问用户权限内的文件。
- 失焦、切换输入法、reset、输入其它普通按键、进入敏感输入框或可见选区变化均取消。能提供 surrounding text 的宿主还校验光标与本地文本摘要，不向听写进程传送上下文。未报告敏感状态、选区或光标变化的宿主存在识别盲区。不要在敏感位置或共享账号中使用。
- 只验证这一版豆包，依赖默认右 Alt 长按、Wine 的剪贴板回退和可识别的 PulseAudio 应用名。语音不参与清风词频、联想、上屏统计或扩展文本事件。实际应用兼容情况见[开发记录](../../docs/design/voice-integration-log.md)。

## 复测

Rust 测试可单独运行。`--include-ignored` 需要 Xvfb 和 xauth，模拟 Wine、录音与识别结果。Fcitx5 集成测试另需 Python 的 dbus-next、Fcitx5、pkg-config、DBus 和 gdbus。测试驱动不随桥接组件安装。

```sh
(cd wind_input && cargo test --locked -p wind_input_voice_bridge -- --include-ignored)
sh scripts/linux/voice-e2e.sh build/voice
```

联网用例仅适用于[专用合成音频环境](README.md)。使用包含“你好”“星期”“语音”的合成中文 WAV。测试先取消一次，再听写一次，仅断言结果，不打印正文。

验证官方客户端免登录桥接时，下面的命令会创建临时 Wine 前缀、私有 PulseAudio 和显示器，测试结束后销毁前缀。需可用的用户命名空间、tmpfs 和约 2 GiB 可用内存。仅指定自己信任的客户端目录、宿主和合成语音。客户端会联网处理设备信息和音频。通过此测试只能证明官方客户端在测试环境中可以听写，清风原生直连需单独验证。

```sh
sh scripts/linux/voice-guest-e2e.sh --allow-online-synthetic \
  build/voice "$DOUBAO_DIR" /path/to/wine_host.exe synthetic.wav
```

若已有专用隔离环境，确保空输出设备与 synthetic 是隔离服务的唯一音源，已导出 `PULSE_SERVER`、`PULSE_SOURCE=synthetic` 和专用 `WIND_VOICE_PREFIX`，不能接入真实麦克风。

```sh
unshare --user --map-root-user --mount --pid --mount-proc --fork --kill-child \
  sh scripts/linux/voice-e2e.sh build/voice --allow-online-synthetic synthetic.wav
```

### 排查分句截断

仅在上述私有合成音源环境中使用诊断宿主，联网前需明确授权。用单独的空前缀执行 `--prepare`，宿主参数传入下列诊断版。不要将它打入发行包或覆盖日常使用的宿主。

```sh
x86_64-w64-mingw32-g++-posix -std=c++17 -O2 -static -s -DWIND_VOICE_PROBE \
  scripts/voice/wine_host.cpp -o wine_probe.exe -lole32 -luser32 -luuid
```

诊断版要求 `PULSE_SOURCE=synthetic`。每次独立听写后读取 `$WIND_VOICE_PREFIX/drive_c/wind-probe.tsv`。文件按行追加，三列依次为本次宿主启动观察后的毫秒数、事件和 UTF-16 码元数。只在 `change` 事件记录长度，空剪贴板和没有可读文本时记 0。其余事件为右 Alt 按下、松开（`down`、`up`）、首次输出（`first`）及观察结束（`end`）。不写入文本或录音。

首条结果写入管道后，诊断版继续观察 3 秒再退出。桥接等待 EOF，因而实验期间会延后回填。宿主约每 30 毫秒轮询一次，可能漏掉两次轮询之间的短暂更新。缺少 `end` 时不能认定观察窗口已完整覆盖。常规构建不包含探针。

对照时固定两段合成语音，裁掉首尾静音，分别插入 0、0.5、1、2、3 秒静音。检查虚拟音源上的实际声段跨度、最大静音间隔以及豆包录音流的活跃区间。分别核对前后段关键词是否出现，避免仅依据结果长度判断完整性。
