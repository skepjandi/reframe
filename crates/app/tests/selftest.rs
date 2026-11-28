#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Starts the real editor window offscreen with `--selftest`: it loads `main.qml`, which quits
/// once it has been created. Any QML warning or error in the log fails the test.
#[test]
fn the_editor_window_loads_without_qml_warnings() {
    // Referencing the library makes the test binary link the generated Qt glue it depends on.
    assert!(
        !reframe_app::state::EditorState::new()
            .snapshot_json()
            .is_empty()
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_reframe-app"))
        .arg("--selftest")
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("the window did not quit in time");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let output = child.wait_with_output().unwrap();

    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "exit {:?}\n{log}", output.status);
    assert!(!log.contains("qml:"), "QML printed a warning:\n{log}");
    assert!(!log.contains("Error"), "the log has an error:\n{log}");
}
