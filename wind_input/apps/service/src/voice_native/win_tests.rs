use super::*;

#[test]
fn rejects_missing_or_invalid_mapping_before_capture() {
    assert!(!run(&[]));
    assert!(!run(&["--tsf-map".into(), "0".into()]));
    assert!(!run(&["--tsf-map".into(), u32::MAX.to_string()]));
    assert!(!run(&["--unknown".into(), "3".into()]));
}

// 只检查本地 PCM 长度，不写入文件或上传。
#[test]
#[ignore = "uses the default microphone for two seconds"]
fn microphone_returns_samples_on_stop() {
    let mic = Microphone::start().expect("open microphone");
    thread::sleep(Duration::from_secs(2));
    assert!(mic.ready());
    let audio = mic.finish().expect("return recorded PCM");
    assert!(audio.len() >= 3200 && audio.len() < MAX_PCM);
}
