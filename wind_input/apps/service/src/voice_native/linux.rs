//! Fcitx5 通过 socketpair 传递控制命令。录音程序不继承控制通道或 API Key。
use super::MAX_PCM;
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
    let session = wind_voice_asr::Session::load().ok()?;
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
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?,
    );
    let mic = recorder.0.stdout.take()?;
    let mut output = std::io::stdout().lock();
    let pcm = capture(std::io::stdin().lock(), mic, &mut output)?;
    drop(recorder);
    let text = session.recognize(&pcm).ok()?;
    write!(output, "final {text}").ok()?;
    output.flush().ok()
}

fn capture(
    mut control: impl Read + AsRawFd,
    mut mic: impl Read + AsRawFd,
    mut output: impl Write,
) -> Option<Vec<u8>> {
    let mut fds = [control.as_raw_fd(), mic.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let mut pcm = Vec::new();
    let mut command = [0; 5];
    let mut used = 0;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        // SAFETY: 数组长度与 poll 的第二参数相符，描述符在本函数内保持打开。
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 100) } < 0 {
            return None;
        }
        if fds[0].revents != 0 {
            if fds[0].revents != libc::POLLIN || pcm.is_empty() {
                return None;
            }
            let n = control.read(&mut command[used..]).ok()?;
            used += n;
            if n == 0 || !b"stop\n".starts_with(&command[..used]) {
                return None;
            }
            if used == command.len() {
                return pcm.len().is_multiple_of(2).then_some(pcm);
            }
        }
        if fds[1].revents != 0 {
            let mut chunk = [0; 4096];
            let n = mic.read(&mut chunk).ok()?;
            if n == 0 || pcm.len() + n > MAX_PCM {
                return None;
            }
            if pcm.is_empty() {
                output.write_all(b"ready\n").ok()?;
                output.flush().ok()?;
            }
            pcm.extend_from_slice(&chunk[..n]);
        }
    }
    None
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
