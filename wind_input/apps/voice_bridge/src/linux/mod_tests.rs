use super::*;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

// 多个 Wine 并存时，不可跨安装目录拼接启动器和服务。
#[test]
fn pairs_wine_and_server() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("partial");
    fs::create_dir(&first).unwrap();
    fixture(&first.join("wine64"), "exit 1");
    fixture(&dir.path().join("wineserver"), "exit 0");
    let paths = [first, dir.path().to_owned()];
    assert!(wine_pair(&paths).is_err());
    fixture(&dir.path().join("wine"), "exit 0");
    assert_eq!(
        wine_pair(&paths).unwrap(),
        (dir.path().join("wine"), dir.path().join("wineserver"))
    );
}

// 失败初始化不能改写现有目录或发布可用标记。
#[test]
fn protects_existing_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let host = root.join("host");
    fs::write(&host, "unchanged").unwrap();
    assert!(prefix::prepare(root, root, &host, &host, &host, false).is_err());
    assert_eq!(fs::read(host).unwrap(), b"unchanged");
    assert!(!root.join(prefix::MARKER).exists());
}

// 校验失败不能调用 Wine。
#[test]
fn rejects_wrong_build() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ImeService.exe"), b"unknown").unwrap();
    assert!(prefix::check_build(dir.path()).is_err());
}

// 通过子进程的标准输入验证控制帧与 EOF，避免修改测试进程的环境。
#[test]
fn control_frames() {
    if env::var_os("WIND_BRIDGE_CONTROL_TEST").is_some() {
        assert!(process::stop(1000).unwrap());
        return;
    }
    for bytes in [
        b"".as_slice(),
        b"cancel\n",
        b"stop",
        b"stop\nstop\n",
        b"stop\n",
    ] {
        let mut cmd = process::quiet(env::current_exe().unwrap());
        cmd.args(["--exact", "linux::tests::control_frames"])
            .env("WIND_BRIDGE_CONTROL_TEST", "1")
            .stdin(Stdio::piped());
        let mut child = process::Process::spawn(&mut cmd).unwrap();
        child.0.stdin.take().unwrap().write_all(bytes).unwrap();
        assert_eq!(
            child
                .wait(Instant::now() + Duration::from_secs(3))
                .unwrap()
                .success(),
            bytes == b"stop\n"
        );
    }
}

