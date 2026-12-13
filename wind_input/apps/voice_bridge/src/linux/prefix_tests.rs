use super::*;
use std::os::unix::fs::symlink;

// 仅解包成功且注册失败的已知组合可继续，不能忽略其它安装错误。
#[test]
fn only_allows_known_registration_failure() {
    let log = b"Installation process succeeded.\r\nstep=register_new_tsf result=fail reason=helper_exit_1\r\n";
    assert!(registration_failed(Some(4), log));
    assert!(!registration_failed(Some(1), log));
    assert!(!registration_failed(None, log));
    assert!(!registration_failed(
        Some(4),
        b"Installation process succeeded.\nstep=register_new_tsf result=fail reason=helper_exit_10"
    ));
    assert!(!registration_failed(
        Some(4),
        b"Installation process succeeded."
    ));
    assert!(!registration_failed(
        Some(4),
        b"step=register_new_tsf result=fail reason=helper_exit_1"
    ));
}

// 安装器只能执行已验证的副本，不能按扩展名信任任意程序。
#[test]
fn rejects_unknown_installer() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("setup.exe");
    fs::write(&source, b"unknown").unwrap();
    assert!(verify_digest(&source, INSTALLER_SHA256).is_err());
}

// 前缀不能放进待复制的目录，路径经过链接也不能递归复制自己。
#[test]
fn prevents_recursive_copy() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let alias = dir.path().join("alias");
    fs::create_dir(&app).unwrap();
    symlink(&app, &alias).unwrap();
    assert!(create_prefix(&alias.join("prefix"), &app).is_err());
    assert!(!app.join("prefix").exists());
    let prefix = dir.path().join("prefix");
    create_prefix(&prefix, &app).unwrap();
    assert!(create_prefix(&prefix, &app).is_err());
}

// 复制子目录，拒绝符号链接，避免带入版本目录之外的数据。
#[test]
fn copies_only_regular_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let dest = dir.path().join("dest");
    fs::create_dir_all(app.join("files")).unwrap();
    fs::write(app.join("files/test"), "ok").unwrap();
    copy_tree(&app, &dest).unwrap();
    assert_eq!(fs::read(dest.join("files/test")).unwrap(), b"ok");
    symlink(&dest, app.join("link")).unwrap();
    assert!(copy_tree(&app, &dir.path().join("other")).is_err());
}
