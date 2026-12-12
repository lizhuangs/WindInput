# WindInput 语音输入设计（Linux 优先）

状态为接口验证中。[Windows 原生听写宿主](../../scripts/voice/README.md) 已跑通真实按键启动、松键停录、文本返回和确认后写入原生编辑框。Linux 隔离测试宿主已触发录音并观察到合成语音的流式识别，停止、取消和最终文本交付尚未通过。WindInput 核心尚未启用语音后端。Linux 端到端验收目标是在 Fcitx5 输入框中，按一次快捷键说话，再按一次结束，原输入框只收到一次最终文本。百度 6.2.1.16 留作独立研究项。

## 1. 接口证据与边界

下表仅对应指定 Windows 安装包的静态分析。豆包包内的 Inno Setup 数据流从文件偏移 970240 的 `zlb` 标记开始，按 LZMA1 解压后根据 PE 头和目录定位下表切片。偏移相对解压流起点。切片用于读表，未还原安装器的全部变换，不能用作运行文件。百度从 NSIS 直接提取。

| 对象 | 已观察事实 | REA Evidence |
|---|---|---|
| 豆包偏移 94755966，`doubaoime-rpc-new.dll` | x64，98 项导出，含下表接口，未见名称明确表示输入 PCM 音频的导出 | `ev_6f1cf08e7a1862d0a8798b658cf8bc188bfd21aaa43ed7cd787bb0ef1915444d` |
| 豆包偏移 110155294，含 `tsf-oime-core.pdb` | 从上述 DLL 导入 Peek、Ack、Complete 等语音结果函数 | `ev_c2605cd54abcaa872329547f19b978839081d3d5da98af51e973cc711aaae8d4` |
| 豆包偏移 37959526，含 `ImeService.pdb` | 导入同一 RPC DLL。未从导入表确认 V2 控制函数的实际调用 | `ev_e5f316fefd6add5da62e94baf651b8a47cf44e459123d23e3d63bdb7606664c5` |
| 百度 `BDSpeechLogicDll.dll` | x86，仅导出 `CreateBaseService` 和 `ReleaseBaseService`。另有 `BDSpeechInput.exe` 与 `BDSpeechInputUI.dll` | `ev_6dd4b02a79c58e8ebd6f1cd3b7cce036861efdacce744efbacd02073a5eab8aa`（导出表） |

安装包 SHA-256

- `DoubaoIME_Installer_1.1.3.7_release.exe` 为 `8307995a62d957f4231e0982438e90d371d0874d6b6988fe28bdb20bdb9a909a`
- `BaiduPinyinSetup_6.2.1.16.exe` 为 `c30314856041255ea6d60edd778d09b67e5c4d915cf27b3436861db9db6b9a19`

| 豆包导出名 | 待验证的用途 |
|---|---|
| `RpcPipe_SimpleMessage` | `0x3EE` 查询、`0x3EF` 按下、`0x3F0` 松开、`0x3F5` 取消。当前录音会话中后三者的返回码均不足以确认动作生效 |
| `RpcPipe_VoiceControlV2`、`RpcPipe_VoiceControlV1` | 控制会话，核实启动、停止、取消分别由哪一端发起，以及是否必须提供 TSF 编辑上下文 |
| `RpcPipe_PeekVoiceCommitExUtf8`、`RpcPipe_PeekVoiceCommitUtf8` | 领取待提交文本，核实会话号、长度单位、缓冲区所有权和重复读取语义 |
| `RpcPipe_CompleteVoiceCommitEx`、`RpcPipe_AckVoiceCommit`、`RpcPipe_AckVoiceCommitAnnounce` | 区分通知确认与提交结果，按实测协议选择，禁止猜测调用顺序或全调一遍 |
| `RpcPipe_VoiceCleanupV2`、`RpcPipe_VoiceCleanupV1` | 核实取消、超时、未提交结果的回收行为 |

补充字符串观察来自上述切片，独立于 REA 导入导出表。服务中有 `slot_PeekVoiceCommit`、`slot_AckVoiceCommit keep pending` 和音频 WebSocket 地址。TSF 中有 `VoiceControl target rejected: invalid edit session.` 和外部编辑拒绝提示。由此推测豆包会校验编辑目标，并可能保留未确认结果。不能据地址推断存在可独立调用的 Linux 云接口。

## 2. Linux 首轮可行性验证

在 WSL2 Ubuntu 24.04、Wine 9.0 x64、Xvfb 下，同版服务能在断网、关闭 Wine 音频驱动、没有豆包 TSF 编辑宿主的环境中响应查询。Linux 与 Windows 各 20 次查询均返回 `0x0000`。联网后即使已出现流式识别，查询也可能始终返回零。能力探测不得以查询成功、状态为零或 RPC 返回零判定可用。

### 第二阶段结论

