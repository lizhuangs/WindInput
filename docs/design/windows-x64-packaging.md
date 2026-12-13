# Windows x64 本地打包记录（0.137.0-beta.2）

2026-12-13 在 Windows 上用原生 MSVC 构建清风输入法，生成未签名的
`dist/WindInput-Setup-0.137.0-beta.2.exe`。本次只做本地打包和静态验包，未安装、未发布、未推送更新。
同版本有两份安装包。请用文末的 SHA-256 识别包含 `wind_voice.exe` 的重打包版本。

## beta.2 听写组件漏包与修复

首包有 103 个文件，SHA-256 为 `6726960907F47CFD5EEB9F51D9DC02BC34384B7105D4061ED8CAA6714AE71BC5`。
当时只有 x64 dev 构建启用了听写宿主，release 安装目录缺少 `wind_voice.exe`。
启用语音输入后，核心在加载配置时检查主程序同目录的宿主文件。文件缺失时会移除
`voice_input` 快捷键绑定，见 `wind_input/crates/wind-coordinator/src/config_bundle.rs`。

重打包使用基于 `32311abc` 的工作区，包含尚未提交的打包脚本和 TSF 版本资源修复。
现在 x64 release 和 dev 均在 x64 构建阶段启用 `WIND_TSF_VOICE`，两份 TSF DLL 共用一个
x64 听写宿主。此规则不适用于 ARM64 包。

本次保留原有 beta.2 核心、设置程序、便携启动器和词库。临时设置版本后先运行
`.\scripts\dev.ps1 m1`，再执行下文的发布数据和宿主检查，最后用 `.\scripts\dev.ps1 8s`
重新封包。无需从安装目录复制程序，也无需重新运行 `gd`。若目录已有同名旧包，须等打包命令成功退出后再验包。

## 构建输入

从 WindInput 根目录打开独立的 PowerShell 7 会话。下表记录本次使用的源码，重建时先核对各仓的
`git status --short` 和 `git rev-parse --short HEAD`。外部词库按下载时的上游内容生成，重新构建的哈希可能不同。

| 相对目录 | 提交 | 用途 |
|---|---|---|
| `.` | `ec3a8701` | 核心、TSF、数据和构建脚本 |
| `../wind-setting` | `7f2bbef` | 设置程序，使用本地 `voice-settings` 分支 |
| `../wind-installer` | `b81179b` | 安装器、卸载器和打包工具 |
| `../wind-portable` | `2f0d97c` | 便携启动器 |

本次已有前两个仓库，另两个从项目 CI 使用的公开仓库取得。以下命令只在相应目录缺失时执行。

```powershell
git clone https://github.com/huanfeng/wind-installer.git ../wind-installer
git clone https://github.com/huanfeng/wind-portable.git ../wind-portable
```

## 版本和工具链

1. 先检查 `git diff HEAD -- docs/VERSION` 并记下原值。本次临时把 `docs/VERSION` 从
   `0.137.0-beta.1` 改为 `0.137.0-beta.2`，保留到验包结束。无需改各仓的 `Cargo.toml`。
2. 准备 Rust 的 `x86_64-pc-windows-msvc` 工具链、Visual Studio C++ x64/x86 工具、Windows SDK 和 Python 3。
   默认 Rust 1.94 编译 `apps/sync/src/clip/image_share.rs` 的原子操作 `try_update` 时报告
   `E0658`。本次只给核心重编进程指定 Rust 1.96.0。下次可以从一开始就在打包会话里指定该版本。
3. `scripts/dev.ps1` 默认使用 `Visual Studio 17 2022`。已有 VS 2022 和可用的 `cmake.exe` 时跳过下方的
   CMake 适配。本机仅有 VS 2026，且 PATH 中缺少 CMake，直接执行脚本会跳过 TSF。

```powershell
$env:WIND_NO_REMOTE = '1'
$env:RUSTUP_TOOLCHAIN = '1.96.0'
rustc -V
```

本次将 CMake 安装到仓库缓存，在当前会话中替换生成器参数。函数只在这个 PowerShell 进程中有效，
因此要在同一窗口直接调用脚本，并保持 `WIND_PARALLEL_BUILD` 关闭。切换生成器时若已有旧的
`.cache/tsf-cmake/`，先确认没有构建在使用它，再将该缓存移开。

```powershell
python -m pip install --target .cache/cmake-py cmake==4.5.1
$env:PATH = "$PWD\.cache\cmake-py\cmake\data\bin;$env:PATH"
$env:WIND_PARALLEL_BUILD = $null
function cmake {
    [string[]]$params = foreach ($arg in $args) {
        if ($arg -eq 'Visual Studio 17 2022') { 'Visual Studio 18 2026' }
        else { $arg }
    }
    cmake.exe @params
    $global:LASTEXITCODE = $LASTEXITCODE
}
cmake --version
```

## 构建和封包

常规全量打包用 `.\scripts\dev.ps1 8`。它会清空并重建 `build/`，生成数据、执行发布数据校验并封包。
执行前确认该目录没有要保留的文件，也没有其他构建共用它。完成后直接进入验包步骤。

