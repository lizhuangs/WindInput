//! 独立 Wine 桥接进程，仅通过标准输入输出与 Fcitx5 通信。
mod capture;
mod display;
mod prefix;
mod process;

use anyhow::{Result, bail, ensure};
use std::env;
use std::fs::File;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

fn executable(names: &[&str]) -> Result<PathBuf> {
    let paths = env::var_os("PATH").unwrap_or_default();
    for name in names {
        for dir in env::split_paths(&paths).chain([PathBuf::from("/usr/lib/wine")]) {
            let path = dir.join(name);
            if path.is_absolute()
                && path.is_file()
                && path.metadata()?.permissions().mode() & 0o111 != 0
            {
                return Ok(path);
            }
        }
    }
    bail!("Wine executable unavailable")
}

fn prefix_path() -> Result<PathBuf> {
    let configured = |key| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    let path = if let Some(path) = configured("WIND_VOICE_PREFIX") {
        path
    } else {
        configured("XDG_DATA_HOME")
            .or_else(|| configured("HOME").map(|home| home.join(".local/share")))
            .ok_or_else(|| anyhow::anyhow!("No data directory"))?
            .join("WindInput/voice-wine")
    };
    ensure!(path.is_absolute(), "Absolute prefix required");
    Ok(path)
}

pub(super) fn run() -> Result<()> {
    let mut args = env::args_os().skip(1).collect::<Vec<_>>();
    let prefix = prefix_path()?;
    let worker = args.first().is_some_and(|a| a == "--worker");
    if worker {
        args.remove(0);
    }
    let prepare = match args.as_slice() {
        [] => None,
        [flag, app, host] if flag == "--prepare" => Some((PathBuf::from(app), PathBuf::from(host))),
        _ => bail!("Usage: wind_input_voice_bridge [--prepare APP HOST]"),
    };
    if !worker {
        // exec 保持 Fcitx5 监护的 PID。父进程被强制终止时一并清理 Wine 进程树。
        return Err(Command::new("unshare")
            .args([
                "--user",
                "--map-root-user",
                "--mount",
                "--pid",
                "--mount-proc",
                "--fork",
                "--kill-child",
            ])
            .arg(env::current_exe()?)
            .arg("--worker")
            .args(args)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DISPLAY")
            .env_remove("XAUTHORITY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("TMPDIR")
            .env("LC_ALL", "zh_CN.UTF-8")
            .env("WINEPREFIX", &prefix)
            .env("WINEDEBUG", "-all")
            .env(
                "WINEDLLOVERRIDES",
                "mscoree,mshtml,winemenubuilder.exe,winealsa.drv,wineoss.drv,winedbg.exe=d",
            )
            .exec()
            .into());
    }
    ensure!(
        std::process::id() == 1 && env::var_os("WINEPREFIX").as_deref() == Some(prefix.as_os_str()),
        "Private PID namespace required"
    );
    // SAFETY: 本进程尚未启动线程，所有新文件仅供当前用户使用。
    unsafe { libc::umask(0o077) };
    let wine = executable(&["wine64", "wine"])?;
    if let Some((app, host)) = prepare {
        return prefix::prepare(&prefix, &app, &host, &wine);
    }
    let lock = File::open(prefix.join(prefix::MARKER))?;
    lock.try_lock()?;
    let app = prefix.join(prefix::APP);
    prefix::check_build(&app)?;
    process::listening(0)?;
    capture::run(&app, &wine, display::Desktop::start()?)
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
