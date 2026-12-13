//! 仅管理清风自己的短期会话。授权程序负责交互、签发和保管续期凭据。
use super::{MAX_SESSION, MISSING, Session};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PROVIDER: &str = "WIND_VOICE_SESSION_PROVIDER";
const AUTO_GUEST: &str = "WIND_VOICE_AUTO_GUEST";
const UNAVAILABLE: &str = "Set WIND_VOICE_SESSION_PROVIDER to a trusted authorization executable";
const FAILED: &str = "Voice authorization provider failed";
const INVALID: &str = "Invalid authorization response";
const SAVE: &str = "Cannot safely store voice session";
// 覆盖最长 60 秒录音、设备启动和识别握手。
const MARGIN: u64 = 90;

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Request,
    Renew,
    Capture,
    GuestCapture,
}

impl Session {
    /// 仅供用户显式申请首个会话。已存在的文件不会被覆盖。
    pub fn request_session() -> Result<(), &'static str> {
        managed(Action::Request).map(drop)
    }

    /// 显式续期，绑定原应用和设备。服务端预检通过后才替换。
    pub fn renew_session() -> Result<(), &'static str> {
        managed(Action::Renew).map(drop)
    }

    /// 打开麦克风前检查会话。仅在显式启用免登录签发且文件不存在时请求 guest。
    pub fn for_capture() -> Result<Self, &'static str> {
        let path = PathBuf::from(std::env::var_os("WIND_VOICE_SESSION").ok_or(MISSING)?);
        Self::for_capture_at(&path)
    }

    /// 使用指定的会话文件，保留与环境变量入口相同的授权和续期行为。
    pub fn for_capture_at(path: &Path) -> Result<Self, &'static str> {
        if std::env::var_os(PROVIDER).is_none() {
            return Self::from_path(path);
        }
        managed_at(
            path,
            if std::env::var(AUTO_GUEST).as_deref() == Ok("1") {
                Action::GuestCapture
            } else {
                Action::Capture
            },
        )
    }
}

fn managed(action: Action) -> Result<Session, &'static str> {
    let path = PathBuf::from(std::env::var_os("WIND_VOICE_SESSION").ok_or(MISSING)?);
    managed_at(&path, action)
}

fn managed_at(path: &Path, action: Action) -> Result<Session, &'static str> {
    manage(
        path,
        action,
        |operation| {
            let executable = PathBuf::from(std::env::var_os(PROVIDER).ok_or(UNAVAILABLE)?);
            let seconds = if operation == "request" { 90 } else { 8 };
            invoke(&executable, operation, Duration::from_secs(seconds))
        },
        Session::verify,
    )
}

fn lock(path: &Path) -> Result<File, &'static str> {
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|_| SAVE)?;
    file.try_lock()
        .map_err(|_| "Voice session update already in progress")?;
    Ok(file)
}

fn manage(
    path: &Path,
    action: Action,
    issue: impl FnOnce(&str) -> Result<Vec<u8>, &'static str>,
    verify: impl FnOnce(&Session) -> Result<(), &'static str>,
) -> Result<Session, &'static str> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err(MISSING);
    }
    let parent = path.parent().ok_or(MISSING)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if parent.metadata().map_err(|_| SAVE)?.permissions().mode() & 0o022 != 0 {
            return Err("Voice session directory must not be writable by others");
        }
    }
    let _lock = lock(path)?;
    if path.is_symlink() {
        return Err(SAVE);
    }
    let exists = path.try_exists().map_err(|_| SAVE)?;
    let previous = if action == Action::Request {
        if exists {
            return Err("Voice session already exists. Use --renew-session");
        }
        None
    } else if action == Action::GuestCapture && !exists {
        None
    } else {
        let current = Session::read_file(path)?;
        if matches!(action, Action::Capture | Action::GuestCapture)
            && !current.expires_within(MARGIN)?
        {
            return Ok(current);
        }
        Some(current)
    };
    let operation = if previous.is_some() {
        "renew"
    } else if action == Action::GuestCapture {
        "guest"
    } else {
        "request"
    };
    let next = Session::parse(&issue(operation)?)?;
    let until = next.expires_at.ok_or(INVALID)?;
    if let Some(old) = &previous
        && (next.aid != old.aid
            || next.device != old.device
            || old.token == next.token
            || old.expires_at.is_some_and(|expiry| expiry >= until))
    {
        return Err(INVALID);
    }
    if next.expires_within(MARGIN)? {
        return Err(INVALID);
    }
    verify(&next)?;
    if next.expires_within(MARGIN)? {
        return Err(INVALID);
    }
    // 只保存听写必需的字段，禁止把授权响应中的其他凭据一并写入。
    let data = serde_json::json!({
        "aid": next.aid, "device_id": next.device, "token": next.token, "expires_at": until
    });
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| SAVE)?;
    tmp.write_all(data.to_string().as_bytes())
        .map_err(|_| SAVE)?;
    tmp.as_file().sync_all().map_err(|_| SAVE)?;
    if let Some(old) = previous {
        // 预检期间手动更新的会话优先，不用过时的响应将它覆盖。
        let current = Session::read_file(path)?;
        if current.aid != old.aid
            || current.device != old.device
            || current.token != old.token
            || current.expires_at != old.expires_at
            || path.is_symlink()
        {
            return Err(SAVE);
        }
        tmp.persist(path).map_err(|_| SAVE)?;
    } else {
        tmp.persist_noclobber(path).map_err(|_| SAVE)?;
    }
    Ok(next)
}

// 不经过 shell，不把原会话作为参数传递。只读取有大小上限的 stdout。
fn invoke(executable: &Path, operation: &str, timeout: Duration) -> Result<Vec<u8>, &'static str> {
    if !executable.is_absolute() || !executable.is_file() {
        return Err(UNAVAILABLE);
    }
    let mut command = Command::new(executable);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if !executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(std::ffi::OsStr::new("exe")))
        {
            return Err(UNAVAILABLE);
        }
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .arg(operation)
        .env_remove("WIND_VOICE_SESSION")
        .env_remove(PROVIDER)
        .env_remove(AUTO_GUEST)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let deadline = Instant::now() + timeout;
    let stdout = child.stdout.take().ok_or(FAILED)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let result = (|| {
        std::thread::Builder::new()
            .spawn(move || {
                let mut data = Vec::new();
                if stdout
                    .take(MAX_SESSION as u64 + 1)
                    .read_to_end(&mut data)
                    .is_ok()
                    && data.len() <= MAX_SESSION
                {
                    let _ = tx.send(data);
                }
            })
            .map_err(|_| FAILED)?;
        let data = rx.recv_timeout(timeout).map_err(|_| FAILED)?;
        while Instant::now() < deadline {
            if let Some(status) = child.try_wait().map_err(|_| FAILED)? {
                return status.success().then_some(data).ok_or(FAILED);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(FAILED)
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
#[path = "authorization_tests.rs"]
mod tests;