| 实验 | 观察 | 设计影响 |
|---|---|---|
| 无 TSF 编辑宿主，默认配置 | 启动进入全局语音引导 | 仅加载 RPC DLL 无法完成验证 |
| 启用全局语音，打开空白编辑器 | 豆包尝试临时切换输入法，`ActivateProfile` 返回 `E_NOTIMPL`，等待后超时 | 停止依赖 Wine 自动切换 |
| 中文环境中注册同版 TSF，使用 `ActivateLanguageProfile`，关联空白文档并取得焦点 | 断网时进入网络预检，联网时进入录音及流式更新 | 保留专用测试宿主，尚未验证普通 Linux 桌面与真实应用焦点共存 |
| 独立 PulseAudio，只输入合成普通话 | 观察到更新包含“你好”“星期三”“语音输入”三个预设片段 | 确认识别发生，未证明探针能领取文本 |
| 录音后的松开或取消 | 服务提前返回，旧版 Peek 未获得待交付文本 | 禁止据此确认停录或发送成功回执。每轮销毁实验进程空间 |

下一步首先对照原 TSF 客户端在活跃会话中的控制与通知顺序，核实 `VoiceControlV2`、`PeekVoiceCommitExUtf8` 和 `CompleteVoiceCommitEx` 的关联标识、结果归属、失败回执与停止确认。无法用接口可靠结束会话时不接入 Fcitx5。调试时看到的中间文本不能用作生产输入源。

### 剩余验收

1. 在隔离测试环境用正常安装的同版豆包与可编辑测试框，观察原客户端一次开始、停止、取消和提交。对照调用方和被调方确认 ABI、结构大小、会话来源、结果有效期及确认语义。记录事件顺序与长度，不记录文本和音频。没有原型证据时不直接调用 DLL。
2. 在 Linux 独立 Wine 前缀内运行用户安装的豆包及 x64 辅助进程，先验证服务、麦克风、正常授权和 RPC 初始化。关闭原客户端全局快捷键，确保 WindInput 保持焦点。只允许已验证版本，加载用户安装目录中的原组件，不分发安装包内文件。
3. 对照独立 RPC 与专用 TSF 宿主两条路径，验证开始、停止、取回最终文本并结束会话。必须证明豆包不会自行向前台窗口写字或覆盖剪贴板，取消后录音指示消失。先用测试音源，实际联网与录音前提示数据去向并征得同意。
4. 若原生可用而 Wine 失败，记录首个失败阶段。若要求真实 TSF 上下文、抢焦点或不能可靠停止，关闭该后端。可另行评估厂商授权的 Linux SDK 或流式服务，需单独确认接口和成本，不能算作豆包输入法接口验收通过。百度也需独立通过同样的验证。

## 3. 进程与协议

```text
Fcitx5 addon ↔ wind-bridge ↔ wind-coordinator ↔ 语音宿主 ↔ Wine x64 辅助进程 ↔ 豆包 RPC
Windows TSF ↔ wind-bridge ↔ wind-coordinator ↔ 语音宿主 ↔ 原生 x64 辅助进程 ↔ 豆包 RPC
```

- 建议新增 `wind-voice` 纯状态机与 `apps/voice` 桌面宿主，沿用 `wind-supervise` 监护。平台依赖留在宿主。按键线程只读已编译配置和能力快照、投递有界消息。启动、版本探测、读盘、RPC 等待都在后台。首次启用时预检，未就绪不拦键。
- 辅助进程用继承的标准输入输出传递长度前缀帧，单帧上限建议 64 KiB。先协商版本与能力，再交换 `Start / Stop / Cancel / Settle` 和 `Started / Partial / Final / Error / Closed`。这些是 WindInput 自定义消息。仅在验证豆包负责采音后启用此路径，Linux 不再重复录音。
- 每次启动生成独立的随机会话 ID，辅助进程维护到厂商会话号的映射。每条消息携带 ID、递增序号，进程重启后旧 ID 全部失效。最多一个活跃会话。部分文本只覆盖预览，未验证支持时只显示录音状态。最终文本只接受一次，拒绝空串、非法 UTF-8、内嵌 NUL 和超限帧，不截断提交。

## 4. 按键、焦点与提交

默认关闭，建议新增可清空的 `keys.voice_input`，由用户绑定。按 [功能落点指引](../architecture/feature-placement-guide.md) 在 P0 检查能力和上下文，P2 增加 `ModeKind::Voice`。有组合、候选或其他独占模式时不启动。不接词典与候选排序。忽略按键自动重复。

| 状态 | 事件及动作 |
|---|---|
| 空闲 | 快捷键启动并绑定原输入目标，进入启动中。密码、敏感或无法判断的上下文拒绝启动 |
| 启动中 | 收到 Started 才显示录音中，再按一次则取消。建议 5 秒超时 |
| 录音中 | 再按快捷键停止并等待结果，建议最长 60 秒。若支持自动断句，区分句段与整次终态 |
| 等待结果 | 建议 8 秒超时。仅整次 Final 进入待提交，超时取消，丢弃迟到结果 |
| 待提交 | 原前端复核目标并至多写入一次。成功、拒绝、结果未知分别结算，回执超时禁止重发文字 |

