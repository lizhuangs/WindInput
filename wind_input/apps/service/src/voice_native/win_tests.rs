use super::*;

#[test]
fn rejects_missing_or_invalid_mapping_before_capture() {
    assert!(!run(&[]));
    assert!(!run(&["--tsf-map".into(), "0".into()]));
    assert!(!run(&["--tsf-map".into(), u32::MAX.to_string()]));
    assert!(!run(&["--unknown".into(), "3".into()]));
}

// 模拟驱动通知。缓冲区未归还时不能读，归还后只能读一次。
#[test]
fn consumes_returned_buffers_once() {
    let done: Box<[_]> = (0..2).map(|_| AtomicBool::new(false)).collect();
    let mut pcm = vec![1, 2, 3, 4];
    let headers = pcm
        .chunks_mut(2)
        .zip(&done)
        .map(|(data, flag)| WAVEHDR {
            lpData: windows::core::PSTR(data.as_mut_ptr()),
            dwBufferLength: 2,
            dwBytesRecorded: 2,
            dwUser: ptr::from_ref(flag) as usize,
            ..Default::default()
        })
        .collect();
    let mut mic = Microphone {
        device: HWAVEIN::default(),
        headers,
        _pcm: pcm,
        done,
        next: 0,
    };
    let mut out = Vec::new();
    let mut collect = |bytes: &[u8]| {
        out.extend_from_slice(bytes);
        Some(())
    };
    assert!(!mic.ready());
    mic.drain(&mut collect).unwrap();
    for i in 0..2 {
        let header = ptr::from_ref(&mic.headers[i]);
        // SAFETY: 头、音频和标志均由测试对象持有。
        unsafe { recorded(mic.device, MM_WIM_DATA, 0, header as usize, 0) };
        mic.drain(&mut collect).unwrap();
        mic.drain(&mut collect).unwrap();
        assert_eq!(mic.next, i + 1);
    }
    assert_eq!(out, [1, 2, 3, 4]);
}

// 只检查本地 PCM 长度，不写入文件或上传。
#[test]
#[ignore = "uses the default microphone for two seconds"]
fn microphone_returns_samples_on_stop() {
    let mic = Microphone::start().expect("open microphone");
    thread::sleep(Duration::from_secs(2));
    assert!(mic.ready());
    let mut count = 0;
    mic.finish(|bytes| {
        count += bytes.len();
        Some(())
    })
    .expect("return recorded PCM");
    assert!((3200..MAX_PCM).contains(&count));
}