本次用分步构建排查工具链问题，最后执行 `8s`。以下按依赖顺序整理，任一步失败都先修复再继续。
分步构建从空的 `build/` 开始，避免带入上一版产物。

| 命令 | 本次结果 |
|---|---|
| `.\scripts\dev.ps1 m2` | 用 Rust 1.96.0 重编核心、扩展宿主和同步进程，复制 `wind_cli.bat` |
| `.\scripts\dev.ps1 m1` | 用 VS 2026 构建 Win32 和 x64 两份 DLL 及 x64 的 `wind_voice.exe` |
| `.\scripts\dev.ps1 m3` | 生成 `wind_setting.exe` |
| `.\scripts\dev.ps1 m4` | 生成 `wind_portable.exe` |
| `.\scripts\dev.ps1 gd` | 下载词库并在 `build_dev/data/` 组装 94 个文件 |

`8s` 会复用 `build/`，跳过全量构建和发布数据校验。初次分步构建时复制 `gd` 的输出。
复用已核对的同版本数据时跳过复制，直接从点调用加载脚本开始执行。
`Test-VoiceHost` 检查文件存在、架构为 x64 且产品版本与 `docs/VERSION` 一致。`8s` 封包前也会执行此检查。

```powershell
if (Test-Path build/data) { throw 'Review existing build/data before copying' }
Copy-Item build_dev/data build -Recurse
```

```powershell
. .\scripts\dev.ps1 help | Out-Null
if (!(Verify-DistData)) { throw 'Distribution data verification failed' }
if (!(Test-VoiceHost $BuildDir)) { throw 'Voice host verification failed' }
```

本次预先编译了安装器三件套。`8s` 在三件套齐全时会跳过安装器编译，更新过安装器源码后应重新执行这两条构建命令。

```powershell
Push-Location ../wind-installer
try {
    cargo build --release --bin wind-installer --bin wind-uninstaller
    if ($LASTEXITCODE) { throw 'Installer build failed' }
    cargo build --release --bin wind-packer --features packer
    if ($LASTEXITCODE) { throw 'Packer build failed' }
} finally {
    Pop-Location
}
.\scripts\dev.ps1 8s
if ($LASTEXITCODE) { throw 'Packaging failed' }
```

## 验包和收尾

在还原版本号前执行。检查清单中的 `version`、`main_exe`、`owned_entries` 和输入法注册项，再核对安装包及组件的版本资源。

```powershell
$expected = (Get-Content docs/VERSION -Raw).Trim()
$setup = "dist/WindInput-Setup-$expected.exe"
$manifest = ../wind-installer/target/release/wind-packer.exe inspect --file $setup
if ($LASTEXITCODE) { throw 'Cannot read installer manifest' }
$manifest
if (!($manifest -match '^\s*owned_entries\s*=.*"wind_voice\.exe"')) {
    throw 'Missing wind_voice.exe in installer manifest'
}
$files = @('wind_input.exe', 'wind_input_ext.exe', 'wind_input_sync.exe',
           'wind_setting.exe', 'wind_portable.exe', 'wind_tsf.dll', 'wind_tsf_x86.dll',
           'wind_voice.exe')
$paths = @($setup) + @($files | ForEach-Object { "build/$_" })
foreach ($path in $paths) {
    $actual = (Get-Item -LiteralPath $path -ErrorAction Stop).VersionInfo.ProductVersion
    if ($actual -ne $expected) { throw "Version mismatch in $path ($actual)" }
}
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash
if ($hash -ne ((Get-Content "$setup.sha256" -Raw) -split '\s+')[0]) { throw 'SHA-256 mismatch' }
$hash
(Get-AuthenticodeSignature $setup).Status
```

| 本次检查项 | 结果 |
|---|---|
| 安装包大小 | 36,980,127 字节 |
| 内嵌清单 | 104 个文件，Zstd 压缩，主程序为 `wind_input.exe`，顶层包含 `wind_voice.exe` |
| 清单、安装包及 8 个组件的版本 | `0.137.0-beta.2` |
| 听写宿主 | 用安装器的 `ArchiveReader` 从 EXE 解出 `wind_voice.exe`，155,136 字节，与 `build/wind_voice.exe` 逐字节一致 |
| 发布数据 | 校验通过，含 9 个 OpenCC 词典 |
| Authenticode | `NotSigned` |
| SHA-256 | `0F7080336BDEA19A22A3EEB30FE35ADA0678849356A46EFD968550A517B73E68` |

验包后仅还原本次对 `docs/VERSION` 的临时修改，用 `git status --short` 核对原有改动仍保留。
关闭独立打包会话即可取消工具链覆盖。交付文件为安装包 EXE，可附带同名 `.exe.sha256` 校验文件。
安装、输入法注册、实际输入和卸载仍需在 Windows 测试环境中验证。验证听写时先确认安装目录的
`wind_voice.exe` 与 `wind_input.exe` 同级，再启用语音输入，重新加载配置并测试所设快捷键。
