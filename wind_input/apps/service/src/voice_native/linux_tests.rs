use super::*;
use std::os::unix::net::UnixStream;

// 授权结束时只能为仍在等待的宿主打开麦克风。
#[test]
fn cancelled_during_authorization_does_not_start_capture() {
    let (control, mut host) = UnixStream::pair().unwrap();
    assert!(host_waiting(&control));
    host.write_all(b"cancel\n").unwrap();
    assert!(!host_waiting(&control));
    let (control, host) = UnixStream::pair().unwrap();
    drop(host);
    assert!(!host_waiting(&control));
}

// 模拟宿主和麦克风，只有完整停止命令才能交出录音。
fn simulate(command: &[u8], samples: &[u8]) -> Option<Vec<u8>> {
    let (control, mut host) = UnixStream::pair().unwrap();
    let (mic, mut writer) = UnixStream::pair().unwrap();
    let status = control.try_clone().unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| capture(control, mic, status));
        writer.write_all(samples).unwrap();
        host.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut ready = [0; 6];
        host.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"ready\n");
        host.write_all(command).unwrap();
        if command.is_empty() {
            drop(host);
        }
        worker.join().unwrap()
    })
}

#[test]
fn only_stop_releases_whole_pcm_samples() {
    assert_eq!(simulate(b"stop\n", &[1, 2]), Some(vec![1, 2]));
    assert_eq!(simulate(b"stop\n", &[1]), None);
}

#[test]
fn cancellation_or_host_exit_discards_recording() {
    for command in [b"cancel\n".as_slice(), b"", b"stop!"] {
        assert_eq!(simulate(command, &[1, 2]), None);
    }
}
