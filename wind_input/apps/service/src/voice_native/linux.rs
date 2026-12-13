//! Fcitx5 通过 socketpair 传递控制命令。录音程序不继承控制通道或会话文件路径。
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Recorder(Child);

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn run() -> Option<()> {
    let config = wind_config::Config::load(wind_config::Config::data_dir().as_deref()).ok()?;
    let file = &config.keys.voice_native_session;
    let session = if file.is_empty() {
        wind_voice_asr::Session::for_capture()
    } else {
        wind_voice_asr::Session::for_capture_at(std::path::Path::new(file))
    }
    .ok()?;
    if !host_waiting(&std::io::stdin()) {
        return None;
    }
    let parec = option_env!("WIND_PAREC").unwrap_or("/usr/bin/parec");
    let mut cmd = if std::path::Path::new(parec).is_file() {
        let mut cmd = Command::new(parec);
        cmd.args([
            "--raw",
            "--format=s16le",
            "--rate=16000",
            "--channels=1",
            "--latency-msec=40",
        ]);
        cmd
    } else {
        let mut cmd = Command::new("/usr/bin/arecord");
        cmd.args([
            "-q",
            "-t",
            "raw",
            "-f",
            "S16_LE",
            "-c",
            "1",
            "-r",
            "16000",
            "--period-time=40000",
        ]);
        cmd
    };
    let mut recorder = Recorder(
        cmd.env_remove("WIND_VOICE_SESSION")
            .env_remove("WIND_VOICE_SESSION_PROVIDER")
            .env_remove("WIND_VOICE_AUTO_GUEST")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?,
    );
    let mic = recorder.0.stdout.take()?;
    let mut output = std::io::stdout().lock();
    let mut stream = session.start_stream().ok()?;
    capture(std::io::stdin().lock(), mic, &mut output, |chunk| {
        if stream.is_finished() {
            return None;
        }
        stream.push(chunk).ok()
    })?;
    drop(recorder);
    if !host_waiting(&std::io::stdin()) {
        return None;
    }
    stream.stop().ok()?;
    let start = Instant::now();
    while !stream.is_finished() {
        if !host_waiting(&std::io::stdin()) || start.elapsed() >= Duration::from_secs(30) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = stream.finish().ok()?;
    if !host_waiting(&std::io::stdin()) {
        return None;
    }
    write!(output, "final {text}").ok()?;
    output.flush().ok()
}

// 续期可能耗时。宿主在此期间取消或断开时，不能再打开麦克风。
fn host_waiting(control: &impl AsRawFd) -> bool {
    let mut fd = libc::pollfd {
        fd: control.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: 仅检查借用中的单个描述符，不阻塞或消费控制消息。
    unsafe { libc::poll(&mut fd, 1, 0) == 0 }
}

fn capture(
    mut control: impl Read + AsRawFd,
    mut mic: impl Read + AsRawFd,
    mut output: impl Write,
    mut push: impl FnMut(&[u8]) -> Option<()>,
) -> Option<()> {
    let mut fds = [control.as_raw_fd(), mic.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let mut total = 0usize;
    let mut command = [0; 5];
    let mut used = 0;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        // SAFETY: 数组长度与 poll 的第二参数相符，描述符在本函数内保持打开。
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 100) } < 0 {
            return None;
        }
        if fds[0].revents != 0 {
            if fds[0].revents != libc::POLLIN || total == 0 {
                return None;
            }
            let n = control.read(&mut command[used..]).ok()?;
            used += n;
            if n == 0 || !b"stop\n".starts_with(&command[..used]) {
                return None;
            }
            if used == command.len() {
                return total.is_multiple_of(2).then_some(());
            }
            // 部分停止命令到达后不再上传，等待剩余控制字节。
            fds[1].fd = -1;
            continue;
        }
        if fds[1].revents != 0 {
            let mut chunk = [0; 4096];
            let n = mic.read(&mut chunk).ok()?;
            if n == 0 {
                return None;
            }
            push(&chunk[..n])?;
            if total == 0 {
                output.write_all(b"ready\n").ok()?;
                output.flush().ok()?;
            }
            total += n;
        }
    }
    None
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
