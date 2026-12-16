use super::*;
use std::io::Cursor;
use tungstenite::protocol::Role;

/// 设置页的相对路径不能被解释为进程工作目录下的授权文件。
#[test]
fn capture_rejects_relative_session_path() {
    assert!(Session::for_capture_at(std::path::Path::new("relative.json")).is_err());
}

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

// 过期、路径错误、损坏的会话均不能发起联网请求。
#[test]
fn invalid_or_expired_session_fails_closed() {
    assert!(Session::from_path(std::path::Path::new("relative.json")).is_err());
    let mut file = tempfile::NamedTempFile::new().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .unwrap();
    }
    file.write_all(br#"{"aid":"1","device_id":"2","token":"fixture","expires_at":1}"#)
        .unwrap();
    assert_eq!(Session::from_path(file.path()).err(), Some(EXPIRED));
    file.as_file_mut().set_len(0).unwrap();
    std::io::Seek::rewind(file.as_file_mut()).unwrap();
    file.write_all(br#"{"aid":"1","device_id":"2","token":"fixture","expires_at":4102444800}"#)
        .unwrap();
    assert!(Session::from_path(file.path()).is_ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))
            .unwrap();
        assert_eq!(
            Session::from_path(file.path()).err(),
            Some("Voice session file must be private")
        );
    }
    assert!(
        Session::parse(br#"{"aid":"1","device_id":"2","token":"fixture","expires_at":"never"}"#)
            .is_err()
    );
    let mut session = fixture();
    session.expires_at = Some(1);
    assert_eq!(session.verify(), Err(EXPIRED));
    assert_eq!(session.recognize(&[0; 640]), Err(EXPIRED));
}

// 只允许固定错误进入诊断信息，避免透出响应头和正文。
#[test]
fn handshake_failures_are_redacted() {
    for (code, expected) in [(401, REJECTED), (403, REJECTED), (503, NETWORK)] {
        let response = tungstenite::http::Response::builder()
            .status(code)
            .header("x-request-id", "private")
            .body(Some(b"private".to_vec()))
            .unwrap();
        assert_eq!(
            handshake_error(&tungstenite::Error::Http(Box::new(response))),
            expected
        );
    }
}

fn sent_methods(client: WebSocket<MockStream>) -> Vec<String> {
    let input = Cursor::new(client.into_inner().output);
    let mut server = WebSocket::from_raw_socket(
        MockStream {
            input,
            output: vec![],
        },
        Role::Server,
        None,
    );
    let mut methods = Vec::new();
    while let Ok(frame) = server.read() {
        let cmd = Command::decode(frame.into_data()).unwrap();
        assert!(cmd.audio.is_empty());
        methods.push(cmd.method);
    }
    methods
}

// 仅验证授权时不发静音帧，拒绝时不发录音或重试。
#[test]
fn verification_and_rejection_never_upload_audio() {
    let mut socket = with_responses(vec![reply("TaskStarted", ""), reply("SessionStarted", "")]);
    assert!(exchange(&mut socket, &fixture(), None, "test").is_ok());
    assert_eq!(
        sent_methods(socket),
        ["StartTask", "StartSession", "FinishSession"]
    );
    for input in [None, Some(&[1; 640][..])] {
        let mut socket = with_responses(vec![reply("TaskStarted", ""), reply("Result", "")]);
        assert_eq!(
            exchange(&mut socket, &fixture(), input, "test"),
            Err(INVALID)
        );
        assert_eq!(sent_methods(socket), ["StartTask", "StartSession"]);
        let mut socket = with_responses(vec![reply("TaskFailed", "private")]);
        assert_eq!(
            exchange(&mut socket, &fixture(), input, "test"),
            Err(REJECTED)
        );
        assert_eq!(sent_methods(socket), ["StartTask"]);
        let mut socket = with_responses(vec![
            reply("TaskStarted", ""),
            reply("SessionFailed", "private"),
        ]);
        assert_eq!(
            exchange(&mut socket, &fixture(), input, "test"),
            Err(REJECTED)
        );
        assert_eq!(sent_methods(socket), ["StartTask", "StartSession"]);
    }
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
    check_round_trip(&[1; 1282]);
}

// 合成样本由测试环境提供，不打包进仓库。
fn synthetic_pcm() -> Vec<u8> {
    let path = std::env::var_os("WIND_VOICE_TEST_PCM").expect("Missing synthetic PCM path");
    let mut pcm = vec![];
    std::fs::File::open(path)
        .unwrap()
        .take(32000 * 60 + 1)
        .read_to_end(&mut pcm)
        .unwrap();
    assert!((640..=32000 * 60).contains(&pcm.len()) && pcm.len().is_multiple_of(2));
    pcm
}

#[test]
#[ignore = "requires a local synthetic S16LE sample"]
fn synthetic_offline_round_trip() {
    check_round_trip(&synthetic_pcm());
}

