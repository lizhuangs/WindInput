# Deepin 上的豆包语音识别与清风接入

本文记录 Deepin 25、X11、Fcitx5 上独立社区插件的测试。插件的行为不能用于推断官方 Android 客户端的注册要求。

Linux 原生模式使用独立 Rust 听写程序，右 Alt 与上屏由清风管理，见 [Linux 听写说明](../../scripts/voice/LINUX.md#原生模式)。旧「社区豆包桥接」已合并到原生模式，Windows 会话实现独立。

如果要求由 Windows 版豆包 1.1.3.7 负责录音与联网识别，清风已有可选的
[Wine 听写宿主](../../scripts/voice/LINUX.md)。它启动官方 `ImeService.exe` 和
`wine_host.exe`，使用独立前缀。本文的社区方案可以独立于 Wine 运行，音频同样会发送到云端。
两条路径使用的服务端模型和处理策略是否一致，尚无验证结果。

## 独立社区插件的工作方式

- [doubao-ime-linux](https://github.com/royess/doubao-ime-linux/tree/cfb2af9fb191e0c1528975490c91011b2ea2106b)
  提供 Fcitx5 插件、录音和会话管理。其键盘引擎另经本地适配，使用 Wine 11 加载 Windows 1.1.3.7。
- [vinput-registry 的流式适配器](https://github.com/xifan2333/vinput-registry/blob/38e203e328118e5575722d2d4dd74dd736b6c8d8/resources/providers/doubaoime/streaming/entry.py)
  实现语音通信。以下参数来自该修订的源码，属于非官方协议，随服务端变化可能失效。
- `doubao-voice.service` 运行语音协调器。长按右 Alt 约 250 毫秒开始，松开结束。
  右 Alt + 空格切换持续录音，Esc 取消。该插件在其他输入法下也能响应。
- `parec` 从默认输入设备采集 16 kHz、单声道、16 位小端 PCM。
  `bridge/audio.py` 通过 JSONL 将 Base64 编码的 PCM 交给 `scripts/provider.py` 加载的适配器。
  适配器将 PCM 编为每帧 20 毫秒的 Opus，通过 WebSocket 发送二进制 Protobuf 消息。
- 中间转写更新 Fcitx5 预编辑。只有收到匹配的最终分段和结束确认，且原输入框仍有效时才提交。
  切换焦点或取消会清除预览。密码和敏感输入框禁止听写。

## 服务地址与参数

| 用途 | 请求 | 主要参数与结果 |
|---|---|---|
| 设备注册 | POST `https://log.snssdk.com/service/2/device_register/` | 应用与设备描述、临时生成的设备标识，返回设备和安装标识 |
| 应用配置 | POST `https://is.snssdk.com/service/settings/v3/` | 应用版本、设备标识等，返回语音认证配置 |
| 流式识别 | WSS `wss://frontier-audio-ime-ws.doubao.com/ocean/api/v1/ws` | 查询参数 `aid`、`device_id`，协议版本 `v2` |

适配器声明 Android 客户端，应用名 `oime`，包名 `com.bytedance.android.doubaoime`，
应用 ID `401734`，版本 `1.1.2`（`100102018`），渠道 `official`，设备型号 `Pixel 7 Pro`。
清风的 [account.rs](../../wind_input/apps/voice/src/linux/account.rs) 仅在缓存文件不存在时注册设备。
注册响应优先读取字符串 `device_id_str`，缺失时读取数值 `device_id`。随后获取应用配置，
把 `data.settings.asr_config.app_key` 存入本地 `token` 字段。客户端没有校验密钥是否按设备签发或何时到期。
再次启动只校验设备 ID 为正整数、密钥非空。缓存损坏或服务端拒绝识别时，不自动重新注册。
用户无需提供个人火山引擎 API Key。设备标识、凭据、带参数的实际连接地址、音频和转写正文均按私有数据处理。

每次听写生成独立的 `request_id`。客户端发送 `StartTask` 和 `StartSession`，分别处理
`TaskStarted` 和 `SessionStarted`。随后以 `TaskRequest` 发送带时间戳与帧状态的音频，
结束时发送 `FinishSession` 并等待 `SessionFinished`。会话默认参数如下。

| 字段 | 值 |
|---|---|
| `audio_info.format`、`sample_rate`、`channel` | `speech_opus`、`16000`、`1` |
| `enable_punctuation`、`enable_speech_rejection` | `true`、`false` |
| `extra.enable_asr_twopass`、`extra.enable_asr_threepass` | 均为 `true` |
| `extra.app_name`、`extra.input_mode`、`extra.cell_compress_rate` | `com.android.chrome`、`tool`、`8` |
| `extra.did` | 本地设备标识 |

## 清风的社区豆包桥接

落点为 Linux 宿主的按键准入和原输入框回填，复用
[VoiceInput.cpp](../../wind_linux/src/fcitx/VoiceInput.cpp) 与
[VoiceSession.cpp](../../wind_linux/src/core/VoiceSession.cpp)。录音、网络和凭据读写放进独立进程，
避免阻塞按键线程。清风负责快捷键、敏感输入框检查、焦点校验、取消与唯一一次上屏。

1. [Rust 单次听写程序](../../wind_input/apps/voice/src/linux/mod.rs)用 `parec` 采集默认音源，
   独立完成 Opus 编码、设备注册、TLS 连接、Protobuf 编解码及最终文本校验。每用户凭据存于
   `${XDG_STATE_HOME:-$HOME/.local/state}/WindInput/voice/account.json`，权限为 0600。
   遇到服务发现失败且尚未收到转写时，最多重连两次，
   使用相同设备凭据重发本次内存中的音频。已有文字、用户取消或其他错误均停止重试。
2. 录音准备好后向标准输出写入 `ready\n` 并刷新。收到 `stop\n` 后结束采集并等待最终确认，
   写入 `final ` 加 UTF-8 正文，成功退出。正文上限为 65536 字节。取消、超时、断线或管道关闭时丢弃结果。
3. 插件仅在原生宿主的子进程环境设置 `WIND_VOICE_PREVIEW=1`。此时 `ready` 之后可以发送
   `partial <完整草稿>\n`，每帧正文最多 65536 字节。支持内嵌预编辑的客户端用最新草稿替换上次预览，
   标记 `DontCommit`。取消、失焦或输入框变为敏感状态时清除预览。最终稿仍只提交一次。
   没有这个环境变量时宿主只写 `ready` 和 `final`，兼容旧版插件。
4. 切换前关闭社区插件的右 Alt 快捷键，避免两个插件争用同一按键。回退时先关闭清风听写，再恢复社区快捷键。
   原生模式也会上传音频，启用前应明确告知数据去向。

## 连续长句

同一段号的结果一般是修订稿。连续说话时，服务也可能在段号不变的情况下把起点移到前一段末尾附近，
前面只返回临时稿，最后只确认尾段。若只收确认稿，整段开头就会丢失。
宿主按段号排序，同一时间窗替换草稿。新起点比旧起点晚超过 1 秒、距离旧终点不早于 1 秒且
文本未累积返回时，保留前窗草稿并继续修订尾段。只有各段均收到确认且会话正常结束才提交。
时间边界是按实测协议做的判断，切窗附近仍可能断句不准。回归测试见
[`keeps_previous_window_until_the_tail_is_confirmed`](../../wind_input/apps/voice/src/linux/protocol_tests.rs)。

## 验证范围

独立社区插件和清风的社区豆包桥接分别在清风激活的 Fcitx5 测试输入框中通过右 Alt 事件与虚拟音源验证。
关闭独立语音服务和它的快捷键后，清风的社区豆包桥接将合成中文语音正确提交一次，并验证了服务发现失败后的重连。
实体耳机麦克风已通过社区宿主联网识别。隔离 Fcitx5 测试用连续约 39 秒的合成中文验证了录音时预览、
松键后保留首尾并只提交一次。Windows 官方模型一致性尚未验证，社区桥接未接入官方智能整理。
