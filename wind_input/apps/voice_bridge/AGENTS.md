# wind_input_voice_bridge

Linux 上的 Wine 听写进程，随可选的 `wine_host.exe` 安装。构建与复测见 [Linux 听写说明](../../../scripts/voice/LINUX.md)。独立原生程序在相邻的 `apps/voice`。
- 默认单次运行。`--standby` 可复用私有桌面和宿主，每轮发出 `armed` 后必须等到显式 `start` 才能触发采音。待机时不得录音。

- `src/linux/mod.rs` 管理隔离环境和前缀锁。`prefix.rs` 只初始化新前缀，校验通过且注册表落盘后才创建标记。
- `display.rs` 只在本次创建的 Xvfb 上操作。禁止对用户显示器或桌面剪贴板回退。
- `capture.rs` 与 `wind_linux/src/core/VoiceSession.cpp` 共用标准输入输出协议。收到停止请求并确认采音结束后才返回最终文字。取消、超时、管道断开和异常退出均放弃上屏。
- `process.rs` 负责子进程、超时和控制消息。不要把音频、识别文本或客户端输出写入日志。
- 在 `wind_input/` 运行 `cargo test --locked -p wind_input_voice_bridge`。Linux 有 Xvfb 和 xauth 时追加 `-- --include-ignored`，使用模拟服务和音源。联网用例需显式授权。
