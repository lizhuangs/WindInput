# 贡献指南

感谢您对清风输入法 (WindInput) 项目的关注！我们欢迎所有形式的贡献，包括 Bug 报告、功能建议和代码提交。

## 签署 CLA（必须）

**所有贡献者在首次提交 Pull Request 前必须签署贡献者许可协议 (CLA)。**

这是为了确保项目的许可证管理和知识产权的一致性。流程如下：

1. 提交您的 Pull Request
2. CLA Assistant 机器人会自动在 PR 中发起签署请求
3. 在 PR 评论中回复：`I have read the CLA Document and I hereby sign the CLA`
4. 签署完成后，CLA 检查将自动通过

未签署 CLA 的 PR 将无法合并。完整协议内容请参阅 [CLA.md](CLA.md)。

## Bug 报告

请通过 [GitHub Issues](../../issues) 的 **Bug 反馈** 模板提交，并尽量包含以下信息：

- 操作系统与版本（如 Windows 11 24H2，或 macOS 15）
- 出现问题的应用程序名称
- 重现步骤、预期行为与实际行为
- 相关日志文件
  - Windows 安装版：`%LOCALAPPDATA%\WindInput\logs\`
  - Windows 便携版：`<程序目录>\localdata\logs\`
  - macOS：`~/Library/Application Support/WindInput/logs/`

## Issue 状态

issue 的处理进度用标签表示，同一时间只会有一个状态标签（不挂状态即尚未处理）：

| 标签 | 含义 |
|------|------|
| `状态: 待反馈` | 需要提交者补充信息或验证修复 |
| `状态: 无法重现` | 按现有描述无法复现，需要提交者补充环境信息 |
| `状态: 已确认` | 问题已确认，待修复 |
| `状态: 已计划` | 会做：含开发中、已修复待发布与远期计划 |
| `状态: 暂无计划` | 方向认可，但近期不安排，保留开启留档 |

维护者回复后 14 天没有收到提交者回应，会打上 `即将关闭` 并提醒；再过 7 天仍无回应则自动关闭。
提交者回复即撤掉提醒，被自动关闭的 issue 也会重新打开。`已确认`、`已计划`、`暂无计划` 不参与自动关闭。

## 功能建议

欢迎通过 [GitHub Issues](../../issues) 的 **功能建议** 模板提交。请描述您希望实现的功能、使用场景，如有参考实现请提供链接。

## 代码贡献

### 开发环境

通用要求：

- Rust stable 工具链（rustup 安装，含 `rustfmt` 与 `clippy` 组件）

Windows 额外需要：

- Visual Studio 2022（安装时勾选「使用 C++ 的桌面开发」组件，用于 MSVC 与 CMake）
- PowerShell 7+

macOS 额外需要：

- macOS 12+ 与 Xcode 15+（Swift 5.9 工具链）

### 跨仓开发

[WindInput](https://github.com/lizhuangs/WindInput) 运行输入法核心服务，
[wind-setting](https://github.com/lizhuangs/wind-setting) 提供图形设置界面。
只改引擎或词库时可以单独构建核心。增加语音模式、快捷键等用户选项时，要同时检查核心配置和设置界面。
两个仓库通过 JSON-RPC 通信，设置程序还在编译时按相对路径引用核心的 Rust crate。

#### 在新电脑上准备源码

安装 Git，在目标父目录打开 Bash（Windows 用 Git Bash）。下面的命令先检出主仓，
再调用仓库里的[克隆脚本](scripts/clone-workspace.sh)补齐设置程序。

```bash
git clone -b main https://github.com/lizhuangs/WindInput.git WindInput && bash WindInput/scripts/clone-workspace.sh
```

已有主仓时，在 `WindInput` 根目录运行 `bash scripts/clone-workspace.sh` 即可。
也可以给脚本传入另一个目标父目录，例如 `bash scripts/clone-workspace.sh "../work space"`。
保持以下目录名称和层级，Linux 文件名区分大小写。

```text
workspace/
├── WindInput/
│   └── wind_input/
└── wind-setting/
    └── Cargo.toml