fn fixture(path: &std::path::Path, script: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

// 待机必须等显式启动，停止、断开和拼接的帧都不能触发录音。
#[test]
fn standby_requires_start() {
    if env::var_os("WIND_STANDBY_TEST").is_some() {
        assert!(process::start(200).unwrap());
        return;
    }
    for bytes in [
        b"".as_slice(),
        b"stop\n",
        b"start",
        b"start\nstop\n",
        b"start\n",
    ] {
        let mut cmd = process::quiet(env::current_exe().unwrap());
        cmd.args(["--exact", "linux::tests::standby_requires_start"])
            .env("WIND_STANDBY_TEST", "1")
            .stdin(Stdio::piped());
        let mut child = process::Process::spawn(&mut cmd).unwrap();
        child.0.stdin.take().unwrap().write_all(bytes).unwrap();
        assert_eq!(
            child
                .wait(Instant::now() + Duration::from_secs(2))
                .unwrap()
                .success(),
            bytes == b"start\n"
        );
    }
}

// 使用真实私有 Xvfb，模拟 Wine、麦克风状态和宿主输出，不访问用户桌面和音源。
#[test]
#[ignore = "requires Xvfb and xauth"]
fn private_desktop() {
    if let Some(root) = env::var_os("WIND_BRIDGE_FIXTURE") {
        let dir = PathBuf::from(root);
        let desktop = display::Desktop::start().unwrap();
        let result = capture::run(
            &dir,
            &dir,
            &dir.join("wine"),
            desktop,
            env::var("ACTION").unwrap() == "reuse",
        );
        assert_eq!(result.is_ok(), env::var("ACTION").unwrap() == "stop");
        return;
    }
    for action in ["reuse", "stop", "cancel", "early", "bad", "late", "timeout"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let warm = !matches!(action, "stop" | "early");
        let marker = root.join(capture::CAPTURE_READY);
        if warm {
            File::create_new(&marker).unwrap();
        }
        fixture(
            &root.join("wine"),
            r#"
case "$1" in
reg) exit 0;;
ImeService.exe)
    if [ ! -e service ]; then touch service; exit 1; fi
    exec sleep 30;;
C:/wine_host.exe)
    if [ ! -e host ]; then touch host; exit 3; fi
    if [ "$ACTION" = reuse ]; then
        test "$WIND_VOICE_REUSE" = 1
        for round in 1 2 3; do
            printf 'host_focus=standby\r\n'
            while [ ! -e send ]; do sleep 0.02; done
            rm send start focused
            printf 'final offline%s\r\n' "$round"
        done
        exit 0
    fi
    printf 'host_focus=ready\r\n'
    while [ ! -e send ]; do sleep 0.02; done
    printf 'final offline'
    if [ "$ACTION" = bad ]; then exit 1; fi;;
*) exit 2;;
esac"#,
        );
        fixture(
            &root.join("pactl"),
            r#"
cd "$WIND_BRIDGE_FIXTURE"
if [ "$ACTION" = reuse ] && [ ! -e start ]; then echo '[]'; exit; fi
if [ ! -e host ] || [ -e idle ] || [ "$ACTION" = timeout ]; then echo '[]'; exit; fi
if [ ! -e focused ]; then touch focused; echo '[]'; exit; fi
if [ -e send ]; then
    touch pending
    if [ "$ACTION" != late ]; then touch idle; fi
fi
echo '[{"properties":{"application.name":"ImeService.exe"},"corked":false}]'"#,
        );
        let mut cmd = Command::new(env::current_exe().unwrap());
        cmd.args([
            "--ignored",
            "--exact",
            "linux::tests::private_desktop",
            "--nocapture",
        ])
        .env(
            "PATH",
            env::join_paths([root, std::path::Path::new("/usr/bin")]).unwrap(),
        )
        .env("WIND_BRIDGE_FIXTURE", root)
        .env_remove("WIND_VOICE_SESSION_HOST")
        .env("ACTION", action)
        .stdin(Stdio::piped());
        let mut child = process::Process::piped(&mut cmd).unwrap();
        let started = Instant::now();
        let until = started + Duration::from_secs(15);
        let mut input = child.0.stdin.take().unwrap();
        if action == "reuse" {
            // 同一宿主连续返回不同结果，第三轮待机取消不应产生文本。
            for round in 1..=3 {
                loop {
                    let line = child.read(until, 256, true, false).unwrap();
                    if line == b"armed\n" {
                        break;
                    }
                    assert!(round == 1 && !line.is_empty() && line != b"ready\n");
                }
                if round == 3 {
                    break;
                }
                File::create(root.join("start")).unwrap();
                input.write_all(b"start\n").unwrap();
                assert_eq!(child.read(until, 256, true, false).unwrap(), b"ready\n");
                input.write_all(b"stop\n").unwrap();
                File::create(root.join("send")).unwrap();
                assert_eq!(
                    child.read(until, 256, true, false).unwrap(),
                    format!("final offline{round}\n").as_bytes()
                );
            }
            input.write_all(b"cancel\n").unwrap();
            let tail = child.read(until, 4096, false, false).unwrap();
            assert!(!String::from_utf8(tail).unwrap().contains("final "));
            assert!(child.wait(until).unwrap().success());
            continue;
        }
        if action == "timeout" {
            // 快速启动超时后只撤销标记，不通知前端已就绪。
            let out = child.read(until, 4096, false, false).unwrap();
            assert!(child.wait(until).unwrap().success());
            assert!(
                !String::from_utf8(out)
                    .unwrap()
                    .lines()
                    .any(|line| line == "ready")
            );
            assert!(!marker.exists());
            continue;
        }
        if action != "early" {
            // 模拟服务与宿主各重试一次，给进程调度留余量，防止焦点就绪后再次长等。
            let ready_by = if warm {
                started + Duration::from_secs(3)
            } else {
                until
            };
            loop {
                let line = child.read(ready_by, 256, true, false).unwrap();
                assert!(!line.is_empty(), "Missing ready for {action}");
                if line == b"ready\n" {
                    if !warm {
                        assert!(started.elapsed() >= Duration::from_secs(3));
                    }
                    break;
                }
            }
        }
        if matches!(action, "cancel" | "early") {
            input.write_all(b"cancel\n").unwrap();
        } else {
            input.write_all(b"stop\n").unwrap();
            File::create(root.join("send")).unwrap();
            if action == "late" {
                while !root.join("pending").exists() {
                    assert!(Instant::now() < until);
                    std::thread::sleep(Duration::from_millis(10));
                }
                input.write_all(b"cancel\n").unwrap();
            }
        }
        let out = child.read(until, 4096, false, false).unwrap();
        assert!(child.wait(until).unwrap().success(), "{action}");
        assert_eq!(marker.exists(), action != "early");
        assert_eq!(
            String::from_utf8(out).unwrap().contains("final offline"),
            action == "stop"
        );
        if action == "stop" {
            assert!(root.join("idle").exists());
        }
    }
}
