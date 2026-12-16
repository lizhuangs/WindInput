# 清风语音输入

清风「按键 → 语音输入」支持豆包和自选云服务。默认关闭语音输入，升级保留桥接行为。[开发记录](../../docs/design/voice-integration-log.md)列出测试范围、遇到的问题和处理方法。本文后半部分的旧 RPC 探针仅用于复现实验。

| 模式 | 依赖 | 操作 |
|---|---|---|
| 桥接模式（默认） | Windows 已安装的豆包输入法和清风听写小窗，或 [Linux Wine 环境](LINUX.md) | Windows 在小窗内长按右 Alt、松开后按 Enter。Linux 再按快捷键结束 |
| 原生模式（实验性） | 豆包输入法会话，无需 Wine | 按清风快捷键开始，等提示后说话，再按一次结束。只向原输入框写入最终文字 |
| 社区豆包桥接（Linux） | 社区听写宿主 | 快捷键或独立右 Alt 听写 |
| 云服务 | 自己的火山引擎或阿里云授权 | 设置服务地址和密钥后，按快捷键开始，再按一次结束 |

### 配置云服务

在「按键 → 语音输入」开启语音输入，选择「云服务」，点击「配置云服务」。
服务地址填写完整的 `wss://` WebSocket 地址。可保持预填值，使用自建网关时需兼容对应协议。
确认目标可信后再填写密钥，服务商可能按用量收费。协议详见[火山引擎流式语音识别](https://www.volcengine.com/docs/6561/1354869)和[阿里云 Fun-ASR 客户端事件](https://help.aliyun.com/zh/model-studio/fun-asr-client-events)。

| 服务商 | 默认服务地址 | 授权与选项 |
|---|---|---|
| 火山引擎 | `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async` | API Key 方式留空 App ID。旧版填写 App ID 和 Access Token。资源 ID 按已开通服务填写，默认 `volc.seedasr.sauc.duration` |
| 阿里云 | `wss://dashscope.aliyuncs.com/api-ws/v1/inference` | 填写对应地域的 DashScope API Key，默认模型 `fun-asr-realtime` |

保存配置后应用语音模式，默认快捷键为 Ctrl+Shift+F8。每次听写只使用所选服务，失败时不会改投其他服务。
云服务不需要豆包设备会话或外部签发程序。仅模式名 `cloud` 进入常规配置。
本机目录的 `voice-cloud.json` 以明文保存一套配置（Linux 仅当前用户读写），不会通过配置 RPC 下发。
保存另一家时会替换原配置。切换地址或账号时需重新输入密钥。删除此文件即可清除本机授权。

### 豆包设备会话的当前限制

设置 `keys.voice_mode = "native"` 只选择协议。现阶段需要可用的设备会话或获准给清风签发会话的授权程序。清风没有内置豆包输入法的签发程序，尚未验证真实设备授权、计费或服务端兼容性。缺少授权时请保留桥接模式。清风不读取其他客户端的数据，不回退到其他识别服务。

已获授权的测试环境可将 `WIND_VOICE_SESSION` 指向只允许本人读取的本地 JSON 文件绝对路径。文件不超过 16 KiB，要求 `aid`、`device_id`、`token` 三个字符串字段，前两项仅数字。可选整数 `expires_at` 表示到期时刻的 Unix 秒数。缺省时由服务端判断有效性。Windows 需要目标应用继承该环境变量，Linux 需要 Fcitx5 继承，并限制文件权限（如 `0600`）。请勿将会话内容发到聊天、日志、仓库或同步目录。

可单独运行 `wind_input --voice-native --check-session`。此命令不打开麦克风，不发音频。文件缺失、格式错误或已知过期时本地退出。通过本地检查后，会向豆包发送设备和会话信息，收到任务和会话两次确认后发送结束请求。退出码为 0 仅表示两次确认成功，不能证明转写可用。失败返回 1，不输出凭据或服务端正文。更新同一路径的授权文件后，下次调用会重新读取。

### 申请与续期（仅授权集成环境）

这里的命令是清风与外部授权程序的约定。普通豆包输入法安装包、豆包开放平台访问令牌、火山引擎密钥均不能直接填入。未配置授权程序时，仍只读取上面的会话文件。

1. 在仅当前用户可写、可读的本机目录中选择会话文件路径，设置 `WIND_VOICE_SESSION`。首次申请时目录须已存在，目标文件须不存在。Windows 目录需限制访问权限，Linux 建议目录权限为 `0700`。
2. 将 `WIND_VOICE_SESSION_PROVIDER` 设为可信授权程序的绝对路径，Windows 要求 `.exe`。该程序会以当前用户身份运行。两个变量都要让听写宿主继承，切勿指向下载后未经核实的程序。
3. 显式运行 `wind_input --voice-native --request-session`。授权程序负责交互和签发。清风对返回的会话做无音频联网预检，成功后才创建文件。出现同名文件时退出，不覆盖。
4. 运行 `wind_input --voice-native --renew-session` 可主动续期。已配置授权程序时，听写子进程在打开麦克风之前检查有效期，剩余时间不超过 90 秒（含已过期）就尝试续期一次。没有到期时间的旧文件只能手动续期。续期失败时保留原文件并停止本次听写，不重放音频。

如果可信授权程序支持免登录签发，可用 `WIND_VOICE_AUTO_GUEST=1` 替代第 3 步。它默认关闭，仍需第 1、2 步。首次听写时仅在指定文件不存在的情况下请求 `guest`，通过无音频联网预检后才保存并开始录音。已有的有效会话直接复用，临近过期时走 `renew`。损坏的文件不会被重新申请覆盖，失败时不会退回交互登录。`--check-session` 始终只检查现有文件，不触发签发。此选项只控制清风调用授权程序的时机，仓库未附带豆包设备签发程序。

清风直接启动授权程序，传入单个参数。`request` 最多等待 90 秒，`guest` 和 `renew` 各 8 秒且须无交互。授权程序自行管理其设备绑定和长期续期凭据，成功以退出码 0 结束，标准输出只写一份不超过 16 KiB 的 UTF-8 JSON。响应需包含上述三个字符串字段及整数 `expires_at`，预检完成后剩余有效期须超过 90 秒。续期要求应用和设备不变、令牌已轮换且有效期延长。不要在程序日志或命令行中输出凭据。

清风只保存这四个字段。申请和续期使用同目录的 `.lock` 文件协调并发，预检通过后从同目录临时文件发布。预检、申请和续期都不采音。退出码 0 表示操作成功，1 表示失败。授权程序和服务端正文不会出现在清风的错误输出中。

### 录音和停止

原生听写最长 60 秒，录音期间会持续向选定的语音服务发送音频。再次按快捷键或松开用于长按听写的右 Alt 后，清风停止采音并等待最终确认，只向原输入框提交一次。中间结果不会上屏。取消或失焦会停止发送并放弃回填，已发送的音频无法撤回。Windows 使用默认录音设备，Linux 使用 `parec`，找不到时使用 `arecord`。编译需要 CMake 构建 Opus。

### 原生模式的合成语音测试

在 `wind_input/` 下运行。将 `WIND_VOICE_TEST_PCM` 指向只包含合成语音的 16 kHz 单声道 S16LE 裸音频文件，时长 20 ms 至 60 秒。在线用例检查“你好”“星期”“语音”三个片段，不输出识别正文。

- 运行 `cargo test -p wind-voice-asr streaming::tests` 验证本地回环 WebSocket、首尾帧、取消和队列满等情况。用例使用模拟会话，不连接外部服务。
- 离线运行 `cargo test -p wind-voice-asr -- --ignored --exact tests::synthetic_offline_round_trip`。该用例逐帧解码 Opus，检查模拟服务返回的最终文本，不读取真实会话。
- 仅在获准联网的授权集成环境中，为单次测试设置 `WIND_VOICE_ALLOW_ONLINE_SYNTHETIC=1` 并运行 `cargo test -p wind-voice-asr -- --ignored --exact tests::synthetic_online_transcription`。该用例与正式听写共用授权流程，按配置可能申请或续期会话，成功后流式上传指定样本。未获授权时跳过。

## Windows 直接在原输入框听写

豆包输入法 1.1.3.7 提供「语音输入 → 全局唤起语音 → 临时模式」。将长按模式设为右 Alt，输入模式选实时模式。保持清风为当前输入法，聚焦可编辑的普通文本框，按住右 Alt 说话，松开结束。按豆包设置中的说明，临时模式会在语音结束后返回之前的输入法。此入口由豆包处理，不调用清风听写小窗，无需先按 Ctrl+Shift+F8。

全局唤起对其他输入法也生效。要停用，在豆包的「全局唤起语音」里选择「关闭」。清风的开关和模式选择均不改变豆包的全局快捷键。实体键验证结果见[开发记录](../../docs/design/voice-integration-log.md)。

## Windows 桥接听写

`windows_capture.exe` 是独立的单次听写宿主。需要已安装并运行的豆包输入法、本机可用的麦克风和豆包的右 Alt 长按说话快捷键。已在 Windows x64 与豆包 1.1.3.7 实测。它会在自己的前台 RichEdit 中激活豆包，豆包按自身设置处理录音和联网识别。

在仓库根目录用 x64 MSVC 开发者 PowerShell 构建和验证。

```powershell
$out = Join-Path $HOME 'build-cache/wi-native-voice'
New-Item -ItemType Directory -Force $out | Out-Null
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 "/Fo$out/windows_session_tests.obj" "/Fe$out/windows_session_tests.exe" scripts/voice/windows_session_tests.cpp
& "$out/windows_session_tests.exe"
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 "/Fo$out/windows_capture.obj" "/Fe$out/windows_capture.exe" scripts/voice/windows_capture.cpp
& "$out/windows_capture.exe" --check
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 "/Fo$out/windows_insert.obj" "/Fe$out/windows_insert.exe" scripts/voice/windows_capture.cpp /link /SUBSYSTEM:WINDOWS /ENTRY:wmainCRTStartup
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 "/Fo$out/windows_target_tests.obj" "/Fe$out/windows_target_tests.exe" scripts/voice/windows_target_tests.cpp
& "$out/windows_target_tests.exe"
```

### 通过 WindInput TSF 写入原文档（实验）

此路径需要同时更新 TSF DLL 和 `wind_voice.exe`。Windows x64 正式版和开发版分别使用 `scripts/dev.ps1 m1`、`scripts/dev.ps1 dm1`，同时构建两个架构的 DLL 和一个 x64 宿主。`pm1`、`pdm1` 随 TSF 部署宿主。ARM64 包暂不启用。下列命令在 x64 MSVC 开发者 PowerShell 中构建到独立目录，不注册 DLL，也不修改当前输入法。已有的 `windows_insert.exe --insert` 可以继续独立试用。见[开发与验证记录](../../docs/design/voice-integration-log.md)。

```powershell
$out = Join-Path $HOME 'build-cache/wi-native-voice'
cmake -S wind_tsf -B "$out/tsf-build" -A x64 "-DWIND_TSF_OUTPUT_DIR=$out/tsf-out" -DWIND_TSF_VOICE=ON -DWIND_TSF_TESTS=ON
cmake --build "$out/tsf-build" --config Release
ctest --test-dir "$out/tsf-build" -C Release --output-on-failure
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /WX /MT /O2 /DUNICODE /D_UNICODE /Iwind_tsf/include "/Fo$out/" "/Fe$out/tsf-out/windows_tsf_tests.exe" scripts/voice/windows_tsf_tests.cpp wind_tsf/src/VoiceSession.cpp
& "$out/tsf-out/windows_tsf_tests.exe"
```

最后一条命令会打开短暂的 RichEdit 测试窗口，使用真实的 TSF 上下文和编辑锁，子进程只返回固定文字。请在空闲的交互桌面运行。若要测试真实录音，可运行 `& "$out/tsf-out/windows_tsf_tests.exe" --demo`。它会打开同目录的 `wind_voice.exe`，按住右 Alt 说一句短句，松开并等待核对提示，再按 Enter。测试检查文字插入 A 和 B 之间，成功时输出 `passed=1`。测试驱动直接调用会话代码，未覆盖已注册输入法的命令路由和密码识别。

使用配套的清风核心、设置程序和 TSF DLL，将 `wind_voice.exe` 放在服务同目录。在清风设置的「按键 → 语音输入」启用语音输入，选择桥接模式并保存。默认关闭，开启后使用 Ctrl+Shift+F8，也可改为其他组合键。开启前移除以前手工添加的 `command:proc.run(..., "--wind-tsf")` 听写绑定，防止旧命令独立启动。旧 DLL 无法识别专用参数。不要直接运行 `--tsf-child`。

等价的用户配置如下，已有 `[keys]` 时合并这两个字段。

```toml
[keys]
voice_enabled = true
voice_input = "ctrl+shift+f8"
```

使用清风小窗时，切换到已配置快捷键的清风输入法，在可写文档中清空选区并结束组字。按 `Ctrl+Shift+F8`，等到“WindInput 语音输入 · 豆包”小窗出现，光标在小窗内时再长按右 Alt。看到波形后说话，松开结束，出现核对提示后按一次 Enter。无需手动切到豆包。

切换文档、光标变化、密码状态、上下文失效或无法获取编辑锁都会放弃写入。前台窗口和编辑控件须在同一进程，TSF 线程须持有编辑焦点。已验证记事本、Chrome 和 Edge 的普通文本框。跨进程嵌入、网页富文本和 Office 仍待验证。此模式不会自动回退到编辑框消息、剪贴板或模拟按键。

### 独立原生编辑框回填（实验）

`windows_insert.exe` 与命令行宿主共用源码。GUI 构建避免弹出控制台抢走目标焦点。先把程序放在固定目录。在 WindInput 的全局自定义按键中加入以下绑定，路径改成实际位置。保留原有绑定，选择未占用的组合键，删除这条绑定即可停用。

```toml
[keys.key_actions]
"ctrl+shift+f8" = 'command:proc.run("D:/Tools/windows_insert.exe", "--insert")'
```

1. 在原生编辑框内放好光标，结束当前组字并取消选区。按快捷键，保持焦点不变，等听写窗口出现。
2. 按住右 Alt 说话，松开后等待核对提示。按 Enter 归还焦点并写入一次，Esc 或切窗放弃。写入结果不确定时请检查原框，程序不会重试。
3. 支持与顶层窗口同进程的 `Edit`、`RichEdit20W`、`RichEdit50W` 和 `RichEditD2DPT`。单次结果限单行，写入后总长度须少于 65535 个 UTF-16 码元。密码、只读、数字框和已有选区会被拒绝。此路径不适用于网页、自绘控件和多数 Electron 应用。

绑定的是辅助进程启动时的前台控件，快捷键到启动之间存在时间差。程序检查窗口、线程、进程、控件、选区和长度，并监听原控件的内容变化与销毁事件。不会读取原文、使用剪贴板或模拟粘贴。应用可能不发送事件或自行过滤输入，尤其是复用同一控件切换文档时，无法保证文档身份。只在普通、非敏感的编辑框中试用。命令绑定会占用该快捷键，即使目标不支持回填。

自动测试会短暂切换两个测试进程的窗口，无需豆包或录音。手动联调可运行 `& "$out/windows_target_tests.exe" --demo`，前台测试框会启动同目录的 GUI 宿主。按上面的步骤听写并确认，成功时输出 `inserted_at_caret=1 other_unchanged=1`。它检查文字是否插在 A 和 B 之间以及另一框是否保持原样，不输出听写内容。该测试不经过 WindInput 的快捷键分派。

### 单次听写

Windows 的首次识别结果需在停录后 15 秒内稳定。出现核对提示后可以继续修改，整个窗口最多保留 5 分钟。核对时重新按一次 Enter 确认，长按产生的重复按键不会触发确认。写回原应用仅接受单行，拒绝 ASCII 控制字符。独立命令行模式保留多行输出。

```powershell
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$text = & "$out/windows_capture.exe" --auto
if ($LASTEXITCODE -eq 0) { $text }
```

1. 保持测试窗口在前台，编辑框留空。按住右 Alt，看到豆包波形后说话。
2. 说完松开右 Alt。豆包负责停录和上屏，程序观察同一登录会话中豆包进程的 Windows Core Audio 采音状态。未观察到采音周期就不会交付文本。
3. `--auto` 等待停录、按键释放、组字结束及文字稳定后自动退出。`--capture` 等待用户核对并按 Enter。`--check` 只检查服务与音频空闲状态，不弹窗、不启动录音。

成功时退出码为 0，标准输出只含编辑框文字，重定向为 UTF-8，不附加换行。状态消息写入标准错误，调用方不要合并两条流。脚本若只接收一行，可直接使用上面的 PowerShell 示例，多行结果应按完整字节流读取。编辑框内容可能包含手动编辑，请勿输入无关内容。

| 退出码 | 含义 |
|---|---|
| 1 | 参数无效、Esc 或关闭窗口 |
| 2 | COM 初始化失败、未找到豆包服务、音频不可用或已在采音 |
| 3、4 | 豆包配置激活失败或窗口初始化失败 |
| 5、6 | 失焦、超时、目标变化或采音状态不可读 |
| 7、8 | 无法确认停录或文字、录音重启、输出失败或超长 |
| 9 | 回填模式未能绑定原输入框 |

**边界**。实际停止动作由用户松开物理右 Alt 触发。不要依赖程序退出、Esc 或失焦来停止第三方录音。如果波形仍在，请松开按键并通过豆包界面结束。程序每 120 毫秒采样一次，可能漏掉极短的录音。自动模式依据编辑框变化、IME 组字通知和两段 800 毫秒稳定等待判断结果，未收到厂商的最终结果回执。长时间润色或需要人工校正时用 `--capture`。录音开始后失焦、松键后采音持续 10 秒、停录后 15 秒仍无可用文本，或窗口打开超过 5 分钟时均放弃交付。仅 `--insert` 在确认后尝试回填，此模式不向标准输出写入文字。

## 只读 RPC 探针

默认构建是独立的只读 x64 测试程序，不接入 WindInput，也不启动豆包服务。无选项时校验正式安装的 DLL 并解析导出。加 `--query` 时向同一环境中已经运行的豆包服务发出一次状态查询。默认构建不请求录音、不读取识别文本、不提交内容。文末的联网实验需要另外编译。

## 已验证的范围

| 环境 | 实测 |
|---|---|
| WSL2 Ubuntu 24.04 x86_64，Wine 9.0 x64，Xvfb，未启动服务 | DLL 加载及导出检查通过，查询退出码 5，管道错误 2 |
| 同上，在同一前缀启动豆包 1.1.3.7 的 ImeService | 20 个独立探针进程各查询一次，均返回 `voice_state=0x0000` |
| Windows x64，原生豆包 1.1.3.7 服务 | 同样 20 次均返回 `voice_state=0x0000` |

第一阶段 Linux 服务测试使用独立网络命名空间，仅有关闭的回环接口，禁用 Wine 的 PulseAudio、ALSA 和 OSS 驱动。未测试 Windows 安装程序在 Wine 下安装、普通 Linux 桌面或上屏。仅凭零值不能区分空闲、功能未开启或其他内部状态。不要把它当作录音可用标志。

## 编译

在仓库根目录用 x64 MSVC 开发者 PowerShell 编译。运行测试脚本需要 Python 3.9 或更高版本。

```powershell
$out = Join-Path $HOME 'build-cache/voice-probe'
New-Item -ItemType Directory -Force $out | Out-Null
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /MT /O2 "/Fo$out/probe.obj" "/Fe$out/doubao_probe.exe" scripts/voice/doubao_probe.cpp
```

## Linux 优先复现

使用独立的 Wine 前缀和用户自己安装的同版 x64 文件。示例假设已将编译的探针放在前缀的 `drive_c`，并按实际位置调整 `app`。将可执行文件和 DLL 放在 Linux 本地文件系统。WSL 直接从 Windows 挂载盘执行时曾遇到页错误。不要混用 Windows 主机服务与 Wine 前缀。

```bash
export WINEPREFIX="$HOME/tmp/wi-voice-test"
probe="$WINEPREFIX/drive_c/doubao_probe.exe"
app="DoubaoIME/versions/v1.1.3.7"
dll="$WINEPREFIX/drive_c/$app/doubaoime-rpc-new.dll"
wine64 "$probe" "C:/$app/doubaoime-rpc-new.dll"
python3 scripts/voice/check_probe.py "$probe" "$dll" --service absent
```

在断网的测试桌面或虚拟机内进行服务验证。实测使用虚拟 X 显示器，未提供显示器时服务报窗口创建错误并退出。只在测试环境中运行以下命令，保持服务前台运行。

```bash
export WINEDLLOVERRIDES='winepulse.drv,winealsa.drv,wineoss.drv=d'
cd "$WINEPREFIX/drive_c/$app"
wine64 ImeService.exe
```

另一个终端复用相同的前缀、显示器和上述路径变量，在仓库根目录执行查询。若发行版只有 `wine` 命令，把示例中的 `wine64` 换为 `wine`，并给检查脚本传 `--wine wine`。

```bash
wine64 "$probe" "C:/$app/doubaoime-rpc-new.dll" --query
python3 scripts/voice/check_probe.py "$probe" "$dll" --service running
```

## Windows RPC 对照

使用已经运行的同版服务。探针只锁定客户端 DLL 的哈希，不能证明服务端版本，测试前需核实服务进程的安装目录。

```powershell
$dll = Join-Path $env:ProgramFiles 'DoubaoIME/versions/v1.1.3.7/doubaoime-rpc-new.dll'
& "$out/doubao_probe.exe" $dll --query
python scripts/voice/check_probe.py "$out/doubao_probe.exe" $dll --service running
```

两种检查均覆盖未知选项、相对路径、缺失文件、同长度错误文件和正常加载。退出码 1 表示参数错误，2 表示文件打开或校验失败，3 表示加载失败，4 表示导出缺失，5 表示管道不可用，6 表示查询结果超出预期范围。检查脚本为每次调用设置 45 秒上限。探针自身的 300 毫秒等待仅限于管道就绪阶段，禁止从输入线程直接调用。

## 接口依据

- 正式安装的 `doubaoime-rpc-new.dll` SHA-256 为 `97b233b8cf15617b954d6820acb3594cbde9963d8fb4be1be674b4f26093ba95`。导出表证据为 `ev_127245505a439e605a1c4276e7188cb3164832dc233345d6803f807fa46666e6`。安装包解压流中的原始切片哈希不同。
- 同版 `tsf-oime-core.dll` 导入表证据为 `ev_3531d82313cfe400470a1e1f6949a74d9ee19fd224ea6f0c230c257076531c2c`。结合 MSVC 反汇编，引用 `QueryServerVoiceState` 的函数位于 RVA `0x39950`，调用点 `0x399A3` 经 `0xE804D` 跳到 IAT `0x1D9928` 的 `RpcPipe_SimpleMessage`，参数为管道名、`0x3EE`、0、0。调用方按无符号数排除大于 `0xFFFF` 的结果。
- 同版 RPC DLL 中 `RpcPipe_VoiceControlV2` 在 RVA `0x241D0` 跳转到 V1 入口 `0x23DC0`。该函数涉及请求与响应缓冲区，尚未确认消息结构。详见[语音设计](../../docs/design/voice-input.md)。

## 第二阶段 · Wine 专用联网实验

**只在一次性测试环境运行。** 此实验会启动豆包服务、注册同版 TSF、尝试录音并向豆包发送合成语音及客户端联网所需信息。不要使用个人前缀、真实麦克风、日常桌面或个人账号。不要直接运行实验版探针。普通停止和取消消息可能无效，必须通过独立 PID 命名空间回收整个前缀内的进程。

### 编译与准备

在前述开发者 PowerShell 中额外构建两个文件。实验探针使用 Windows 子系统，避免弹出的控制台夺走测试编辑框焦点。

```powershell
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /MT /O2 "/Fo$out/host.obj" "/Fe$out/wine_host.exe" scripts/voice/wine_host.cpp
cl.exe /nologo /utf-8 /std:c++17 /EHsc /W4 /MT /O2 /DWIND_VOICE_WINE_TRIAL "/Fo$out/lab.obj" "/Fe$out/lab.exe" scripts/voice/doubao_probe.cpp /link /SUBSYSTEM:WINDOWS /ENTRY:wmainCRTStartup
```

以下 Python 脚本仅用于独立实验，不随产品安装。日常使用的 [Linux Wine 桥接程序](LINUX.md#wine-桥接环境)由 Rust 实现。

实验机需启用 `zh_CN.UTF-8`，并提供 Python 3.9+、Wine x64、Xvfb、PulseAudio 和 util-linux。准备独立前缀，放置以下文件。不要包含用户数据。

- `drive_c/DoubaoIME/versions/v1.1.3.7/` 放用户同版 x64 安装文件，含 `ImeService.exe`、`tsf-oime-core.dll`、`doubaoime-rpc-new.dll`、依赖 DLL、`files` 和 `Assets`。脚本校验三个关键文件的 SHA-256。
- `drive_c/wine_host.exe` 和 `drive_c/lab.exe` 为上面编译的文件。使用默认关闭全局语音快捷键的配置，确保前缀内没有服务运行。
- 只使用隔离显示器。音频服务必须禁用默认启动脚本和硬件探测。只加载私有 Unix socket、名为 `test_out` 的空输出设备和从其 monitor 重映射的 `synthetic` 音源。脚本检查设备名，不能证明外部音频路由的来源。

示例命令在仓库根目录运行。将 `WINEPREFIX` 指向前述测试前缀，音频服务只用于本轮。测试后关闭音频服务并清理测试前缀和临时目录。

```bash
export LC_ALL=zh_CN.UTF-8
export WINEDLLOVERRIDES='mscoree,mshtml,winemenubuilder.exe,winealsa.drv,wineoss.drv,winedbg.exe=d'
export PULSE_RUNTIME_PATH="$(mktemp -d)"
export PULSE_SERVER="unix:$PULSE_RUNTIME_PATH/native" PULSE_SOURCE=synthetic PULSE_SINK=test_out
pulseaudio -n --daemonize=yes --exit-idle-time=-1 \
  -L "module-native-protocol-unix socket=$PULSE_RUNTIME_PATH/native" \
  -L 'module-null-sink sink_name=test_out rate=16000 channels=1 channel_map=mono' \
  -L 'module-remap-source master=test_out.monitor source_name=synthetic'
xvfb-run -a unshare --user --map-root-user --mount --pid --mount-proc --fork --kill-child \
  python3 scripts/voice/run_trial.py --allow-online-synthetic stop synthetic.wav
```

单独测试取消时把 `stop synthetic.wav` 替换为 `cancel`。取消测试仍会请求启动录音。宿主创建空白文档，等待真实前台窗口、编辑框和 TSF 文档焦点一致，失焦后退出。宿主没有实现 `ITextStoreACP`，不可用来验证真实写入。脚本结束时由 PID 命名空间回收子进程，不能据此推断服务自行停录。

### 结果解释

| 观察位置 | 同版实测 |
|---|---|
| `ImeService.exe` RVA `0x8CF790` | 收到按下 `0x3EF`、松开 `0x3F0`、取消 `0x3F5` |
| `0x83FB3D`、`0x83E72D` | 全局借用输入法时激活返回 `0x80004001`，随后切换超时。[Wine 9.0 源码](https://github.com/wine-mirror/wine/blob/wine-9.0/dlls/msctf/inputprocessor.c#L728-L735) 中该方法返回 `E_NOTIMPL`。中文环境下改由测试宿主调用 [ActivateLanguageProfile](https://learn.microsoft.com/en-us/windows/win32/api/msctf/nf-msctf-itfinputprocessorprofiles-activatelanguageprofile)，可回读配置并确认已加载豆包模块 |
| `0x8D4962`、`0x8D64F6` | 宿主就绪后，断网时进入网络预检拒绝分支，联网时进入预录音分支 |
| `0x902207` | 隔离调试时，流式更新的输入参数匹配合成样本的三个预设片段。探针没有从结果接口取得这些片段 |
| `0x8CF8AC` | 预录音后松开与取消均提前返回，结果为零。不能把传输成功解释为结束录音 |
| RPC DLL RVA `0x221D0` | 旧版 Peek 接受管道名、会话号输出、UTF-8 缓冲区和容量。使用同版 TSF 的容量 `0x40001`。仅检查长度与会话号是否一致，立即清零缓冲区，不输出文本或确认提交 |

本次两种实验均得到 `observed_mask=0x0000 end_rc=0 after=0 pending_bytes=0`，退出码 **10**。退出码 7 表示缺少 Wine 或指定音源，8 表示初始占用或读取失败，9 表示过程中出现错误，10 表示未观察到预期结果。即使为 0 也只代表观测到候选信号，不能证明文本归属、最终上屏或录音设备释放。服务端分支由单独的运行时调试确认，脚本本身不检查服务内存。
