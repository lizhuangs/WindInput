# 豆包输入法语音状态探针

独立的 x64 测试程序，不接入 WindInput，也不启动豆包服务。无选项时校验正式安装的 DLL 并解析导出。加 `--query` 时向同一环境中已经运行的豆包服务发出一次状态查询。探针不请求开始录音、不读取识别文本、不提交内容。

## 已验证的范围

| 环境 | 实测 |
|---|---|
| WSL2 Ubuntu 24.04 x86_64，Wine 9.0 x64，Xvfb，未启动服务 | DLL 加载及导出检查通过，查询退出码 5，管道错误 2 |
| 同上，在同一前缀启动豆包 1.1.3.7 的 ImeService | 20 个独立探针进程各查询一次，均返回 `voice_state=0x0000` |
| Windows x64，原生豆包 1.1.3.7 服务 | 同样 20 次均返回 `voice_state=0x0000` |

Linux 服务测试使用独立网络命名空间，仅有关闭的回环接口，禁用 Wine 的 PulseAudio、ALSA 和 OSS 驱动。未测试 Windows 安装程序在 Wine 下安装、普通 Linux 桌面、录音、联网识别或上屏。仅凭零值不能区分空闲、功能未开启或其他内部状态。不要把它当作录音可用标志。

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

## Windows 对照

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
- 同版 RPC DLL 中 `RpcPipe_VoiceControlV2` 在 RVA `0x241D0` 跳转到 V1 入口 `0x23DC0`。该函数涉及请求与响应缓冲区，尚未确认消息结构。下一步对照真实编辑宿主的启动和取消路径，查明录音由哪一端发起、是否依赖焦点及如何可靠取消。详见[语音设计](../../docs/design/voice-input.md)。
