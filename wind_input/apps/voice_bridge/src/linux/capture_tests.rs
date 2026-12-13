use super::*;

// 只认活跃的豆包音频流，不能拿其它应用的录音当作就绪。
#[test]
fn detects_active_stream() {
    for raw in [
        "[]",
        r#"[{"properties":{"application.name":"other"}}]"#,
        r#"[{"properties":{"application.name":"ImeService.exe"},"corked":true}]"#,
    ] {
        assert!(!active(raw.as_bytes()).unwrap());
    }
    assert!(
        active(br#"[{"properties":{"application.name":"ImeService.exe"},"corked":false}]"#)
            .unwrap()
    );
    assert!(active(b"{}").is_err());
}

// 未确认、空白、多行、无效编码和超长内容均不能上屏。
#[test]
fn accepts_only_one_final_line() {
    assert!(validate("final 清风".as_bytes()).is_ok());
    assert!(validate(format!("final {}", "x".repeat(65536)).as_bytes()).is_ok());
    assert!(validate(format!("final {}", "x".repeat(65537)).as_bytes()).is_err());
    for bad in [
        b"".as_slice(),
        b"partial ab",
        b"final  ",
        b"final a\nfinal b",
        b"final a\x00b",
        b"final \xff",
        b"final a\tb",
        b"final a\x1bb",
        b"final a\x7fb",
    ] {
        assert!(validate(bad).is_err());
    }
}

// 子进程只输出半行时也要遵守截止时间。
#[test]
fn partial_reply_cannot_hang() {
    let mut child = Process::piped(quiet("sh").args(["-c", "printf f; exec sleep 5"])).unwrap();
    let start = Instant::now();
    assert!(
        child
            .read(start + Duration::from_millis(150), 64, true, false)
            .is_err()
    );
    assert!(start.elapsed() < Duration::from_secs(2));
}

// 启动确认与最终结果共用一根管道，不能吞掉下一段。
#[test]
fn keeps_final_after_ready() {
    let mut child = Process::piped(quiet("printf").arg("host_focus=ready\r\nfinal ok")).unwrap();
    assert_eq!(
        child.read(deadline(2), 64, true, false).unwrap(),
        b"host_focus=ready\r\n"
    );
    assert_eq!(
        child.read(deadline(2), 64, false, false).unwrap(),
        b"final ok"
    );
    assert!(child.wait(deadline(1)).unwrap().success());
}
