#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::Frame;
use reframe_media::{
    Container, DecodeOptions, Encoder, ExportSettings, HwPolicy, VideoCodec, VideoDecoder,
};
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

/// Runs the real editor UI against a locally encoded fixture, then decodes the exported result.
/// `window_width` runs the whole session at that width instead of the desktop default, exercising
/// the phone layout when it is phone-class.
fn run_editor_session(window_width: Option<u32>) {
    let dir = tempfile::tempdir().unwrap();
    let media_path = dir.path().join("fixture.mp4");
    let project_path = dir.path().join("project.reframe");
    let export_path = dir.path().join("edited.mp4");
    let mut settings =
        ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(&media_path, &settings).unwrap();
    let frame = Frame::filled(96, 64, [200, 24, 16, 255]).unwrap();
    for index in 0..60i64 {
        encoder.push_video(&frame, index).unwrap();
    }
    encoder.finish().unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_reframe-app"));
    command
        .arg("--selftest-e2e")
        .arg(format!("--e2e-media={}", media_path.display()))
        .arg(format!("--e2e-project={}", project_path.display()))
        .arg(format!("--e2e-output={}", export_path.display()))
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .env("QML_NO_TOUCH_COMPRESSION", "1");
    if let Some(width) = window_width {
        command.arg(format!("--e2e-width={width}"));
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            child.kill().unwrap();
            let output = child.wait_with_output().unwrap();
            let log = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            panic!("the editing session at width {window_width:?} did not finish in time:\n{log}");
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
    assert!(
        log.contains("UITEST E2E PASS"),
        "missing E2E pass marker:\n{log}"
    );
    assert!(!log.contains("qml:"), "QML warning in E2E session:\n{log}");

    let project: serde_json::Value =
        serde_json::from_slice(&std::fs::read(project_path.join("project.json")).unwrap()).unwrap();
    assert_eq!(project["assets"].as_array().unwrap().len(), 1);
    let main_clips = project["timeline"]["main"]["clips"].as_array().unwrap();
    assert!(main_clips.len() >= 2);
    assert!(main_clips.iter().any(|clip| !clip["filter"].is_null()));
    let edited_duration: i64 = main_clips
        .iter()
        .map(|clip| clip["duration"].as_i64().unwrap())
        .sum();
    assert!(edited_duration < 2 * 705_600_000, "trim was not persisted");
    let overlay_tracks = project["timeline"]["overlay"].as_array().unwrap();
    let text_clips: Vec<_> = overlay_tracks
        .iter()
        .flat_map(|track| track["clips"].as_array().unwrap())
        .filter(|clip| clip["kind"]["type"] == "text")
        .collect();
    assert!(!text_clips.is_empty(), "text clip was not persisted");
    assert!(
        text_clips
            .iter()
            .any(|clip| !clip["keyframes"].as_object().unwrap().is_empty()),
        "keyframe was not persisted"
    );

    let mut decoder = VideoDecoder::open(&export_path, DecodeOptions::default()).unwrap();
    let duration = decoder.duration();
    // The export runs to the end of the last clip on any track (the text overlay may outlast
    // the trimmed video); it must match the project's own duration to within one frame.
    let project_end: i64 = std::iter::once(&project["timeline"]["main"])
        .chain(project["timeline"]["overlay"].as_array().unwrap().iter())
        .flat_map(|track| track["clips"].as_array().unwrap())
        .map(|clip| clip["start"].as_i64().unwrap() + clip["duration"].as_i64().unwrap())
        .max()
        .unwrap();
    let frame = FrameRate::FPS_30.ticks_per_frame().0;
    assert!(
        (duration.0 - project_end).abs() <= frame,
        "export is {} ticks, project ends at {project_end}",
        duration.0
    );
    assert_eq!(decoder.output_size(), (96, 64));
    assert!(std::fs::metadata(&export_path).unwrap().len() > 0);
    let pixel = decoder.frame_at(Ticks(0)).unwrap().pixel(4, 4).unwrap();
    // The session applied the registry's first filter (mono) to the first clip, so the red
    // source (200, 24, 16) must come out as its Rec.709 luma, 0.2126 R + 0.7152 G + 0.0722 B = 61.
    assert!(
        pixel[..3].iter().all(|c| c.abs_diff(61) <= 3) && pixel[3] == 255,
        "unexpected first pixel: {pixel:?}"
    );
}

#[test]
fn the_editor_completes_an_offscreen_editing_session() {
    run_editor_session(None);
}

/// The same editing session in the phone layout (393 px, the iPhone 16 class): the media panel is
/// a bottom sheet there and the whole flow must complete without the controls leaving the window.
#[test]
fn the_editor_completes_a_phone_layout_editing_session() {
    run_editor_session(Some(393));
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
