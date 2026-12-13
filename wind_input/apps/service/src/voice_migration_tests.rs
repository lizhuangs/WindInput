use super::*;

/// 旧版原生和清风原生是两个不同后端，跟随模式不能强制覆盖清风。
#[test]
fn legacy_voice_backend() {
    for entry in [
        "NativeVoice=True",
        "VoiceMode=原生模式",
        "VoiceMode=社区豆包桥接",
    ] {
        assert_eq!(legacy(entry).0, Some("community"));
    }
    assert_eq!(legacy("VoiceMode=桥接模式").0, Some("bridge"));
    assert_eq!(legacy("VoiceMode=跟随清风设置\nNativeVoice=True").0, None);
    assert_eq!(
        legacy("VoiceMode=清风原生模式\nVoiceSessionFile=/a b=x\nNativeHold=False"),
        (Some("native"), Some("/a b=x"), Some(false))
    );
    assert_eq!(
        legacy("VoiceSessionFile=relative\nNativeHold=True\n[other]\nVoiceMode=桥接模式"),
        (None, None, Some(true))
    );
}
