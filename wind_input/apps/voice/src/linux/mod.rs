mod account;
mod capture;
mod protocol;

use account::{AGENT, AID, Account};
use anyhow::{Context, Result, bail, ensure};
use capture::Frame;
use prost::Message as _;
use protocol::{Reply, Request, Transcript};
use std::io::{ErrorKind, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket, client::IntoClientRequest, stream::MaybeTlsStream};
use uuid::Uuid;

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn connect(account: &Account) -> Result<Socket> {
    let url = format!(
        "wss://frontier-audio-ime-ws.doubao.com/ocean/api/v1/ws?aid={AID}&device_id={}",
        account.device_id
    );
    let mut req = url.into_client_request()?;
    let headers = req.headers_mut();
    headers.insert("User-Agent", AGENT.parse()?);
    headers.insert("proto-version", "v2".parse()?);
    headers.insert("x-custom-keepalive", "true".parse()?);
    let (mut ws, _) = tungstenite::connect(req)?;
    let MaybeTlsStream::Rustls(stream) = ws.get_mut() else {
        bail!("TLS required")
    };
    stream.sock.set_nodelay(true)?;
    stream
        .sock
        .set_read_timeout(Some(Duration::from_secs(10)))?;
    stream
        .sock
        .set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(ws)
}

fn receive(ws: &mut Socket) -> Result<Option<Reply>> {
    match ws.read() {
        Ok(Message::Binary(bytes)) => Ok(Some(Reply::decode(bytes)?)),
        Ok(Message::Ping(_) | Message::Pong(_)) => Ok(None),
        Err(tungstenite::Error::Io(e))
            if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Ok(None)
        }
        _ => bail!("Stream closed"),
    }
}

fn send(ws: &mut Socket, req: Request) -> Result<()> {
    ws.send(Message::binary(req.encode_to_vec()))?;
    Ok(())
}

fn session(
    account: &Account,
    input: &Receiver<Frame>,
    frames: &mut Vec<Frame>,
) -> Result<Option<String>> {
    let mut ws = connect(account)?;
    let id = Uuid::new_v4().to_string();
    let mut transcript = Transcript::default();
    let preview = std::env::var("WIND_VOICE_PREVIEW").as_deref() == Ok("1");
    let mut displayed = String::new();
    let mut index = 0;
    let mut finished = false;
    let mut streaming = false;
    let start = account::now();
    let deadline = Instant::now() + Duration::from_secs(85);
    send(&mut ws, Request::control(&id, account, "StartTask"))?;
    while Instant::now() < deadline {
        if streaming && !finished {
            if frames.len() == index {
                frames.push(input.recv().context("Recording failed")?);
            }
            let frame = &frames[index];
            send(
                &mut ws,
                Request::audio(
                    &id,
                    &frame.data,
                    start + index as u64 * 20,
                    index,
                    frame.last,
                ),
            )?;
            index += 1;
            if frame.last {
                send(&mut ws, Request::control(&id, account, "FinishSession"))?;
                finished = true;
            }
        }
        let Some(reply) = receive(&mut ws)? else {
            continue;
        };
        match reply.event.as_str() {
            "TaskStarted" => send(&mut ws, Request::control(&id, account, "StartSession"))?,
            "SessionStarted" => {
                streaming = true;
                if let MaybeTlsStream::Rustls(stream) = ws.get_mut() {
                    stream
                        .sock
                        .set_read_timeout(Some(Duration::from_millis(4)))?;
                }
            }
            "TaskFailed" | "SessionFailed" => {
                if !transcript.received && reply.reason.contains("service discovery failure") {
                    return Ok(None);
                }
                bail!("Recognition failed");
            }
            "SessionFinished" => {
                ensure!(finished && !transcript.text.is_empty());
                return Ok(Some(transcript.text));
            }
            _ => {
                transcript.update(&reply.data)?;
                if preview && !finished && displayed != transcript.preview {
                    let mut out = std::io::stdout().lock();
                    writeln!(out, "partial {}", transcript.preview)?;
                    out.flush()?;
                    displayed.clone_from(&transcript.preview);
                }
            }
        }
    }
    bail!("Recognition timed out")
}

pub fn run() -> Result<()> {
    let dir = account::directory()?;
    let _lock = account::acquire(&dir)?;
    let (sender, input) = mpsc::channel();
    let _capture = capture::start(sender)?;
    let account = account::load(&dir)?;
    let mut frames = Vec::new();
    // 仅服务发现失败且未收到转写时重试，复用本次录音和同一设备身份。
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(150 * attempt));
        }
        if let Some(text) = session(&account, &input, &mut frames)? {
            let mut out = std::io::stdout().lock();
            write!(out, "final {text}")?;
            out.flush()?;
            return Ok(());
        }
    }
    bail!("No route")
}
