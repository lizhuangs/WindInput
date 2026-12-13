# Windows x64 本地打包记录（0.137.0-beta.2）

2026-12-13 在 Windows 上用原生 MSVC 构建清风输入法，生成未签名的
`dist/WindInput-Setup-0.137.0-beta.2.exe`。本次只做本地打包和静态验包，未安装、未发布、未推送更新。
release 配置包含 x64 和 x86 两份 TSF DLL，不包含仅在 x64 dev 构建中启用的听写宿主。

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
| `.\scripts\dev.ps1 m1` | 用 VS 2026 构建并检查 Win32 和 x64 两份 DLL |
| `.\scripts\dev.ps1 m3` | 生成 `wind_setting.exe` |
| `.\scripts\dev.ps1 m4` | 生成 `wind_portable.exe` |
| `.\scripts\dev.ps1 gd` | 下载词库并在 `build_dev/data/` 组装 94 个文件 |

`8s` 会复用 `build/`，跳过全量构建和发布数据校验。本次将 `gd` 的输出复制到空的目标位置，
再通过点调用加载脚本内的 `Verify-DistData`，检查词库、拼音反查、辅助码、中英释义和 OpenCC 数据。

```powershell
if (Test-Path build/data) { throw 'Review existing build/data before copying' }
Copy-Item build_dev/data build -Recurse
. .\scripts\dev.ps1 help | Out-Null
if (!(Verify-DistData)) { throw 'Distribution data verification failed' }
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
../wind-installer/target/release/wind-packer.exe inspect --file $setup
if ($LASTEXITCODE) { throw 'Cannot read installer manifest' }
$files = @('wind_input.exe', 'wind_input_ext.exe', 'wind_input_sync.exe',
           'wind_setting.exe', 'wind_portable.exe', 'wind_tsf.dll', 'wind_tsf_x86.dll')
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
| 安装包大小 | 36,952,501 字节 |
| 内嵌清单 | 103 个文件，Zstd 压缩，主程序为 `wind_input.exe` |
| 清单、安装包及 7 个组件的版本 | `0.137.0-beta.2` |
| 发布数据 | 校验通过，含 9 个 OpenCC 词典 |
| Authenticode | `NotSigned` |
| SHA-256 | `6726960907F47CFD5EEB9F51D9DC02BC34384B7105D4061ED8CAA6714AE71BC5` |

本次仅还原了自己对 `docs/VERSION` 的临时修改，随后用 `git status --short` 确认工作区干净。
关闭独立打包会话即可取消工具链覆盖。交付文件为安装包 EXE，可附带同名 `.exe.sha256` 校验文件。
安装、输入法注册、实际输入和卸载仍需在 Windows 测试环境中验证。
