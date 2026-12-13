//! 录音线程不等待网络。积压超过五秒时放弃整次听写，不静默丢帧。
use super::{FRAME_BYTES, NETWORK, Session};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const INVALID_PCM: &str = "Invalid PCM recording";
const CANCELLED: &str = "Voice recording cancelled";
const QUEUE: usize = 250;

pub(super) struct Frame {
    pub pcm: [u8; FRAME_BYTES],
    pub last: bool,
}

pub(super) enum Source<'a> {
    Verify,
    Recorded(&'a [u8]),
    Live(&'a Receiver<Frame>, &'a AtomicBool),
}

impl Source<'_> {
    pub fn check(&self) -> Result<(), &'static str> {
        if let Self::Live(_, cancelled) = self
            && cancelled.load(Ordering::Acquire)
        {
            return Err(CANCELLED);
        }
        Ok(())
    }

    pub fn next(&self, index: usize) -> Result<Frame, &'static str> {
        match self {
            Self::Verify => Err(INVALID_PCM),
            Self::Recorded(bytes) => {
                let mut pcm = [0; FRAME_BYTES];
                let start = (index * FRAME_BYTES).min(bytes.len());
                let end = (start + FRAME_BYTES).min(bytes.len());
                pcm[..end - start].copy_from_slice(&bytes[start..end]);
                Ok(Frame {
                    pcm,
                    last: index > 0 && end == bytes.len(),
                })
            }
            Self::Live(rx, _) => {
                let frame = rx
                    .recv_timeout(Duration::from_secs(61))
                    .map_err(|_| CANCELLED)?;
                self.check()?;
                Ok(frame)
            }
        }
    }
}

/// 单次听写。丢弃实例即取消，已发送的音频无法撤回。
pub struct VoiceStream {
    sender: SyncSender<Frame>,
    cancelled: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<String, &'static str>>>,
    buffer: [u8; FRAME_BYTES],
    used: usize,
    total: usize,
    stopped: bool,
}

impl Session {
    /// 在独立线程连接识别服务。只在录音设备就绪且宿主仍有效时调用。
    pub fn start_stream(self) -> Result<VoiceStream, &'static str> {
        self.check_expiry()?;
        VoiceStream::spawn(move |source| self.request(source))
    }
}

impl VoiceStream {
    fn spawn(
        run: impl FnOnce(Source<'_>) -> Result<String, &'static str> + Send + 'static,
    ) -> Result<Self, &'static str> {
        let (sender, rx) = sync_channel(QUEUE);
        let cancelled = Arc::new(AtomicBool::new(false));
        let signal = cancelled.clone();
        let worker = thread::Builder::new()
            .spawn(move || run(Source::Live(&rx, &signal)))
            .map_err(|_| NETWORK)?;
        Ok(Self {
            sender,
            cancelled,
            worker: Some(worker),
            buffer: [0; FRAME_BYTES],
            used: 0,
            total: 0,
            stopped: false,
        })
    }

    /// 输入任意分块的 16 kHz 单声道 S16LE。出错后必须放弃本轮。
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<(), &'static str> {
        if self.stopped || bytes.len() > 32000 * 60 - self.total {
            return Err(INVALID_PCM);
        }
        self.total += bytes.len();
        while !bytes.is_empty() {
            if self.used == FRAME_BYTES {
                self.emit(false)?;
            }
            let n = bytes.len().min(FRAME_BYTES - self.used);
            self.buffer[self.used..self.used + n].copy_from_slice(&bytes[..n]);
            self.used += n;
            bytes = &bytes[n..];
        }
        Ok(())
    }

    fn emit(&mut self, last: bool) -> Result<(), &'static str> {
        self.buffer[self.used..].fill(0);
        self.sender
            .try_send(Frame {
                pcm: self.buffer,
                last,
            })
            .map_err(|_| NETWORK)?;
        self.used = 0;
        Ok(())
    }

    /// 最后一帧留到显式停止时发送。极短录音也分开发送首帧和结束帧。
    pub fn stop(&mut self) -> Result<(), &'static str> {
        if self.stopped || self.total == 0 || !self.total.is_multiple_of(2) {
            return Err(INVALID_PCM);
        }
        if self.total <= FRAME_BYTES {
            self.emit(false)?;
        }
        self.emit(true)?;
        self.stopped = true;
        Ok(())
    }

    /// 录音期间提前结束表示网络、授权或协议失败。
    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// 等待最终确认。未请求停止时不得交付任何文字。
    pub fn finish(mut self) -> Result<String, &'static str> {
        if !self.stopped && !self.is_finished() {
            return Err(CANCELLED);
        }
        let text = self
            .worker
            .take()
            .ok_or(NETWORK)?
            .join()
            .map_err(|_| NETWORK)??;
        if !self.stopped {
            return Err(CANCELLED);
        }
        Ok(text)
    }
}

impl Drop for VoiceStream {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "streaming_tests.rs"]
mod tests;