所有未写入状态下，Esc、失焦、选区变化、切换方案、锁屏、断连都先在前端撤销提交资格，再异步取消。普通打字同样取消并让原键继续正常分派。取消无回执时标为不可用，提示检查豆包录音状态，不能将退出辅助进程视为麦克风已关闭。

### Linux

`wind_linux/src/fcitx/WindEngine.cpp` 的普通 push 在主循环中取当前 `focusedIC()`。`wind-bridge/src/push_unix.rs` 的连接 token 与输入上下文标识不同，不能走普通文本广播或单连接兜底。

1. 启动时由 addon 保存会话 ID、原 IC 的弱引用、焦点代次、可观测的编辑代次和连接代次。每次失焦递增代次，即使切回同一个 IC 也作废。敏感位检查覆盖 `PasswordOrSensitive`。
2. 核心只推送无文本的就绪通知。由原请求连接凭会话 ID 领取结果，服务端验证连接归属，后台领取后调度回 Fcitx 主循环。写入前再次检查全部代次、当前 IC、敏感位和组合状态。无法可靠观察光标变化时要求用户确认后再写入。
3. 复用 `wind_linux/src/core/ResponseRouter.cpp` 的 `commitString` 路径。先将会话标为已消费，再调用宿主。区分已交给框架与应用已持久写入，按供应方能接受的语义结算。禁止用剪贴板或模拟粘贴补偿。

### Windows

已实现的 `scripts/voice/windows_capture.cpp` 使用独立前台 RichEdit 和进程级 TSF 激活。测试中模拟按键未观察到采音；实际按住右 Alt 后检测到豆包进程开始采音，松键后检测到采音结束，专用编辑框收到带标点的识别文本。自动模式经标准输出交付一次，退出后复查采音空闲。此路径不使用旧 RPC 停止或领取文本，也没有验证能在后台控制录音。状态机及乱序、超时和二次录音测试见同目录 `windows_session.h` 和 `windows_session_tests.cpp`。

**可选的原生编辑框回填**。通过 `keys.key_actions` 的 `command:proc.run` 启动 GUI 版宿主，参数为 `--insert`。宿主展示窗口前绑定原生编辑框，允许焦点移入听写窗口。确认前窗口失焦即放弃。按 Enter 后恢复原窗口，等待原编辑框获得焦点，复核身份、可写性、长度、空选区和光标位置。用 `EM_REPLACESEL` 定向写入一次，检查长度与光标增量，不重试。此路径不会经过 WindInput 的词频、上屏历史或统计。测试框启动宿主的真实听写已验证原光标插入和另一框不变。快捷键分派未做实机联调。

**正式 TSF 接入仍需解决的边界**。快捷键分派到进程启动之间的焦点变化、应用复用同一控件更换文档、检查和跨进程写入之间的竞态均无法仅凭窗口句柄排除。后续用 `push_to_token` 定向通知原 TSF 客户端。在 `wind_tsf/src/TextService.cpp` 与实际编辑会话之间保留会话 ID、文档上下文及代次，最终写入前复核。即使同一进程内切换输入框也要取消。未满足就绪条件时 `OnTestKeyDown` 透传。禁止失败后改投当前窗口。

### 统一收尾与隐私

在 `session_exit.rs` 增加 `ActionOrigin::Voice`，复用 `finish_session_action` 的收尾规则，分离投递与回执，避免普通 push 二次发送。建议保留原标点和空格，换行只改写一次，打断造词滑窗。默认不进词频、联想、重复上屏历史或扩展文本事件。拒绝或结果未知不记成功。部分文本不得进入任何提交路径。

首次启用说明豆包可能联网处理音频，WindInput 不主动提供周边文本、词库或剪贴板。第三方自身的数据处理范围需单独核实。日志只含阶段、耗时和错误分类，不保存音频、转写、凭据或厂商原始错误。禁止失败时自动切换到百度或重传录音。

## 5. 验收顺序

1. **接口可行性**。Linux 连续完成 20 次开始、停止、取文、结算，并覆盖取消、拒绝授权、无麦克风、断网。确认录音可以终止，无双写、抢焦点和残留结果。失败则保留禁用状态。
2. **模拟后端**。用假时钟和可乱序的假服务覆盖启动中取消、重复 Final、旧连接迟到、回执丢失、超长帧和崩溃。每个会话最多一次宿主写入，取消后零写入。状态机覆盖率目标至少 80%。
3. **Linux 集成**。在 X11、Wayland 分别测试 GTK、Qt 和浏览器，覆盖 A→B、A→B→A、同窗口换框、密码框、选区变化、普通打字和 Fcitx 重启。记录停止至提交的 P50/P95。未启用时不拉起 Wine，基础包不强依赖 Wine。
4. **Windows 集成**。在原生 MSVC 构建上复跑同组场景，增加 TSF 编辑被拒、异步授权后失焦和两套输入法快捷键冲突。两个平台都需验证关闭功能后键盘输入保持原行为。
