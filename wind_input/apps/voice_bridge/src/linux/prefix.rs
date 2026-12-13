use super::{display::Desktop, process::Process};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::path::Path;

pub(super) const APP: &str = "drive_c/DoubaoIME/versions/v1.1.3.7";
pub(super) const MARKER: &str = ".wind-voice-v1";
const INSTALLER_SHA256: &str = "8307995a62d957f4231e0982438e90d371d0874d6b6988fe28bdb20bdb9a909a";

fn verify_digest(path: &Path, digest: &str) -> Result<()> {
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == digest,
        "Unsupported build"
    );
    Ok(())
}

pub(super) fn check_build(app: &Path) -> Result<()> {
    for (name, digest) in [
        (
            "ImeService.exe",
            "d47bde1bf082d8a67d3a34673bfeeb7f46f8ce25283cc314352d94e9eb8d2813",
        ),
        (
            "tsf-oime-core.dll",
            "9bf6cfa08468d9149cb39ee4bd499e50c3b6b1507ad1054f8bf50b190a8dd543",
        ),
        (
            "doubaoime-rpc-new.dll",
            "97b233b8cf15617b954d6820acb3594cbde9963d8fb4be1be674b4f26093ba95",
        ),
    ] {
        verify_digest(&app.join(name), digest)?;
    }
    Ok(())
}

fn create_prefix(prefix: &Path, app: &Path) -> Result<()> {
    let source = app.canonicalize()?;
    let parent = prefix
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid prefix"))?;
    fs::create_dir_all(parent)?;
    ensure!(
        !parent.canonicalize()?.starts_with(source),
        "Prefix inside application directory"
    );
    fs::create_dir(prefix)?;
    Ok(())
}

fn copy_tree(src: &Path, dest: &Path) -> Result<()> {
    fs::create_dir(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = dest.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else {
            ensure!(kind.is_file(), "Expected regular files");
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

// 安装器完成解包后可能只在注册系统输入法时失败。桥接在另一个前缀独立注册。
fn registration_failed(code: Option<i32>, log: &[u8]) -> bool {
    let text = String::from_utf8_lossy(log);
    code == Some(4)
        && text
            .lines()
            .any(|line| line.ends_with("Installation process succeeded."))
        && text
            .lines()
            .any(|line| line.ends_with("step=register_new_tsf result=fail reason=helper_exit_1"))
}

fn unpack(installer: &Path, wine: &Path, server: &Path) -> Result<tempfile::TempDir> {
    ensure!(installer.is_file(), "Installer file required");
    let stage = tempfile::tempdir()?;
    let setup = stage.path().join("setup.exe");
    fs::copy(installer, &setup)?;
    verify_digest(&setup, INSTALLER_SHA256)?;
    let desktop = Desktop::start()?;
    let command = |exe: &Path| {
        let mut cmd = desktop.command(exe);
        cmd.env("WINEPREFIX", stage.path())
            .current_dir(stage.path());
        cmd
    };
    Process::checked(command(wine).args(["wineboot", "-u"]), 90)?;
    fs::rename(setup, stage.path().join("drive_c/setup.exe"))?;
    let status = Process::status(
        command(wine).args([
            "C:/setup.exe",
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/SP-",
            "/DIR=C:/DoubaoIME",
            "/LOG=C:/setup.log",
        ]),
        240,
    )?;
    if !status.success() {
        let log = fs::read(stage.path().join("drive_c/setup.log"))?;
        ensure!(registration_failed(status.code(), &log), "Installer failed");
    }
    Process::checked(command(server).arg("-w"), 30)?;
    let app = stage.path().join(APP);
    ensure!(
        app.join("Assets").is_dir() && app.join("files/data").is_dir(),
        "Incomplete installation"
    );
    Ok(stage)
}

pub(super) fn prepare(
    prefix: &Path,
    app: &Path,
    host: &Path,
    wine: &Path,
    server: &Path,
    installer: bool,
) -> Result<()> {
    ensure!(
        !prefix.try_exists()? && host.is_file(),
        "Expected a new prefix and a host executable"
    );
    let stage = installer.then(|| unpack(app, wine, server)).transpose()?;
    let extracted = stage.as_ref().map(|dir| dir.path().join(APP));
    let app = extracted.as_deref().unwrap_or(app);
    check_build(app)?;
    let desktop = Desktop::start()?;
    create_prefix(prefix, app)?;
    let boot = || Process::status(desktop.command(wine).args(["wineboot", "-u"]), 90);
    if !boot()?.success() {
        // 部分 Debian Wine 解包环境缺少触发器安装的 zlib。
        let target = prefix.join("drive_c/windows/system32/zlib1.dll");
        ensure!(!target.try_exists()?, "Wine startup failed");
        fs::copy("/usr/x86_64-w64-mingw32/lib/zlib1.dll", target)?;
        ensure!(boot()?.success(), "Wine startup failed");
    }
    let installed = prefix.join(APP);
    fs::create_dir_all(installed.parent().unwrap())?;
    copy_tree(app, &installed)?;
    check_build(&installed)?;
    fs::copy(host, prefix.join("drive_c/wine_host.exe"))?;
    for (key, name, data) in [
        (
            r"HKCU\Software\Wine\Explorer\Desktops",
            "Default",
            "1280x800",
        ),
        (r"HKCU\Software\Wine\Explorer", "Desktop", "Default"),
    ] {
        Process::checked(
            desktop
                .command(wine)
                .args(["reg", "add", key, "/v", name, "/d", data, "/f"]),
            15,
        )?;
    }
    Process::checked(
        desktop.command(wine).current_dir(installed).args([
            "regsvr32.exe",
            "/s",
            "tsf-oime-core.dll",
        ]),
        20,
    )?;
    // 注册表落盘后才能发布可用标记。
    Process::checked(desktop.command(server).arg("-w"), 30)?;
    File::create_new(prefix.join(MARKER))?;
    Ok(())
}

#[cfg(test)]
#[path = "prefix_tests.rs"]
mod tests;
