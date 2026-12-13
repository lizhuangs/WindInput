use super::*;
use std::io::Cursor;
use tungstenite::protocol::Role;

#[derive(Default)]
struct MockStream {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
}

impl Read for MockStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for MockStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.output.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn with_responses(messages: Vec<Message>) -> WebSocket<MockStream> {
    let mut server = WebSocket::from_raw_socket(MockStream::default(), Role::Server, None);
    for message in messages {
        server.send(message).unwrap();
    }
    let input = Cursor::new(server.into_inner().output);
    WebSocket::from_raw_socket(
        MockStream {
            input,
            output: vec![],
        },
        Role::Client,
        None,
    )
}

fn fixture() -> Session {
    Session::parse(br#"{"aid":"1","device_id":"2","token":"fixture"}"#).unwrap()
}

fn reply(kind: &str, payload: &str) -> Message {
    Message::binary(
        Reply {
            id: "test".into(),
            kind: kind.into(),
            payload: payload.into(),
        }
        .encode_to_vec(),
    )
}

#[test]
fn session_is_validated_before_capture() {
    for invalid in [
        r#"{}"#,
        r#"{"aid":"1&","device_id":"2","token":"x"}"#,
        r#"{"aid":"1","device_id":"2","token":""}"#,
    ] {
        assert!(Session::parse(invalid.as_bytes()).is_err());
    }
    assert!(Session::parse(&vec![0; 16385]).is_err());
    let handshake = fixture().handshake().unwrap();
    assert_eq!(
        handshake.uri().host(),
        Some("frontier-audio-ime-ws.doubao.com")
    );
    assert_eq!(handshake.headers()["proto-version"], "v2");
    assert!(!handshake.uri().to_string().contains("fixture"));
    for pcm in [vec![], vec![1], vec![0; 32000 * 60 + 2]] {
        assert_eq!(fixture().recognize(&pcm), Err("Invalid PCM recording"));
    }
}

// 用内存 WebSocket 逐帧解码，保证首尾标记和音频格式与会话声明一致。
#[test]
fn audio_and_final_result_round_trip() {
    let mut client = with_responses(vec![
        reply("TaskStarted", ""),
        reply("SessionStarted", ""),
        reply(
            "Result",
            r#"{"results":[{"text":"early","is_interim":true}]}"#,
        ),
        reply(
            "Result",
            r#"{"results":[{"text":"first","is_interim":false,"is_vad_finished":true}]}"#,
        ),
        reply(
            "Result",
            r#"{"results":[{"text":"最终","extra":{"nonstream_result":true}}]}"#,
        ),
        reply("SessionFinished", ""),
    ]);
    assert_eq!(
        exchange(&mut client, &fixture(), &[1; 1282], "test").unwrap(),
        "最终"
    );
    let input = Cursor::new(client.into_inner().output);
    let mut server = WebSocket::from_raw_socket(
        MockStream {
            input,
            output: vec![],
        },
        Role::Server,
        None,
    );
    let mut decoder = opus::Decoder::new(16000, Channels::Mono).unwrap();
    for (method, frame) in [
        ("StartTask", 0),
        ("StartSession", 0),
        ("TaskRequest", 1),
        ("TaskRequest", 3),
        ("TaskRequest", 9),
        ("FinishSession", 0),
    ] {
        let cmd = Command::decode(server.read().unwrap().into_data()).unwrap();
        assert_eq!(cmd.method, method);
        assert_eq!(cmd.id, "test");
        assert_eq!(cmd.frame, frame);
        if method == "StartSession" {
            let body: Value = serde_json::from_str(&cmd.payload).unwrap();
            assert_eq!(body["audio_info"]["format"], "speech_opus");
        }
        if frame != 0 {
            assert!(cmd.token.is_empty());
            assert_eq!(
                decoder.decode(&cmd.audio, &mut [0; 320], false).unwrap(),
                320
            );
        }
    }
}

#[test]
fn cannot_commit_partial_or_rejected_sessions() {
    for last in [
        reply("SessionFailed", ""),
        reply("SessionFinished", ""),
        Message::binary(vec![255]),
    ] {
        let mut socket = with_responses(vec![
            reply("TaskStarted", ""),
            reply("SessionStarted", ""),
            reply(
                "Result",
                r#"{"results":[{"text":"pending","is_interim":true}]}"#,
            ),
            last,
        ]);
        assert!(exchange(&mut socket, &fixture(), &[0; 2], "test").is_err());
    }
    let mut socket = with_responses(vec![reply("TaskStarted", "")]);
    assert!(exchange(&mut socket, &fixture(), &[0; 640], "different").is_err());
}

#[test]
fn rejects_unsafe_text_and_mixed_interim_flags() {
    for text in ["", " ", "x\n", "\t", "\x7f", &"x".repeat(65537)] {
        let payload = json!({"results":[{"text":text,"extra":{"nonstream_result":true}}]});
        assert_eq!(final_text(&payload.to_string()), Err(INVALID));
    }
    let mixed =
        r#"{"results":[{"text":"a","is_interim":false},{"text":"b","is_vad_finished":true}]}"#;
    assert_eq!(final_text(mixed), Ok(None));
}
