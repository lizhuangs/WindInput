use super::*;

// 连续长句可能在同一段号内切换时间窗口，只给尾段发送结束标记。
#[test]
fn keeps_previous_window_until_the_tail_is_confirmed() {
    let mut transcript = Transcript::default();
    for (start, end, text) in [
        (0.09, 36.539, "明天开会，上海的朋友"),
        (0.09, 37.179, "明天开会，上海的朋友坐火车。"),
        (37.072, 75.548, "民间"),
        (36.983, 76.828, "明天到"),
    ] {
        feed(
            &mut transcript,
            json!([{"index":0,"start_time":start,
            "end_time":end,"text":text,"is_interim":true}]),
        )
        .unwrap();
    }
    assert!(transcript.text.is_empty());
    assert_eq!(transcript.preview, "明天开会，上海的朋友坐火车。明天到");
    feed(
        &mut transcript,
        json!([{"index":0,"start_time":36.535,"end_time":80.27,
        "text":"明天到站。","is_interim":false,"is_vad_finished":true}]),
    )
    .unwrap();
    assert_eq!(transcript.text, "明天开会，上海的朋友坐火车。明天到站。");
}

fn feed(transcript: &mut Transcript, rows: Value) -> Result<()> {
    transcript.update(&serde_json::to_vec(&json!({"results":rows}))?)
}

// 同一时间窗允许整段改写和缩短，预览不能将临时错字带入最终稿。
#[test]
fn replaces_draft_after_a_pause() {
    let mut transcript = Transcript::default();
    feed(
        &mut transcript,
        json!([
            {"index":0,"text":"你好。","is_interim":false,"is_vad_finished":true},
            {"index":1,"start_time":7.1,"end_time":8.3,"text":"民间民间去","is_interim":true}
        ]),
    )
    .unwrap();
    assert_eq!(transcript.preview, "你好。民间民间去");
    feed(
        &mut transcript,
        json!([{"index":1,"start_time":7.2,"end_time":9.0,
        "text":"明天去。","is_interim":false,"is_vad_finished":true}]),
    )
    .unwrap();
    assert_eq!(transcript.text, "你好。明天去。");
}

// 预览和最终结果共用单行管道，跨段拼接后也要限制总字节数。
#[test]
fn bounds_preview_frames() {
    let mut transcript = Transcript::default();
    assert!(
        feed(
            &mut transcript,
            json!([{"index":0,"text":"草稿\nfinal 伪造","is_interim":true}])
        )
        .is_err()
    );
    assert!(
        feed(
            &mut transcript,
            json!([
                {"index":0,"text":"字".repeat(21000),"is_interim":false,"is_vad_finished":true},
                {"index":1,"text":"词".repeat(1000),"is_interim":true}
            ])
        )
        .is_err()
    );
}

// 同一段的复核只改该段，不能覆盖后续段或把初稿拼两次。
#[test]
fn corrects_one_segment_without_losing_others() {
    let mut transcript = Transcript::default();
    feed(
        &mut transcript,
        json!([
            {"index":0,"text":"民间","is_interim":false,"is_vad_finished":true},
            {"index":1,"text":"开会。","is_interim":false,"is_vad_finished":true},
            {"index":0,"text":"明天","extra":{"nonstream_result":true}},
            {"index":0,"text":"民间","is_interim":true}
        ]),
    )
    .unwrap();
    assert_eq!(transcript.text, "明天开会。");
}

// 重发同一段要去重，用户在不同段重复相同的话要保留。
#[test]
fn repeated_phrases_have_distinct_indices() {
    let mut transcript = Transcript::default();
    for index in [0, 0, 1] {
        feed(
            &mut transcript,
            json!([{
                "index":index,"text":"好的。","is_interim":false,"is_vad_finished":true
            }]),
        )
        .unwrap();
    }
    assert_eq!(transcript.text, "好的。好的。");
}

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
