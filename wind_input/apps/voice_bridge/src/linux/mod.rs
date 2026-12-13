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

fn wine_pair(paths: &[PathBuf]) -> Result<(PathBuf, PathBuf)> {
    for dir in paths.iter().filter(|p| p.is_absolute()) {
        let find = |names: [&str; 2]| {
            names.into_iter().map(|name| dir.join(name)).find(|path| {
                path.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
        };
        if let (Some(wine), Some(server)) = (
            find(["wine64", "wine"]),
            find(["wineserver", "wineserver64"]),
        ) {
            return Ok((wine, server));
        }
    }
    bail!("Wine and wineserver unavailable in the same directory")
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
    let installer = args.first().is_some_and(|arg| arg == "--prepare-installer");
    let standby = matches!(args.as_slice(), [flag] if flag == "--standby");
    let prepare = match args.as_slice() {
        [] => None,
        [_] if standby => None,
        [flag, app, host] if flag == "--prepare" || installer => {
            Some((PathBuf::from(app), PathBuf::from(host)))
        }
        _ => bail!(
            "Usage: wind_input_voice_bridge [--standby | --prepare APP HOST | --prepare-installer EXE HOST]"
        ),
    };
    if !worker {
        // exec 保持 Fcitx5 监护的 PID。父进程被强制终止时一并清理 Wine 进程树。
        let mut command = Command::new("unshare");
        if installer {
            command.arg("--net").env("PULSE_SERVER", "unix:/dev/null");
        }
        return Err(command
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
    let mut paths = env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    paths.extend([
        PathBuf::from("/usr/lib/wine"),
        PathBuf::from("/opt/deepin-wine11-stable/bin"),
        PathBuf::from("/opt/deepin-wine10-stable/bin"),
    ]);
    let (wine, server) = wine_pair(&paths)?;
    if let Some((app, host)) = prepare {
        return prefix::prepare(&prefix, &app, &host, &wine, &server, installer);
    }
    let lock = File::open(prefix.join(prefix::MARKER))?;
    lock.try_lock()?;
    let app = prefix.join(prefix::APP);
    prefix::check_build(&app)?;
    process::listening(0)?;
    capture::run(&prefix, &app, &wine, display::Desktop::start()?, standby)
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
