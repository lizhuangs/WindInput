use super::*;
use std::os::unix::fs::symlink;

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