// 只有显式启用联网且提供外部授权时才允许发合成样本，不打印结果。
#[test]
#[ignore = "sends synthetic speech to the selected provider with an authorized session"]
fn synthetic_online_transcription() {
    assert!(std::env::var("WIND_VOICE_ALLOW_ONLINE_SYNTHETIC").as_deref() == Ok("1"));
    let pcm = synthetic_pcm();
    let mut stream = Session::for_capture().unwrap().start_stream().unwrap();
    for chunk in pcm.chunks(FRAME_BYTES * 2) {
        stream.push(chunk).unwrap();
        std::thread::sleep(Duration::from_millis(40));
    }
    stream.stop().unwrap();
    let text = stream.finish().unwrap();
    assert!(
        ["你好", "星期", "语音"]
            .iter()
            .all(|word| text.contains(word))
    );
}

fn check_round_trip(pcm: &[u8]) {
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
        exchange(&mut client, &fixture(), Some(pcm), "test").unwrap(),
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
    let frames = pcm.len().div_ceil(640).max(2);
    let expected = [("StartTask", 0), ("StartSession", 0), ("TaskRequest", 1)]
        .into_iter()
        .chain(std::iter::repeat_n(("TaskRequest", 3), frames - 2))
        .chain([("TaskRequest", 9), ("FinishSession", 0)]);
    for (method, frame) in expected {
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
    assert!(server.read().is_err());
}

// 单帧多段、跨帧累计和结束帧中的末段都只能提交一次。
#[test]
fn merges_confirmed_segments_across_replies() {
    let confirmed = |text: &str| json!({"text":text,"is_interim":false,"is_vad_finished":true});
    let mut socket = with_responses(vec![
        reply("TaskStarted", ""),
        reply("SessionStarted", ""),
        reply("Result", &json!({"results":[confirmed("你好"),confirmed("你好，Wind")]}).to_string()),
        reply("Result", &json!({"results":[confirmed("Input"),confirmed("Input"),{"text":"临时","is_interim":true}]}).to_string()),
        reply("SessionFinished", &json!({"results":[confirmed("。")]}).to_string()),
    ]);
    assert_eq!(
        exchange(&mut socket, &fixture(), Some(&[0; 640]), "test"),
        Ok("你好，Wind Input。".into())
    );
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
        assert!(exchange(&mut socket, &fixture(), Some(&[0; 2]), "test").is_err());
    }
    let mut socket = with_responses(vec![reply("TaskStarted", "")]);
    assert!(exchange(&mut socket, &fixture(), Some(&[0; 640]), "different").is_err());
}

// 确认片段拼接后也受上屏长度限制，错误不能被后续片段覆盖。
#[test]
fn validates_entire_transcript() {
    let row = |text: &str| json!({"text":text,"is_interim":false,"is_vad_finished":true});
    for rows in [
        vec![row("bad\n"), row("good")],
        vec![row(&"a".repeat(65535)), row("x")],
    ] {
        let payload = json!({"results":rows});
        assert_eq!(
            Transcript::default().update(&payload.to_string()),
            Err(INVALID)
        );
    }
}

// 整段复核稿取代先前的分段稿，迟到的分段结果不能覆盖复核稿。
#[test]
fn nonstream_result_supersedes_segments() {
    let mut transcript = Transcript::default();
    let segment = r#"{"results":[{"text":"初稿","is_interim":false,"is_vad_finished":true}]}"#;
    transcript.update(segment).unwrap();
    transcript
        .update(r#"{"results":[{"text":"复核稿","extra":{"nonstream_result":true}}]}"#)
        .unwrap();
    transcript.update(segment).unwrap();
    assert_eq!(transcript.text, "复核稿");
}

#[test]
fn rejects_unsafe_text_and_mixed_interim_flags() {
    for text in ["", " ", "x\n", "\t", "\x7f", &"x".repeat(65537)] {
        let payload = json!({"results":[{"text":text,"extra":{"nonstream_result":true}}]});
        assert_eq!(
            Transcript::default().update(&payload.to_string()),
            Err(INVALID)
        );
    }
    let mixed =
        r#"{"results":[{"text":"a","is_interim":false},{"text":"b","is_vad_finished":true}]}"#;
    let mut transcript = Transcript::default();
    transcript.update(mixed).unwrap();
    assert!(transcript.text.is_empty());
}

// 单密钥模式和自定义网关共用同一握手，端口和资源 ID 由用户配置。
#[test]
fn cloud_volc_api_key_handshake() {
    let endpoint = "wss://speech.example.org:8443/sauc";
    let session = Session::cloud(
        endpoint.into(),
        "fixture".into(),
        "custom-resource".into(),
        Some(String::new()),
    )
    .unwrap();
    let request = session.handshake().unwrap();
    assert_eq!(request.uri(), endpoint);
    assert_eq!(request.headers()["X-Api-Resource-Id"], "custom-resource");
    assert_eq!(request.headers()["X-Api-Key"], "fixture");
    assert!(request.headers()["X-Api-Key"].is_sensitive());
}
