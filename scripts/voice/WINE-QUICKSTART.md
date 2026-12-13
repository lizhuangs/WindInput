# Linux 用清风和 Windows 版豆包听写

本指南适用于 x86_64 Linux、Fcitx5 和 Windows 版豆包输入法 1.1.3.7。已安装并能打字的用户可以直接看[启用与使用](#启用与使用)。安装包和 Wine 前缀只需准备一次。

## 启用与使用

1. 打开 **清风输入法 → 设置 → 按键 → 语音输入**，打开「启用豆包语音输入」。
2. 将「语音输入模式」设为 **桥接模式**。保持「语音输入快捷键」已绑定，默认是 `Ctrl+Shift+F8`，保存设置。「社区豆包桥接」和「原生模式（实验性）」走其他程序，不使用这里的 Wine 预热。
3. 切到清风，在普通文本框点一下。先结束拼音组字并取消选区。**单独按住右 Alt，看到「正在听写」再说话，说完松开**。也可以按一次绑定的快捷键开始，再按一次结束。两种操作选一种即可。
4. 等文字写回原输入框。按 `Esc` 放弃。启动时提前松开右 Alt、切换焦点或移动光标都可能取消本轮。密码框和标记为敏感的输入框不支持听写。

右 Alt 有约 400 毫秒的长按判定。短按、左 Alt、AltGr 和组合键不会按上述方式开始听写。Wine 桥接在结束后一次写入最终文字，录音期间看不到逐字草稿属正常现象。单次录音上限为 **60 秒**，请在到时前结束。

**隐私提示**　豆包客户端可能在预热时联网。桥接在待机时不发送录音按键。开始听写后音频由豆包客户端联网处理，取消只能阻止文字上屏。私有 Xvfb 隔离窗口和剪贴板，Wine 仍有权限访问当前用户可读的文件。只使用可信的安装包和宿主程序。

## 首次安装

### 1. 检查基础环境

先安装匹配的清风 Linux 软件包，确认能用清风打字并打开设置。下列命令以 Debian 系 x86_64 桌面为例。已有 Fcitx5 和 Wine 时无需重复安装。实测环境使用 Fcitx5 5.1.12 和 Deepin Wine 11。

```sh
uname -m
locale -a | grep -i 'zh_CN.utf'
command -v fcitx5 fcitx5-remote Xvfb xauth unshare pactl
unshare --user --map-root-user --mount --pid --mount-proc --fork --kill-child true
pactl get-default-source
pactl list short sources
```

缺少工具时可从系统软件源安装 `xvfb`、`xauth`、`util-linux`、`pulseaudio-utils` 和 `locales`，并启用 `zh_CN.UTF-8`。PipeWire 需要 PulseAudio 兼容服务。选择真实麦克风作为默认输入，避免选中以 `.monitor` 结尾的扬声器监听源。

安装 x64 Wine，确保 `wine64` 或 `wine` 与 `wineserver` 或 `wineserver64` 来自同一目录。桥接先查 `PATH`，也会查 `/usr/lib/wine` 和 `/opt/deepin-wine{11,10}-stable/bin`。若系统禁止用户命名空间，先处理运行环境问题，不要去掉隔离或用 root 运行听写。

### 2. 准备匹配的三个组件

| 组件 | 职责 |
|---|---|
| `libwindinput.so` | 接收清风设置和快捷键、管理待机进程、向原输入框提交文字 |
| `wind_input_voice_bridge` | 在独立 Wine 前缀和 Xvfb 中启动客户端，确认录音开始和结束 |
| `wine_host.exe` | 在 Wine 内提供可聚焦的空白窗口，读取本轮私有剪贴板结果 |

若软件包已包含同版组件，设置 `voice=/usr/lib/windinput`。有的包没有附带 `wine_host.exe`。要使用 4 小时待机，应选配套的新版插件、桥接程序和宿主。旧前缀里的宿主不会因替换 Linux 程序而自动更新。

需要从源码构建时，准备好 CMake、C++ 编译器、Fcitx5 开发包、Rust/Cargo 和 MinGW-w64。在仓库根目录执行下列命令。安装目标是用户目录，保留系统包及其词库。

```sh
root="$HOME/.local/opt/windinput-voice"
build="$HOME/build-cache/windinput-voice-local"
mkdir -p "$build"
x86_64-w64-mingw32-g++-posix -std=c++17 -O2 -static -s \
  scripts/voice/wine_host.cpp -o "$build/wine_host.exe" -lole32 -luser32 -luuid
cmake -S wind_linux -B "$build" -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$root" -DCMAKE_INSTALL_LIBDIR=lib \
  -DWIND_BUILD_ADDON=ON -DWIND_VOICE_HOST="$build/wine_host.exe"
cmake --build "$build" -j4
ctest --test-dir "$build" --output-on-failure
cmake --install "$build"
voice="$root/libexec/windinput/voice"
```

### 3. 初始化独立前缀

在同一终端继续。默认前缀已存在且有 `.wind-voice-v1` 时，跳到第 4 步。初始化要求目标目录尚不存在。前缀需约 1.5 GB，使用安装包时另给 `/tmp` 预留约 1.5 GB。

```sh
export WIND_VOICE_PREFIX="${XDG_DATA_HOME:-$HOME/.local/share}/WindInput/voice-wine"
test -x "$voice/wind_input_voice_bridge" && test -s "$voice/wine_host.exe"
if test -f "$WIND_VOICE_PREFIX/.wind-voice-v1"; then echo '已初始化，跳到第 4 步'; fi
```

**方式 A，使用安装包。** 将文件路径改成实际位置，路径有空格时保留引号。安装过程需要独立网络命名空间。程序会校验安装包副本，在临时前缀中安装，再复制客户端文件并注册。

```sh
installer="$HOME/Downloads/DoubaoIME_Installer_1.1.3.7_release.exe"
sha256sum "$installer"
unshare --user --map-root-user --net true
"$voice/wind_input_voice_bridge" --prepare-installer "$installer" "$voice/wine_host.exe"
```

本次验证的安装包 SHA-256 为 `8307995a62d957f4231e0982438e90d371d0874d6b6988fe28bdb20bdb9a909a`。同名文件也应核对摘要。

**方式 B，使用已有 Windows 安装目录。** 若挂载的 Windows 分区已有完整客户端，可直接指定版本目录，跳过方式 A。目录中应有 `ImeService.exe`、`tsf-oime-core.dll`、`doubaoime-rpc-new.dll`、`files` 和 `Assets`。两种方式都会校验三个核心文件。

```sh
app="/mnt/windows/Program Files/DoubaoIME/versions/v1.1.3.7"
"$voice/wind_input_voice_bridge" --prepare "$app" "$voice/wine_host.exe"
```

### 4. 加载并验证

系统包已经提供全部配套组件、前缀宿主也为新版时，正常启动 Fcitx5 即可。使用用户目录构建版时，在上面的终端执行以下命令。先完成正在输入的文字，重启 Fcitx5 会中断组字。

```sh
export WIND_INPUT_VOICE="$voice/wind_input_voice_bridge"
export WIND_VOICE_SESSION_HOST="$voice/wine_host.exe"
export FCITX_ADDON_DIRS="$root/lib/fcitx5:${FCITX_ADDON_DIRS:-/usr/lib/x86_64-linux-gnu/fcitx5}"
export FCITX_DATA_DIRS="$root/share/fcitx5:${FCITX_DATA_DIRS:-/usr/share/fcitx5}"
fcitx5 -rd
fcitx5-remote -s windinput
fcitx5-remote -n
```

`WIND_VOICE_SESSION_HOST` 指定 Wine 可访问的 Linux 绝对路径，可在保留旧前缀的情况下试用新版宿主。上述变量随当前进程环境生效。注销或从普通环境重启 Fcitx5 后，临时路径不会自动恢复。**长期使用**建议安装包含同版组件的正式软件包，或让桌面启动 Fcitx5 时继承稳定的用户安装路径。不要把登录会话的临时目录写入启动配置。

回到[启用与使用](#启用与使用)完成设置。首次在普通文本框激活清风后，可在终端用以下命令检查插件路径和进程。测试时只观察状态，无需打印识别内容。

```sh
pid=$(pgrep -u "$(id -u)" -x -n fcitx5)
grep -m1 libwindinput.so "/proc/$pid/maps"
pstree -p "$pid" | grep -E 'wind_input_voic|ImeService|wine_host|Xvfb'
pactl list short source-outputs
```

连续说两句不同内容，确认每轮只上屏一次。间隔超过 3 分钟后再试，正常情况下宿主和服务 PID 保持不变，待机时应无豆包活动采音流。其他应用也可能录音，仅凭列表非空无法判断豆包正在录音。

## 启动速度与待机

清风收到语音快捷键配置后启动桥接程序。桥接准备私有 Xvfb、Wine、豆包服务和空白窗口，等收到明确的启动指令后才模拟右 Alt。观察到豆包实际采音后，界面才显示「正在听写」。松开后，桥接等到有效文字和采音结束，再将结果交给原输入框。

每轮正常完成后，宿主清空私有剪贴板，复用同一个窗口和服务。下一轮准备好后重新计算 **4 小时空闲时间**。这样会持续占用一部分内存，适合工作期间间歇使用。超过时限、取消、关闭语音、更换模式、进程异常或重启 Fcitx5 都可能结束会话，下一次可能需要冷启动。4 小时是当前代码的设定值，设置页没有时长选项。

| 阶段 | 本机观察 | 如何理解 |
|---|---|---|
| 早期每轮重新启动 | 约 5 秒 | 从「正在启动听写」到「正在听写」的使用反馈 |
| 已成功采音的前缀 | 约 2.9 秒 | 通过 `.wind-voice-capture-ready-v1` 跳过约 1.85 秒初始化等待，仍检查采音 |
| 预热就绪后 | 约 0.13 秒 | 合成语音测试中从桥接收到启动指令到确认采音，不含按键判定和界面刷新 |
| 连续两轮之间 | 约 0.03～0.19 秒 | 从上一轮结果返回到窗口可以再次接收启动指令 |

这些数字的计时起点不同，不能直接换算成端到端加速比。默认右 Alt 长按判定本身就需要约 0.4 秒。首次启动、系统负载、麦克风和网络都可能改变体感。

本次在私有 PulseAudio 和独立 Fcitx5 中，用 Huayan 合成中文完成一轮转写。空闲 65、75、165 秒时，桥接、豆包服务和 Windows 宿主的进程号均未变化，待机抽查未发现豆包活动采音流。165 秒后再次通过快捷键触发，约 0.134 秒检测到采音，第二轮也只提交一次并命中两个关键词。该测试跨过了旧版的三个超时点，未覆盖完整 4 小时、系统休眠或真实麦克风。

## 按现象排查

| 现象 | 先检查什么 |
|---|---|
| 右 Alt 无反应 | 确认当前输入法为清风、未组字、无选区、语音开关开启且绑定有效。尝试两次按快捷键，区分右 Alt 被桌面截获和后端没有启动。 |
| 找不到桥接模式 | 新版在清风自己的「按键 → 语音输入」选择。若旧版 Fcitx5 插件仍有独立模式选择，检查是否强制覆盖了清风设置。升级时保持核心、插件和设置程序匹配。 |
| 总停在「正在启动听写」 | 检查默认音源、麦克风权限、网络和豆包语音授权，再检查 Wine、命名空间和前缀标记。不要提前说话。启动超时不会自动重录。 |
| 隔一分钟又要等几秒 | 核对实际加载的插件、桥接和宿主。旧插件约 70 秒回收，旧桥接约 60 秒退出，上一版可复用宿主还有 160 秒总计时。只换其中一个仍会失效。 |
| 前缀已存在或提示 `Unsupported build` | 不覆盖已有前缀。核对安装包摘要和版本目录。需要重建时指定全新路径，并让 Fcitx5 继承同一 `WIND_VOICE_PREFIX`。 |
| 出现启动错误或切换后端后首次长按无效 | 确认没有另一份桥接占用同一前缀。上一次取消需要回收进程，等结束后再按。不要运行全局 `wineserver -k`，以免影响其他 Wine 应用。 |
| 有录音指示却没有文字 | 说完再松开，等待「正在结束听写」消失。避免切换窗口、移动光标或触发其他按键。先在普通文本编辑器复测，排除应用兼容问题。 |
| 只返回后半句或个别字丢失 | 先检查是否在就绪前开口、输入音量过低或选错设备。用同样两句话分别连续读和中间停顿再读，记录丢失的位置与停顿长度。 |

### 截断与流式识别

Windows 版豆包通过 Wine 返回本轮最终文字。清风其他模式的流式预览走独立路径。现有证据不足以认定曾经切换流式识别导致了这里的截断，也无法据此保证改为整句返回就能解决。

隔离音源对照中，eSpeak NG 多次只保留后段，AISHELL-3 出现错字和漏词。较自然的 Huayan 在整段合成以及插入 0、0.5、1、2、3 秒静音的各次测试里，去标点后均匹配参考文本。20 次观察里有 19 次只出现一次剪贴板更新，没有观察到先短后长的结果。因此保留松键后提交最终文字的方式，不额外等待 3 秒。样本量有限，真实麦克风还会受环境影响。详见[音源对照及限制](../../docs/design/voice-integration-log.md#wine-中文神经合成音源对照)。

## 停用、回退与复测

- 暂停使用时，在清风设置关闭「启用豆包语音输入」。若另行启用了社区桥接的右 Alt 开关，完全停用时也要关闭它。
- 回退临时版时，先结束组字，再从没有加载试用环境变量的新终端运行 `fcitx5 -rd`，或注销后重新登录。检查实际插件路径是否回到系统目录。保留原来的前缀和用户词库。
- 旧前缀可能保存第三方客户端状态，应作为个人数据管理。不要上传前缀、会话文件、真实音频或识别文本。反馈问题时记录版本、触发方式、等待时长、是否冷启动和故障阶段即可。
- 开发复测可运行下列离线测试。联网复测需要明确授权，并使用[独立音源测试流程](LINUX.md)和合成中文样本。

```sh
(cd wind_input && cargo test --locked -p wind_input_voice_bridge -- --include-ignored)
ctest --test-dir "$build" --output-on-failure
sh scripts/linux/voice-e2e.sh "$build"
```
