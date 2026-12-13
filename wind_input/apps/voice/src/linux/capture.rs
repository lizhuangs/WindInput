use anyhow::Result;
use opus::{Application, Channels, Encoder};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub struct Frame {
    pub data: Vec<u8>,
    pub last: bool,
}

pub struct Capture(Arc<Mutex<Child>>);

impl Capture {
    fn stop(&self) {
        if let Ok(mut recorder) = self.0.lock() {
            let _ = recorder.kill();
            let _ = recorder.wait();
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(sender: Sender<Frame>) -> Result<Capture> {
    let mut command = Command::new("parec");
    command.args([
        "--raw",
        "--format=s16le",
        "--rate=16000",
        "--channels=1",
        "--latency-msec=20",
        "--client-name=WindInput-Voice",
    ]);
    if let Ok(source) = std::env::var("DOUBAO_AUDIO_SOURCE") {
        command.arg(format!("--device={source}"));
    }
    let mut encoder = Encoder::new(16000, Channels::Mono, Application::Audio)?;
    let mut recorder = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = recorder.stdout.take().unwrap();
    let capture = Capture(Arc::new(Mutex::new(recorder)));
    let control = Capture(capture.0.clone());
    let stopping = Arc::new(AtomicBool::new(false));
    let stop = stopping.clone();
    std::thread::spawn(move || {
        // 停止即关录音，等待云端确认期间仍接受取消或父进程断开。
        let mut command = [0; 5];
        let finish = std::io::stdin().read_exact(&mut command).is_ok() && &command == b"stop\n";
        stop.store(finish, Ordering::Release);
        control.stop();
        if finish {
            let _ = std::io::stdin().read(&mut [0]);
        }
        std::process::exit(1);
    });
    std::thread::spawn(move || {
        let mut pcm = [0u8; 640];
        let mut started = false;
        // 最长 60 秒，另留一帧供结束标记。
        for _ in 0..=3000 {
            let mut filled = 0;
            while filled < pcm.len() {
                match input.read(&mut pcm[filled..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => filled += n,
                }
            }
            let last = filled < pcm.len();
            if last && (!started || !stopping.load(Ordering::Acquire)) {
                return;
            }
            if !started {
                println!("ready");
                if std::io::stdout().flush().is_err() {
                    return;
                }
                started = true;
            }
            pcm[filled..].fill(0);
            let samples: [i16; 320] =
                std::array::from_fn(|i| i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]));
            let Ok(data) = encoder.encode_vec(&samples, 4000) else {
                return;
            };
            if sender.send(Frame { data, last }).is_err() || last {
                return;
            }
        }
    });
    Ok(capture)
}
