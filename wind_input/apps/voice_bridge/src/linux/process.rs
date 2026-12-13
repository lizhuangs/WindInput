use anyhow::{Result, bail, ensure};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub(super) fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

fn readable(fd: &impl AsRawFd, timeout: Duration) -> io::Result<bool> {
    let mut item = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: item 是单个可写的 pollfd，描述符在本次调用期间有效。
    let n = unsafe { libc::poll(&mut item, 1, timeout.as_millis() as i32) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n != 0)
}

fn control(timeout_ms: u64, expected: &[u8]) -> Result<bool> {
    let mut input = io::stdin();
    if !readable(&input, Duration::from_millis(timeout_ms))? {
        return Ok(false);
    }
    let mut data = [0; 64];
    let n = input.read(&mut data)?;
    ensure!(&data[..n] == expected, "Cancelled");
    Ok(true)
}

pub(super) fn stop(timeout_ms: u64) -> Result<bool> {
    control(timeout_ms, b"stop\n")
}

pub(super) fn start(timeout_ms: u64) -> Result<bool> {
    control(timeout_ms, b"start\n")
}

pub(super) fn listening(timeout_ms: u64) -> Result<()> {
    ensure!(!stop(timeout_ms)?, "Unexpected stop");
    Ok(())
}

/// 子进程无论在哪个阶段失败，都由持有者终止并回收。
pub(super) struct Process(pub Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Process {
    pub fn spawn(cmd: &mut Command) -> Result<Self> {
        Ok(Self(cmd.spawn()?))
    }

    pub fn piped(cmd: &mut Command) -> Result<Self> {
        Self::spawn(cmd.stdout(Stdio::piped()))
    }

    pub fn alive(&mut self) -> Result<()> {
        ensure!(self.0.try_wait()?.is_none(), "Child exited early");
        Ok(())
    }

    pub fn wait(&mut self, deadline: Instant) -> Result<ExitStatus> {
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(status);
            }
            ensure!(Instant::now() < deadline, "Child timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn status(cmd: &mut Command, seconds: u64) -> Result<ExitStatus> {
        Self::spawn(cmd)?.wait(Instant::now() + Duration::from_secs(seconds))
    }

    pub fn checked(cmd: &mut Command, seconds: u64) -> Result<()> {
        ensure!(Self::status(cmd, seconds)?.success(), "Command failed");
        Ok(())
    }

    /// 逐段限时读取，防止子进程只写半行或不关闭输出管道。
    pub fn read(
        &mut self,
        deadline: Instant,
        limit: usize,
        line: bool,
        cancel: bool,
    ) -> Result<Vec<u8>> {
        let pipe = self.0.stdout.as_mut().expect("piped process");
        let mut bytes = Vec::new();
        let mut buf = [0; 4096];
        let chunk = if line { 1 } else { buf.len() };
        while Instant::now() < deadline {
            if cancel {
                listening(0)?;
            }
            if !readable(pipe, Duration::from_millis(40))? {
                continue;
            }
            let len = pipe.read(&mut buf[..chunk])?;
            if len == 0 {
                return Ok(bytes);
            }
            ensure!(bytes.len() + len <= limit, "Output too long");
            bytes.extend_from_slice(&buf[..len]);
            if line && buf[0] == b'\n' {
                return Ok(bytes);
            }
        }
        bail!("Output timed out")
    }
}
