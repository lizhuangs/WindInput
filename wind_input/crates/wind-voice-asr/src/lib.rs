//! 豆包输入法语音协议。设备会话由显式指定的文件或可信授权程序提供。
mod authorization;
use opus::{Application, Channels, Encoder};
use prost::Message as ProtoMessage;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::client::Request;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket, client_tls_with_config};
use uuid::Uuid;

const ENDPOINT: &str = "wss://frontier-audio-ime-ws.doubao.com/ocean/api/v1/ws";
const FRAME_BYTES: usize = 640;
const MAX_RESPONSE: usize = 1024 * 1024;
const MAX_SESSION: usize = 16 * 1024;
const INVALID: &str = "Invalid speech response";
const NETWORK: &str = "Speech connection failed or timed out";
const SESSION: &str = "Invalid voice session";
const MISSING: &str = "Set WIND_VOICE_SESSION to an absolute path to an authorized session file";
/// 已过期的会话不能上传录音。
pub const EXPIRED: &str = "Voice session expired";
/// 服务端拒绝或取消会话，错误正文可能包含个人信息。
pub const REJECTED: &str = "Speech session rejected";
const CODEC: &str = "Audio encoding failed";

/// 只使用用户显式指定的会话。会话内容不得进入日志、命令行或同步配置。
pub struct Session {
    aid: String,
    device: String,
    token: String,
    expires_at: Option<u64>,
}

impl Session {
    /// 在打开麦克风前检查本地会话格式，授权是否有效由服务端确认。
    pub fn load() -> Result<Self, &'static str> {
        let path = std::env::var_os("WIND_VOICE_SESSION").ok_or(MISSING)?;
        Self::from_path(std::path::Path::new(&path))
    }

    fn from_path(path: &std::path::Path) -> Result<Self, &'static str> {
        let session = Self::read_file(path)?;
        session.check_expiry()?;
        Ok(session)
    }

    // 续期需要比对已过期的设备标识。过期数据只在模块内部使用。
    fn read_file(path: &std::path::Path) -> Result<Self, &'static str> {
        if !path.is_absolute() || !path.is_file() {
            return Err(MISSING);
        }
        let file = std::fs::File::open(path).map_err(|_| "Cannot read voice session file")?;
        let metadata = file.metadata().map_err(|_| SESSION)?;
        if !metadata.is_file() || metadata.len() > MAX_SESSION as u64 {
            return Err(SESSION);
        }
        // 设备会话不应被同机其他用户读取。
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                return Err("Voice session file must be private");
            }
        }
        let mut data = Vec::new();
        file.take(MAX_SESSION as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| SESSION)?;
        Self::decode(&data)
    }

    fn parse(data: &[u8]) -> Result<Self, &'static str> {
        let session = Self::decode(data)?;
        session.check_expiry()?;
        Ok(session)
    }

    fn decode(data: &[u8]) -> Result<Self, &'static str> {
        if data.len() > MAX_SESSION {
            return Err(SESSION);
        }
        let body: Value = serde_json::from_slice(data).map_err(|_| SESSION)?;
        let number = |name: &str| {
            let s = body[name].as_str().ok_or(SESSION)?;
            if s.is_empty() || s.len() > 32 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(SESSION);
            }
            Ok(s.to_owned())
        };
        let token = body["token"].as_str().ok_or(SESSION)?;
        if token.is_empty() || token.len() > 4096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(SESSION);
        }
        let expires_at = body
            .get("expires_at")
            .map(|v| v.as_u64().ok_or(SESSION))
            .transpose()?;
        Ok(Self {
            aid: number("aid")?,
            device: number("device_id")?,
            token: token.to_owned(),
            expires_at,
        })
    }

    fn check_expiry(&self) -> Result<(), &'static str> {
        if self.expires_within(0)? {
            return Err(EXPIRED);
        }
        Ok(())
    }

    fn expires_within(&self, seconds: u64) -> Result<bool, &'static str> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| SESSION)?
            .as_secs();
        Ok(self
            .expires_at
            .is_some_and(|until| until <= now.saturating_add(seconds)))
    }

    fn handshake(&self) -> Result<Request, &'static str> {
        self.check_expiry()?;
        let uri = format!("{ENDPOINT}?aid={}&device_id={}", self.aid, self.device);
        let mut request = uri.into_client_request().map_err(|_| NETWORK)?;
        for (key, value) in [
            ("User-Agent", "WindInput"),
            ("proto-version", "v2"),
            ("x-custom-keepalive", "true"),
        ] {
            request
                .headers_mut()
                .insert(key, tungstenite::http::HeaderValue::from_static(value));
        }
        Ok(request)
    }

    /// 识别最多 60 秒的单声道 16 kHz S16LE。只在明确停止录音后调用，不跟随重定向。
    pub fn recognize(&self, pcm: &[u8]) -> Result<String, &'static str> {
        if pcm.is_empty() || !pcm.len().is_multiple_of(2) || pcm.len() > 32000 * 60 {
            return Err("Invalid PCM recording");
        }
        self.request(Some(pcm))
    }

    /// 只申请任务和识别会话，收到两次明确确认后结束，全程不发送音频。
    pub fn verify(&self) -> Result<(), &'static str> {
        self.request(None).map(|_| ())
    }

    fn request(&self, pcm: Option<&[u8]>) -> Result<String, &'static str> {
        let request = self.handshake()?;
        let host = request.uri().host().ok_or(NETWORK)?;
        let deadline = Instant::now() + Duration::from_secs(16);
        let stream = (host, 443)
            .to_socket_addrs()
            .map_err(|_| NETWORK)?
            .find_map(|addr| {
                let left = deadline.checked_duration_since(Instant::now())?;
                TcpStream::connect_timeout(&addr, left.min(Duration::from_secs(3))).ok()
            })
            .ok_or(NETWORK)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_RESPONSE))
            .max_frame_size(Some(MAX_RESPONSE));
        let (mut socket, _) = client_tls_with_config(
            request,
            TimedStream { stream, deadline },
            Some(config),
            None,
        )
        .map_err(|error| match error {
            tungstenite::HandshakeError::Failure(error) => handshake_error(&error),
            _ => NETWORK,
        })?;
        let result = exchange(&mut socket, self, pcm, &Uuid::new_v4().to_string());
        let _ = socket.close(None);
        result
    }
}

