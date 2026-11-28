#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

fn reframe(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_reframe"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn new_then_info_round_trips_a_project() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("demo.reframe");
    let folder_arg = folder.to_str().unwrap();

    let created = reframe(&[
        "new",
        folder_arg,
        "--name",
        "Demo",
        "--size",
        "1920x1080",
        "--fps",
        "30000/1001",
    ]);
    assert!(created.status.success(), "{created:?}");
    assert!(folder.join("project.json").is_file());
    assert!(folder.join("media").is_dir());
    assert!(!folder.join("project.json.part").exists());

    let info = reframe(&["info", folder_arg]);
    assert!(info.status.success(), "{info:?}");
    let text = String::from_utf8(info.stdout).unwrap();
    assert!(text.contains("name:     Demo"), "{text}");
    assert!(text.contains("1920x1080 @ 30000/1001 fps"), "{text}");
    assert!(text.contains("clips:    0"), "{text}");
}

#[test]
fn new_refuses_to_overwrite_and_bad_frame_rates() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("p");
    let folder_arg = folder.to_str().unwrap();
    assert!(reframe(&["new", folder_arg]).status.success());

    let again = reframe(&["new", folder_arg]);
    assert_eq!(again.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));

    let other = tmp.path().join("q");
    let bad = reframe(&["new", other.to_str().unwrap(), "--fps", "11"]);
    assert!(!bad.status.success());
    assert!(!other.exists());
}

#[test]
fn info_rejects_a_corrupt_project() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("project.json"), "{ not json").unwrap();
    let out = reframe(&["info", tmp.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not valid"));
}
