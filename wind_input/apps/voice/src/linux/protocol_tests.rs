use super::*;

// 服务端既可累计返回整句，也可逐段确认，保留英文词间空格。
#[test]
fn combines_confirmed_segments() {
    let mut transcript = Transcript::default();
    for text in ["你好", "你好，Wind", "Input", "你好，Wind Input。"] {
        let data = json!({"results":[{
            "text":text, "is_interim":false, "is_vad_finished":true
        }]});
        transcript
            .update(&serde_json::to_vec(&data).unwrap())
            .unwrap();
    }
    assert_eq!(transcript.text, "你好，Wind Input。");
}

// 区分首帧、连续帧与结束帧，避免服务端漏掉最后一段。
#[test]
fn encodes_audio_sequence() {
    for (index, state) in [1, 3, 9].into_iter().enumerate() {
        let request = Request::audio("test", &[1, 2], 20 * index as u64, index, index == 2);
        let decoded = Request::decode(request.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.state, state);
        assert_eq!(decoded.audio, [1, 2]);
    }
}
