use super::*;
use crate::{Command, Reply, TimedStream, Timing, exchange_source};
use prost::Message as _;
use std::cell::Cell;
use std::net::{TcpListener, TcpStream};
use std::time::Instant;
use tungstenite::{Message, WebSocket, protocol::Role};

fn fixture() -> Session {
    Session::parse(br#"{"aid":"1","device_id":"2","token":"fixture"}"#).unwrap()
}

fn reply(socket: &mut WebSocket<TcpStream>, kind: &str, payload: &str) {
    socket
        .send(Message::binary(
            Reply {
                id: "test".into(),
                kind: kind.into(),
                payload: payload.into(),
            }
            .encode_to_vec(),
        ))
        .unwrap();
}

fn command(socket: &mut WebSocket<TcpStream>) -> Command {
    Command::decode(socket.read().unwrap().into_data()).unwrap()
}

fn loopback(session: Session) -> (VoiceStream, WebSocket<TcpStream>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let stream = VoiceStream::spawn(move |source| {
        let timing = Timing {
            deadline: Cell::new(Instant::now() + Duration::from_secs(3)),
            polling: Cell::new(false),
        };
        let stream = TcpStream::connect(addr).unwrap();
        let mut ws = WebSocket::from_raw_socket(
            TimedStream {
                stream,
                timing: &timing,
            },
            Role::Client,
            None,
        );
        exchange_source(&mut ws, &session, source, "test", &timing)
    })
    .unwrap();
    let (conn, _) = listener.accept().unwrap();
    conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let server = WebSocket::from_raw_socket(conn, Role::Server, None);
    (stream, server)
}

// 用回环 WebSocket 验证帧在 stop 前确实已上网，最终确认之前不能返回文字。
#[test]
fn live_round_trip() {
    let (mut stream, mut server) = loopback(fixture());
    assert_eq!(command(&mut server).method, "StartTask");
    reply(&mut server, "TaskStarted", "");
    assert_eq!(command(&mut server).method, "StartSession");
    reply(&mut server, "SessionStarted", "");
    stream.push(&[1; 639]).unwrap();
    stream.push(&[1; 643]).unwrap();
    let first = command(&mut server);
    assert_eq!(first.frame, 1);
    assert!(!first.audio.is_empty());
    // 服务端可以暂时无应答，客户端不能因等待第一帧回复而停止发送后续音频。
    assert_eq!(command(&mut server).frame, 3);
    reply(
        &mut server,
        "Result",
        r#"{"results":[{"text":"未确认","is_interim":true}]}"#,
    );
    reply(
        &mut server,
        "Result",
        r#"{"results":[{"text":"你好","is_interim":false,"is_vad_finished":true}]}"#,
    );
    stream.stop().unwrap();
    assert!(stream.stop().is_err());
    assert!(stream.push(&[0; 2]).is_err());
    assert_eq!(command(&mut server).frame, 9);
    assert_eq!(command(&mut server).method, "FinishSession");
    assert!(!stream.is_finished());
    reply(
        &mut server,
        "SessionFinished",
        r#"{"results":[{"text":"。","is_interim":false,"is_vad_finished":true}]}"#,
    );
    assert_eq!(stream.finish().unwrap(), "你好。");
}

// 只有明确停止才补最后的静音帧，单个采样也必须区分首尾。
#[test]
fn short_audio_and_invalid_lengths() {
    let mut stream = VoiceStream::spawn(|source| {
        let start = source.next(0)?;
        assert!(!start.last);
        assert_eq!(start.pcm[..4], [1, 2, 0, 0]);
        let end = source.next(1)?;
        assert!(end.last && end.pcm.iter().all(|b| *b == 0));
        Ok("ok".into())
    })
    .unwrap();
    assert!(stream.stop().is_err());
    stream.push(&[1]).unwrap();
    assert!(stream.stop().is_err());
    stream.push(&[2]).unwrap();
    stream.stop().unwrap();
    assert_eq!(stream.finish().unwrap(), "ok");
    let mut invalid = VoiceStream::spawn(|_| Ok("early".into())).unwrap();
    assert!(invalid.push(&vec![0; 32000 * 60 + 1]).is_err());
    assert!(invalid.finish().is_err());
}

// 连接积压时不阻塞采音线程。取消后连已入队的帧也不得继续发送。
#[test]
fn drop_cancels_backlog() {
    let (allow, wait) = sync_channel(0);
    let (done, observed) = sync_channel(0);
    let mut stream = VoiceStream::spawn(move |source| {
        wait.recv().unwrap();
        done.send(source.next(0).err()).unwrap();
        Err(CANCELLED)
    })
    .unwrap();
    assert!(stream.push(&vec![0; FRAME_BYTES * (QUEUE + 2)]).is_err());
    drop(stream);
    allow.send(()).unwrap();
    assert_eq!(
        observed.recv_timeout(Duration::from_secs(2)).unwrap(),
        Some(CANCELLED)
    );
}

// 授权已过期时不创建网络线程。
#[test]
fn expired_session_cannot_stream() {
    let mut session = fixture();
    session.expires_at = Some(1);
    assert!(matches!(session.start_stream(), Err(crate::EXPIRED)));
}

// 收尾前的服务端失败应打断录音，不得把已有的片段当作成功结果。
#[test]
fn early_rejection_is_not_a_final_result() {
    let stream = VoiceStream::spawn(|_| Err(crate::REJECTED)).unwrap();
    let start = Instant::now();
    while !stream.is_finished() {
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::yield_now();
    }
    assert_eq!(stream.finish(), Err(crate::REJECTED));
}

// FunASR 在停录前接收 PCM，同句确认覆盖旧值，结束事件才允许上屏。
#[test]
fn cloud_aliyun_live() {
    let session = Session::cloud(
        "wss://speech.example.org:8443/api".into(),
        "fixture".into(),
        "fun-asr-realtime".into(),
        None,
    )
    .unwrap();
    let request = session.handshake().unwrap();
    assert_eq!(request.uri().host(), Some("speech.example.org"));
    assert_eq!(request.headers()["authorization"], "Bearer fixture");
    let (mut stream, mut server) = loopback(session);
    let start: serde_json::Value =
        serde_json::from_str(server.read().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(start["payload"]["model"], "fun-asr-realtime");
    let event = |name: &str, id: u32, text: &str| {
        let event = serde_json::json!({
            "header":{"task_id":"test","event":name},
            "payload":{"output":{"sentence":{"sentence_id":id,"text":text,"sentence_end":true}}}
        });
        Message::text(event.to_string())
    };
    server.send(event("task-started", 0, "")).unwrap();
    stream.push(&[7; 3840]).unwrap();
    assert_eq!(server.read().unwrap(), Message::binary(vec![7; 3200]));
    server.send(event("result-generated", 0, "你好")).unwrap();
    stream.stop().unwrap();
    assert_eq!(server.read().unwrap(), Message::binary(vec![7; 640]));
    assert!(
        server
            .read()
            .unwrap()
            .to_text()
            .unwrap()
            .contains("finish-task")
    );
    server.send(event("result-generated", 0, "你好，")).unwrap();
    server.send(event("result-generated", 1, "世界。")).unwrap();
    server.send(event("task-finished", 0, "")).unwrap();
    assert_eq!(stream.finish().unwrap(), "你好，世界。");
}

// 火山首包携带配置，末包为负序号，整段终稿替换中间快照。
#[test]
fn cloud_volc_live() {
    use flate2::{Compression, read::GzDecoder, write::GzEncoder};
    use std::io::{Read, Write};
    let session = Session::cloud(
        "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async".into(),
        "fixture".into(),
        "volc.seedasr.sauc.duration".into(),
        Some("123".into()),
    )
    .unwrap();
    let request = session.handshake().unwrap();
    assert_eq!(request.uri().host(), Some("openspeech.bytedance.com"));
    assert_eq!(request.headers()["X-Api-App-Key"], "123");
    let (mut stream, mut server) = loopback(session);
    let response = |flags, text: &str| {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
        gzip.write_all(
            serde_json::json!({"result":{"text":text}})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        let data = gzip.finish().unwrap();
        let mut packet = vec![0x11, flags, 0x11, 0, 0, 0, 0, 1];
        packet.extend((data.len() as u32).to_be_bytes());
        packet.extend(data);
        Message::binary(packet)
    };
    let config = server.read().unwrap().into_data();
    assert_eq!(&config[..8], &[17, 17, 17, 0, 0, 0, 0, 1]);
    let start: serde_json::Value = serde_json::from_reader(GzDecoder::new(&config[12..])).unwrap();
    assert_eq!(start["audio"]["rate"], 16000);
    server.send(response(0x91, "")).unwrap();
    stream.push(&[3; 3840]).unwrap();
    let audio = server.read().unwrap().into_data();
    assert_eq!(&audio[4..8], &2i32.to_be_bytes());
    let mut pcm = Vec::new();
    GzDecoder::new(&audio[12..]).read_to_end(&mut pcm).unwrap();
    assert_eq!(pcm, vec![3; 3200]);
    server.send(response(0x91, "中间结果")).unwrap();
    stream.stop().unwrap();
    let last = server.read().unwrap().into_data();
    assert_eq!(last[1], 0x23);
    assert_eq!(&last[4..8], &(-3i32).to_be_bytes());
    server.send(response(0x93, "最终结果")).unwrap();
    assert_eq!(stream.finish().unwrap(), "最终结果");
}