fn handshake_error(error: &tungstenite::Error) -> &'static str {
    match error {
        tungstenite::Error::Http(response) if matches!(response.status().as_u16(), 401 | 403) => {
            REJECTED
        }
        _ => NETWORK,
    }
}

// 从建立连接到收到最终结果共用一个期限，部分响应和心跳不会延长等待。
struct TimedStream {
    stream: TcpStream,
    deadline: Instant,
}

impl TimedStream {
    fn remaining(&self) -> io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}

impl Read for TimedStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buf)
    }
}

impl Write for TimedStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[derive(Clone, ProtoMessage)]
struct Command {
    #[prost(string, tag = "2")]
    token: String,
    #[prost(string, tag = "3")]
    service: String,
    #[prost(string, tag = "5")]
    method: String,
    #[prost(string, tag = "6")]
    payload: String,
    #[prost(bytes = "vec", tag = "7")]
    audio: Vec<u8>,
    #[prost(string, tag = "8")]
    id: String,
    #[prost(int32, tag = "9")]
    frame: i32,
}

#[derive(Clone, ProtoMessage)]
struct Reply {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(string, tag = "4")]
    kind: String,
    #[prost(string, tag = "7")]
    payload: String,
}

fn receive<S: Read + Write>(socket: &mut WebSocket<S>, id: &str) -> Result<Reply, &'static str> {
    loop {
        match socket.read().map_err(|_| NETWORK)? {
            Message::Binary(data) => {
                let reply = Reply::decode(data).map_err(|_| INVALID)?;
                if !reply.id.is_empty() && reply.id != id {
                    return Err(INVALID);
                }
                if matches!(reply.kind.as_str(), "TaskFailed" | "SessionFailed") {
                    return Err(REJECTED);
                }
                return Ok(reply);
            }
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => return Err(INVALID),
        }
    }
}

#[derive(Default)]
struct Transcript {
    text: String,
    reviewed: bool,
}

