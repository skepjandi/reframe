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

/// Runs the scripted UI session offscreen: every component, the three layout classes, synthesized
/// mouse, touch, wheel and key input, accessibility, contrast, fonts, icons and timeline numbers.
/// The process exits with its failure count and prints one `UITEST` line per result.
#[test]
fn the_scripted_ui_session_passes() {
    assert!(
        !reframe_app::state::EditorState::new()
            .snapshot_json()
            .is_empty()
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_reframe-app"))
        .arg("--selftest-ui")
        .env("QT_QPA_PLATFORM", "offscreen")
        // Prevent frame-based touch compression from coalescing synthesized drag updates.
        .env("QML_NO_TOUCH_COMPRESSION", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(600);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("the UI session did not finish in time");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let failures: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("UITEST FAIL"))
        .collect();
    assert!(
        failures.is_empty() && output.status.success(),
        "exit {:?}\n{}",
        output.status,
        failures.join("\n")
    );
    assert!(
        stdout.contains("UITEST RESULT passed="),
        "no result line:\n{stdout}"
    );
}

/// Colours live in `Theme.qml` only: no other component may carry a hex colour literal.
#[test]
fn only_the_theme_holds_hex_colours() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Theme.qml defines the colours; the self-test files feed literal colours to the colour tools.
        let fixture = name.starts_with("Test") || name == "UiSelfTest.qml";
        if path.extension().is_none_or(|ext| ext != "qml") || name == "Theme.qml" || fixture {
            continue;
        }
        for (number, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let bytes = code.as_bytes();
            for (at, _) in code.match_indices('#') {
                let digits = bytes[at + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_hexdigit())
                    .count();
                if matches!(digits, 3 | 4 | 6 | 8) {
                    offenders.push(format!(
                        "{}:{}: {}",
                        path.display(),
                        number + 1,
                        line.trim()
                    ));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "hex colours outside Theme.qml:\n{}",
        offenders.join("\n")
    );
}
