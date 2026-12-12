# 语音输入开发与验证记录

配套[方案](voice-input.md)与[构建步骤](../../scripts/voice/README.md)。测试基线为 WindInput 0.137.0-beta.1、豆包输入法 1.1.3.7 x64。记录仅含程序状态和合成测试结果。未分发豆包文件、用户配置或录音。

## Windows

- 正式版和开发版分开安装。保留正式版、豆包及原有语言列表。在独立的 WindInputDev 目录放置服务、系统数据、设置程序、两个架构的开发版 TSF 与 x64 听写宿主。没有复制个人词库或替换默认输入法。开发版的两个 TSF 均注册到各自位数的系统 IME 目录，注册表使用独立安装根目录。复查语言列表含三个配置，两个清风服务可以同时运行。
- 本机 Visual Studio 版本与开发脚本指定的生成器不同，使用已安装的 Visual Studio 18 单独配置 CMake。Rust 1.94 编译现有 `handle_temp.rs` 的 `if let` 匹配守卫失败，错误为 E0658。首次试装使用同版本正式版的核心程序副本加 `_dev` 文件名，变体按文件名分流。另装最小 Rust 1.96 工具链，保留默认工具链，独立语法检查通过。
- 开发版的 `[keys.key_actions]` 绑定 `ctrl+shift+f8`。操作顺序为切到清风开发版、点空白编辑位置、按快捷键、在独立听写框内长按右 Alt、松开停录、核对后按 Enter 确认。Esc 放弃。要关闭请删除该自定义绑定。宿主路径必须匹配注册的安装目录。启动听写需要本机豆包服务，豆包会使用其所选的音频设备与网络连接。
- 原文档回填依赖 TSF 可写编辑会话。RichEdit 测试覆盖固定文本与此前手动听写的插入位置。开发版快捷键经真实宿主的测试另计。使用独立浏览器配置和本地空白页，限定测试窗口和固定文字。关屏程序占据前台时，系统激活和 Orca 恢复窗口均失败。测试在发送按键前退出，不打断关屏、不对其它窗口发送输入。不得将此轮记为 Edge、Chrome、记事本等应用通过。

## Linux

- 默认 WSL 发行版缺少 VHDX，改用可启动的 Ubuntu 24.04 发行版。过期的 apt 包索引产生 404，刷新独立索引后将依赖解包到构建缓存。挂载 overlay 失败，改为在用户、挂载、PID 命名空间中绑定私有依赖。原有 15 项 CTest 通过，Fcitx5 模块可链接。可选 Wayland 面板缺少依赖时跳过。WSL 报告的无效 Windows PATH 条目与编译无关。
- 合成测试仅在 Xvfb 和独立 PulseAudio 上运行，音源为从空输出 monitor 重映射的 synthetic，禁用 Wine 的 ALSA、OSS 回退。Wine 9 初始化受自定义 TMPDIR 影响，取消该变量后恢复。手动解包缺少安装触发器生成的 zlib1.dll，补齐同包的 x64 文件并运行 wineboot 后才能完成前缀初始化。
- 中文语言配置可通过 ActivateLanguageProfile 激活。旧 RPC 实验中，开始、停止的返回码均为 0，状态掩码和待取字节数均为 0。不能用这些值确认停录或提交。测试命名空间退出时回收全部进程。
- X11 收到了右 Alt 的两个方向。[Wine 9 的按键管理器](https://github.com/wine-mirror/wine/blob/wine-9.0/dlls/msctf/threadmgr.c#L735-L764) 没有完成投递。[编辑会话要求文本存储](https://github.com/wine-mirror/wine/blob/wine-9.0/dlls/msctf/context.c#L192-L235)。实验宿主补充 ITextStoreACP，直接查询 ITfKeyEventSink 返回 E_NOINTERFACE，改由 ITfKeystrokeMgr 的 AdviseKeyEventSink 接收注册。按下后出现豆包小窗，Xvfb 中焦点随之转移。后续验证须区分启动、松键、收到完整文字和服务退场。
