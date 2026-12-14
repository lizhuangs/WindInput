use super::*;

/// 各版原生入口统一沿用独立长按开关，忽略旧会话文件。
#[test]
fn legacy_voice_backend() {
    for entry in [
        "NativeVoice=True",
        "VoiceMode=原生模式",
        "VoiceMode=社区豆包桥接",
        "VoiceMode=清风原生模式",
    ] {
        assert_eq!(
            legacy(&format!(
                "{entry}\nVoiceSessionFile=/a b=x\nNativeHold=True"
            )),
            (Some("native"), Some(true))
        );
    }
}

/// 明确选择跟随时不得再回退到旧布尔开关，忽略其他配置节。
#[test]
fn legacy_voice_follow_and_bridge() {
    assert_eq!(legacy("VoiceMode=桥接模式").0, Some("bridge"));
    assert_eq!(legacy("NativeVoice=False").0, Some("bridge"));
    assert_eq!(legacy("VoiceMode=跟随清风设置\nNativeVoice=True").0, None);
    assert_eq!(
        legacy("VoiceMode=清风原生模式\nVoiceSessionFile=/a b=x\nNativeHold=False"),
        (Some("native"), Some(false))
    );
    assert_eq!(
        legacy("VoiceSessionFile=relative\nNativeHold=True\n[other]\nVoiceMode=桥接模式"),
        (None, Some(true))
    );
}