impl Transcript {
    fn update(&mut self, payload: &str) -> Result<(), &'static str> {
        if payload.is_empty() {
            return Ok(());
        }
        let body: Value = serde_json::from_str(payload).map_err(|_| INVALID)?;
        let Some(rows) = body["results"].as_array() else {
            return Ok(());
        };
        for row in rows {
            let reviewed = row["extra"]["nonstream_result"] == true;
            if !reviewed
                && (self.reviewed || row["is_interim"] != false || row["is_vad_finished"] != true)
            {
                continue;
            }
            let text = row["text"].as_str().ok_or(INVALID)?;
            if text.len() > 65536 || text.chars().any(char::is_control) || text.trim().is_empty() {
                return Err(INVALID);
            }
            // 首份整句复核稿替换之前的分段结果，后续确认可能是累计全文或新增片段。
            if reviewed && !self.reviewed {
                self.text.clear();
                self.reviewed = true;
            }
            self.append(text.trim())?;
        }
        Ok(())
    }

    fn append(&mut self, text: &str) -> Result<(), &'static str> {
        if let Some(suffix) = text.strip_prefix(&self.text) {
            self.text.push_str(suffix);
        } else if !self.text.ends_with(text) {
            let word = |c: char| c.is_ascii_alphanumeric();
            if self.text.ends_with(word) && text.starts_with(word) {
                self.text.push(' ');
            }
            self.text.push_str(text);
        }
        if self.text.len() > 65536 {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn exchange<S: Read + Write>(
    socket: &mut WebSocket<S>,
    session: &Session,
    pcm: Option<&[u8]>,
    id: &str,
) -> Result<String, &'static str> {
    let command = |method: &str, payload: String| Command {
        id: id.into(),
        service: "ASR".into(),
        method: method.into(),
        payload,
        token: if method == "TaskRequest" {
            String::new()
        } else {
            session.token.clone()
        },
        ..Command::default()
    };
    let send = |socket: &mut WebSocket<S>, cmd: Command| {
        socket
            .send(Message::binary(cmd.encode_to_vec()))
            .map_err(|_| NETWORK)
    };
    let settings = json!({
        "audio_info": {"channel":1, "format":"speech_opus", "sample_rate":16000},
        "enable_punctuation":true, "enable_speech_rejection":false,
        "extra":{"app_name":"WindInput", "cell_compress_rate":8, "did":session.device,
                 "enable_asr_threepass":true, "enable_asr_twopass":true, "input_mode":"tool"}
    });
    for (method, data, expected) in [
        ("StartTask", String::new(), "TaskStarted"),
        ("StartSession", settings.to_string(), "SessionStarted"),
    ] {
        send(socket, command(method, data))?;
        if receive(socket, id)?.kind != expected {
            return Err(INVALID);
        }
    }
    session.check_expiry()?;
    let Some(pcm) = pcm else {
        send(socket, command("FinishSession", String::new()))?;
        return Ok(String::new());
    };
    let mut encoder = Encoder::new(16000, Channels::Mono, Application::Audio).map_err(|_| CODEC)?;
    // 每帧 20ms。首尾必须各占一帧，最后一帧不足时补静音。
    let frames = pcm.len().div_ceil(FRAME_BYTES).max(2);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| INVALID)?
        .as_millis() as u64;
    let first = now.saturating_sub((frames as u64 - 1) * 20);
    for index in 0..frames {
        let mut samples = [0i16; FRAME_BYTES / 2];
        let offset = (index * FRAME_BYTES).min(pcm.len());
        for (sample, pair) in samples.iter_mut().zip(pcm[offset..].chunks_exact(2)) {
            *sample = i16::from_le_bytes([pair[0], pair[1]]);
        }
        let metadata = json!({"extra":{}, "timestamp_ms":first + index as u64 * 20});
        let mut audio = command("TaskRequest", metadata.to_string());
        audio.frame = if index == 0 {
            1
        } else if index + 1 == frames {
            9
        } else {
            3
        };
        audio.audio = encoder.encode_vec(&samples, 1275).map_err(|_| CODEC)?;
        send(socket, audio)?;
    }
    send(socket, command("FinishSession", String::new()))?;
    let mut transcript = Transcript::default();
    for _ in 0..frames * 2 + 32 {
        let reply = receive(socket, id)?;
        transcript.update(&reply.payload)?;
        if reply.kind == "SessionFinished" {
            return (!transcript.text.is_empty())
                .then_some(transcript.text)
                .ok_or(INVALID);
        }
    }
    Err(INVALID)
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