```

脚本只克隆缺失的仓库，默认检出 `main`。已有仓库会保留当前分支和本地修改。
如果同名路径被其他文件或仓库占用，脚本会停止。可换一个空的父目录重试。

#### 换电脑和同步更新

两个仓库各自保存提交。在原电脑上分别检查、提交并推送改动。在另一台电脑上，
先确认两个工作区没有未保存的修改，再从上述父目录执行以下命令。

```bash
git -C WindInput status -sb
git -C wind-setting status -sb
git -C WindInput switch main && git -C WindInput pull --ff-only origin main
git -C wind-setting switch main && git -C wind-setting pull --ff-only origin main
```

旧检出若只有 `voice-settings` 分支，先执行
`git -C wind-setting fetch origin main:refs/remotes/origin/main`，再执行上面的切换命令。
两个 `origin` 应分别指向 `lizhuangs/WindInput` 和 `lizhuangs/wind-setting`。
若快进失败，先检查分叉的提交，保留本地工作。

#### 联调与打包

在 `WindInput/wind_input` 下运行 `cargo test -p wind-rpc --test wind_setting_assets`，
核对设置清单、能力快照和模拟配置。缺少设置仓库时该测试会跳过，运行前先确认目录布局。
Windows 和 macOS 开发脚本的 `m3` 命令可单独构建设置程序。

GitHub Actions 发布构建默认读取 `lizhuangs/wind-setting` 的默认分支 `main`。
Linux 工作流还支持用 `setting_ref` 指定分支或标签。Nix 按 `flake.lock` 固定版本，
更新设置仓库后在主仓根目录执行 `nix flake update wind-setting`，核对并提交锁文件。

### 构建

| 平台 | 命令 | 说明 |
|------|------|------|
| Windows | `.\scripts\dev.ps1` | 交互式菜单；`.\scripts\dev.ps1 1` 为 Release 全构建 |
| Windows | `.\scripts\dev.ps1 ci` | fmt 检查 + clippy + 全部测试（提 PR 前请运行） |
| macOS | `scripts/mac/dev.sh` | macOS 构建/调试菜单 |
| Linux | `scripts/dev.sh` | 交叉编译 Windows 产物（cargo-xwin） |

构建脚本会自动下载第三方词库数据（缓存于 `.cache/`）并生成完整数据目录。

> Windows 便携启动器（[wind-portable](https://github.com/huanfeng/wind-portable)）与安装器
> （[wind-installer](https://github.com/huanfeng/wind-installer)）是独立仓库，按打包需求另行检出。

### Git Hooks（首次克隆后建议激活）

仓库自带 `.githooks/pre-commit`（提交前自动跑 `cargo fmt --check`，避免
未格式化代码被提交后才在 CI 里暴露），默认不生效，需一次性激活：

```
.\scripts\dev.ps1 hooks    # Windows
scripts/dev.sh hooks       # Linux/macOS
```

（等价于 `git config core.hooksPath .githooks`，仅影响本地 clone，不会随仓库自动传播。）

### 提交规范

本项目使用 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/) 规范：

```
<类型>(<范围>): <描述>

[可选的正文]
```

类型包括：

| 类型 | 说明 |
|------|------|
| `feat` | 新功能 |
| `fix` | Bug 修复 |
| `docs` | 文档变更 |
| `refactor` | 代码重构（不改变行为） |
| `perf` | 性能优化 |
| `test` | 测试相关 |
| `chore` | 构建/工具变更 |
| `style` | 格式化（如 `cargo fmt`） |

范围示例：`engine`、`coordinator`、`dict`、`config`、`ui`、`theme`、`rpc`、`tsf`、`macos`、`build`

### 代码风格

- **Rust**: 必须使用 `cargo fmt` 格式化（CI 会检查）；逻辑修改与 fmt 修改分开提交
- **C++**: 遵循项目现有代码风格（参考 `wind_tsf/src/`）
- **Swift**: 遵循项目 macOS 端现有风格（参考 `wind_macos/Sources/`）

### Pull Request 流程

1. Fork 本仓库并从 `main` 分支创建您的分支
2. 完成修改后运行 `.\scripts\dev.ps1 ci`（Windows）确保 fmt 检查、clippy 与测试通过
3. 修改了某 crate 的对外接口/导出常量/文件结构时，同步更新对应的 `AGENTS.md`
4. 按 PR 模板填写变更说明、测试情况与检查清单
5. 提交 PR 并等待 CLA 检查和代码审查
6. 根据审查意见修改后，PR 将被合并

## 项目结构

| 目录 | 说明 |
|------|------|
| `wind_input/` | Rust 核心服务（cargo workspace，18 个 crate） |
| `wind_tsf/` | Windows TSF 接口层（C++/CMake） |
| `wind_macos/` | macOS IMKit 输入法客户端（Swift/SwiftPM） |
| `data/` | 入库的方案、码表、主题等数据源文件 |
| `scripts/` | 构建与部署脚本 |
| `docs/` | 设计文档 |

各 crate 的职责索引与协作约定见根目录 [AGENTS.md](AGENTS.md)。

## 许可证

本项目采用 [GPL-3.0-or-later](LICENSE) 许可证。提交贡献即表示您同意按照 [CLA](CLA.md) 的条款授权您的贡献。词库相关的第三方资源许可证请参阅 [NOTICE.md](NOTICE.md)。

此外，若您将本项目分支后公开发布，请更换项目名称与 logo 并注明为非官方分支。
该项不影响您对代码的任何权利，详见 [项目名称与标识使用约定](BRANDING.md)。
