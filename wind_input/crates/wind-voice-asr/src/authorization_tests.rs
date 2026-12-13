use super::*;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

// 与真实会话目录保持相同的权限，不依赖开发机的 umask。
fn session_directory() -> tempfile::TempDir {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir().unwrap()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn issued(device: &str, token: &str, expiry: u64) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "aid":"1","device_id": device,"token": token,"expires_at":expiry,
        "refresh_token":"not-for-storage"
    }))
    .unwrap()
}

fn seed(path: &Path, expiry: u64) {
    fs::write(path, issued("2", "old", expiry)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
}

// 默认不自动申请，预检通过前不能留下可用文件或续期凭据。
#[test]
fn request_verifies_before_publishing() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    for action in [Action::Renew, Action::Capture] {
        assert!(manage(&path, action, |_| unreachable!(), |_| unreachable!()).is_err());
    }
    let issue = |operation: &str| {
        assert_eq!(operation, "request");
        Ok(issued("2", "first", now() + 600))
    };
    assert!(manage(&path, Action::Request, issue, |_| Err("rejected")).is_err());
    assert!(!path.exists());
    manage(&path, Action::Request, issue, |candidate| {
        assert!(!path.exists());
        assert_eq!(candidate.token, "first");
        Ok(())
    })
    .unwrap();
    assert_eq!(Session::from_path(&path).unwrap().token, "first");
    assert!(!fs::read_to_string(&path).unwrap().contains("refresh_token"));
    assert!(
        manage(
            &path,
            Action::Request,
            |_| unreachable!(),
            |_| unreachable!()
        )
        .is_err()
    );
}

// 显式启用免登录申请后，首次先验证、再落盘，重用时不重复签发。
#[test]
fn guest_capture_enrolls_once_before_opening_microphone() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    let issue = |operation: &str| {
        assert_eq!(operation, "guest");
        Ok(issued("2", "first", now() + 600))
    };
    let action = Action::GuestCapture;
    assert!(manage(&path, action, issue, |_| Err(crate::REJECTED)).is_err());
    assert!(!path.exists());
    let first = manage(&path, action, issue, |candidate| {
        assert!(!path.exists());
        assert_eq!(candidate.device, "2");
        Ok(())
    })
    .unwrap();
    assert_eq!(first.token, "first");
    let cached = manage(&path, action, |_| unreachable!(), |_| unreachable!()).unwrap();
    assert_eq!(cached.token, first.token);
    assert!(!fs::read_to_string(&path).unwrap().contains("refresh_token"));
    seed(&path, 1);
    let renewed = manage(
        &path,
        action,
        |operation| {
            assert_eq!(operation, "renew");
            Ok(issued("2", "renewed", now() + 600))
        },
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(renewed.token, "renewed");
}

// 免登录不能用重新登记覆盖损坏的会话，也不能覆盖预检期间写入的会话。
#[test]
fn guest_capture_preserves_existing_files_and_respects_lock() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    let action = Action::GuestCapture;
    let guard = lock(&path).unwrap();
    assert!(manage(&path, action, |_| unreachable!(), |_| unreachable!()).is_err());
    drop(guard);
    let result = manage(
        &path,
        action,
        |_| Ok(issued("2", "first", now() + 600)),
        |_| {
            fs::write(&path, "malformed").unwrap();
            Ok(())
        },
    );
    assert_eq!(result.err(), Some(SAVE));
    assert!(manage(&path, action, |_| unreachable!(), |_| unreachable!()).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "malformed");
}

// 录音前只在剩余时间不足时续期，手动续期可提前轮换。
#[test]
fn managed_rotation_respects_lifetime_and_explicit_action() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    for expiry in [1, now() + 30, now() + MARGIN] {
        seed(&path, expiry);
        let fresh = manage(
            &path,
            Action::Capture,
            |operation| {
                assert_eq!(operation, "renew");
                Ok(issued("2", "new", now() + 600))
            },
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(fresh.token, "new");
        let cached = manage(
            &path,
            Action::Capture,
            |_| unreachable!(),
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(cached.token, "new");
        manage(
            &path,
            Action::Renew,
            |_| Ok(issued("2", "next", now() + 1200)),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(Session::from_path(&path).unwrap().token, "next");
    }
}

// 身份变化、过期、响应损坏和服务端拒绝均不得损坏已有授权。
#[test]
fn invalid_or_rejected_rotations_preserve_old_file() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    let expiry = now() + 600;
    seed(&path, expiry);
    let original = fs::read(&path).unwrap();
    for data in [
        Err(FAILED),
        Ok(vec![0; MAX_SESSION + 1]),
        Ok(br#"{"aid":"1","device_id":"2","token":"new"}"#.to_vec()),
        Ok(issued("3", "new", expiry + 600)),
        Ok(issued("2", "old", expiry + 600)),
        Ok(issued("2", "new", expiry)),
        Ok(issued("2", "new", 1)),
        Ok(issued("2", "new", now() + 10)),
    ] {
        assert!(manage(&path, Action::Renew, |_| data, |_| unreachable!()).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
    }
    assert_eq!(
        manage(
            &path,
            Action::Renew,
            |_| Ok(issued("2", "new", expiry + 600)),
            |_| Err(crate::REJECTED)
        )
        .err(),
        Some(crate::REJECTED)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        manage(
            &path,
            Action::Renew,
            |_| Ok(issued("2", "new", expiry + 600)),
            |_| {
                seed(&path, expiry + 900);
                Ok(())
            }
        )
        .err(),
        Some(SAVE)
    );
    assert_eq!(
        Session::from_path(&path).unwrap().expires_at,
        Some(expiry + 900)
    );
}

// 多个听写子进程共用一个文件时，只允许一个发起续期。
#[test]
fn concurrent_renewal_does_not_invoke_the_provider_twice() {
    let dir = session_directory();
    let path = dir.path().join("session.json");
    seed(&path, 1);
    let _guard = lock(&path).unwrap();
    assert!(
        manage(
            &path,
            Action::Capture,
            |_| unreachable!(),
            |_| unreachable!()
        )
        .is_err()
    );
    assert!(
        manage(
            Path::new("relative.json"),
            Action::Request,
            |_| unreachable!(),
            |_| unreachable!()
        )
        .is_err()
    );
}

// 拒绝路径搜索，防止工作目录中的同名程序被意外启动。
#[test]
fn provider_requires_an_absolute_executable() {
    assert_eq!(
        invoke(Path::new("helper"), "request", Duration::from_secs(1)),
        Err(UNAVAILABLE)
    );
}

#[cfg(unix)]
#[test]
fn shared_writable_directory_is_rejected_before_issuance() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o770)).unwrap();
    let path = dir.path().join("session.json");
    assert!(
        manage(
            &path,
            Action::Request,
            |_| unreachable!(),
            |_| unreachable!()
        )
        .is_err()
    );
}
