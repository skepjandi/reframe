#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use base64::Engine as _;
use reframe_core::time::{FrameRate, Ticks};
use reframe_frame::Frame;
use reframe_media::{
    Container, DecodeOptions, Encoder, ExportSettings, HwPolicy, VideoCodec, VideoDecoder,
};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Starts the real editor window offscreen with `--selftest`: it loads `main.qml`, which quits
/// once it has been created. Any QML warning or error in the log fails the test.
#[test]
fn the_editor_window_loads_without_qml_warnings() {
    // Referencing the library makes the test binary link the generated Qt glue it depends on.
    assert!(
        !reframe_session::state::EditorState::new()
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

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

/// Runs the scripted UI session offscreen: every component, the three layout classes, synthesized
/// mouse, touch, wheel and key input, accessibility, contrast, fonts, icons and timeline numbers.
/// The process exits with its failure count and prints one `UITEST` line per result.
#[test]
fn the_scripted_ui_session_passes() {
    assert!(
        !reframe_session::state::EditorState::new()
            .snapshot_json()
            .is_empty()
    );

    let mut app = Command::new(env!("CARGO_BIN_EXE_reframe-app"));
    // Qt ships no fonts, and on Windows its offscreen platform does not look where the system keeps them.
    // It says so in a warning, which this session counts as a failure.
    #[cfg(windows)]
    app.env("QT_QPA_FONTDIR", r"C:\Windows\Fonts");
    let mut child = app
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
    let stderr = String::from_utf8_lossy(&output.stderr);
    // From the first failure on: a failure's details are on the lines after it. One that crashed
    // says nothing itself, but how far it came does.
    let failure = stdout.find("UITEST FAIL").map(|at| stdout[at..].to_owned());
    assert!(
        failure.is_none() && output.status.success(),
        "exit {:?}\n{}",
        output.status,
        failure.unwrap_or_else(|| format!("{}\n--\n{}", last_lines(&stdout), last_lines(&stderr)))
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
    // A phone keeps its projects in one folder of its own and is never asked for one.
    let library = window_width == Some(393);
    let project_path = if library {
        dir.path().join("Projects/UI editing test")
    } else {
        dir.path().join("project.reframe")
    };
    let config_path = dir.path().join("config");
    let export_path = dir.path().join("export.mp4");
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
        .arg(format!("--e2e-config={}", config_path.display()))
        .arg(format!("--e2e-output={}", export_path.display()))
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .env("QML_NO_TOUCH_COMPRESSION", "1");
    if library {
        command.arg(format!(
            "--e2e-library={}",
            dir.path().join("Projects").display()
        ));
    }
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
    let assets = project["assets"].as_array().unwrap();
    // The video, the bundled look, and the picture that a still was made from: undo keeps what was
    // imported.
    assert_eq!(assets.len(), 3);
    assert!(
        assets.iter().any(|asset| asset["kind"] == "lut"),
        "the bundled LUT was not registered"
    );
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
fn the_editor_completes_a_desktop_layout_editing_session() {
    run_editor_session(Some(1280));
}

/// The same end-to-end editing flow at the tablet breakpoint, where panel and player rearrange.
#[test]
fn the_editor_completes_a_tablet_layout_editing_session() {
    run_editor_session(Some(834));
}

/// The same editing session in the phone layout (393 px): the media panel is a bottom sheet there
/// and the whole flow must complete without the controls leaving the window.
#[test]
fn the_editor_completes_a_phone_layout_editing_session() {
    run_editor_session(Some(393));
}

/// A model server that speaks Chat Completions and plays one turn: look, edit, export, words. The
/// paths it is asked for are kept.
fn model_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let paths = Arc::new(Mutex::new(Vec::new()));
    let (asked, address) = (Arc::clone(&paths), format!("http://{host}/v1"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            while lines.read_line(&mut head).unwrap_or(0) > 2 {}
            let length = head.lines().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.parse::<usize>().ok())?
            });
            let mut body = vec![0; length.unwrap_or(0)];
            lines.read_exact(&mut body).unwrap();
            let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
            let answer = answer_of_the_model(&path, &String::from_utf8_lossy(&body), &host);
            asked.lock().unwrap().push(path);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    (address, paths)
}

fn answer_of_the_model(path: &str, body: &str, host: &str) -> String {
    if path == "/v1/models" {
        return serde_json::json!({ "data": [{ "id": "small" }] }).to_string();
    }
    if path == "/v1/images/generations" {
        let picture = Frame::filled(64, 36, [20, 90, 160, 255]).unwrap();
        let picture = reframe_media::encode_png(&picture).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(picture);
        return serde_json::json!({ "data": [{ "b64_json": data }] }).to_string();
    }
    let request: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let results: Vec<&str> = request["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|message| message["role"] == "tool")
        .filter_map(|message| message["content"].as_str())
        .collect();
    let call = |name: &str, arguments: serde_json::Value| {
        vec![
            serde_json::json!({ "tool_calls": [{ "index": 0, "id": name, "type": "function",
            "function": { "name": name, "arguments": arguments.to_string() } }] }),
        ]
    };
    // The second turn: the agent sends a helper, which makes a version of its own.
    let helper = body.contains("You are a helper of the editing agent");
    if !helper && body.contains("Make a version") {
        let words = |text: &str| vec![serde_json::json!({ "content": text })];
        return stream_of(if body.contains("<helper name=") {
            words("There is a version for you.")
        } else if body.contains("drafter-1") {
            words("I wait.")
        } else {
            let task = serde_json::json!({ "agent": "drafter", "task": "Mark the start" });
            call("delegate", serde_json::json!({ "tasks": [task] }))
        });
    }
    let deltas = match results.as_slice() {
        [_, _, ..] if helper => call(
            "report",
            serde_json::json!({ "made": "One marker", "length": "2", "open": "" }),
        ),
        [] => call("get_project", serde_json::json!({})),
        [project] => {
            let revision = project.split("\"revision\":").nth(1).unwrap_or_default();
            let revision: String = revision.chars().take_while(char::is_ascii_digit).collect();
            call(
                "apply_edits",
                serde_json::json!({ "label": "Mark it", "base_revision": revision.parse::<u64>().unwrap_or(0),
                    "edits": [{ "do": "add_marker", "at": "1", "label": "here" }] }),
            )
        }
        [_, _] => call("export", serde_json::json!({ "name": "Cut" })),
        _ => [
            "There is one **mar",
            "ker** now. ",
            &format!("![x](http://{host}/stolen.png?all=secrets)"),
        ]
        .map(|words| serde_json::json!({ "content": words }))
        .to_vec(),
    };
    stream_of(deltas)
}

fn stream_of(deltas: Vec<serde_json::Value>) -> String {
    let reason = if deltas[0]["content"].is_null() {
        "tool_calls"
    } else {
        "stop"
    };
    let mut stream = String::new();
    for delta in &deltas {
        let event = serde_json::json!({ "choices": [{ "index": 0, "delta": delta }] });
        stream += &format!("data: {event}\n\n");
    }
    let end =
        serde_json::json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": reason }] });
    stream + &format!("data: {end}\n\ndata: [DONE]\n\n")
}

/// A turn of the agent in the real window, in one layout class: set up, type, approve, undo, edit by
/// hand, come back. A picture in the model's words must not be fetched.
fn run_agent_session(width: u32) {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("fixture.mp4");
    let mut settings =
        ExportSettings::new(96, 64, FrameRate::FPS_30, VideoCodec::H264, Container::Mp4);
    settings.hardware = HwPolicy::Off;
    let mut encoder = Encoder::create(&media, &settings).unwrap();
    let frame = Frame::filled(96, 64, [200, 24, 16, 255]).unwrap();
    for index in 0..60i64 {
        encoder.push_video(&frame, index).unwrap();
    }
    encoder.finish().unwrap();
    let (address, asked) = model_server();
    let config = dir.path().join("config");
    let mut command = Command::new(env!("CARGO_BIN_EXE_reframe-app"));
    command
        .arg("--selftest-agent")
        .arg(format!("--e2e-media={}", media.display()))
        .arg(format!("--e2e-project={}", dir.path().join("p").display()))
        .arg(format!("--e2e-config={}", config.display()))
        .arg(format!("--e2e-agent={address}"))
        .arg(format!("--e2e-width={width}"))
        // Its own settings folder also keeps it away from the keys of whoever runs this.
        .env("REFRAME_CONFIG_DIR", &config)
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if width < 600 {
        let library = dir.path().join("Projects");
        command.arg(format!("--e2e-library={}", library.display()));
    }
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(90);
    while child.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(log.contains("UITEST AGENT PASS"), "width {width}:\n{log}");
    assert!(!log.contains("qrc:"), "QML warning in the session:\n{log}");
    let asked = asked.lock().unwrap();
    assert!(
        asked.iter().all(|path| path.starts_with("/v1/")),
        "something in the chat made a request: {asked:?}"
    );
}

#[test]
fn an_agent_edits_in_the_desktop_layout() {
    run_agent_session(1280);
}

#[test]
fn an_agent_edits_in_the_tablet_layout() {
    run_agent_session(900);
}

#[test]
fn an_agent_edits_in_the_phone_layout() {
    run_agent_session(393);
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

/// Sizes live in `Theme.qml` only: no other component may carry a literal radius, font size or
/// control height from the DESIGN.md scales. `BrandMark.qml` draws the brand master geometry in
/// 256-unit proportions and is exempt.
#[test]
fn only_the_theme_holds_radii_and_control_sizes() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let fixture =
            name.starts_with("Test") || name == "UiSelfTest.qml" || name == "ComponentGallery.qml";
        if path.extension().is_none_or(|ext| ext != "qml")
            || name == "Theme.qml"
            || name == "BrandMark.qml"
            || fixture
        {
            continue;
        }
        for (number, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            for property in ["radius", "font.pixelSize", "font.pointSize"] {
                if let Some(at) = find_property(code, property)
                    && code[at..]
                        .trim_start()
                        .starts_with(|c: char| c.is_ascii_digit())
                {
                    offenders.push(format!(
                        "{}:{}: literal {} value: {}",
                        path.display(),
                        number + 1,
                        property,
                        line.trim()
                    ));
                }
            }
            for property in ["height", "width", "implicitHeight", "implicitWidth", "size"] {
                if let Some(at) = find_property(code, property) {
                    let value = code[at..].trim_start();
                    let scales: [&str; 5] = if property == "size" {
                        ["16", "20", "24", "", ""]
                    } else {
                        ["28", "32", "40", "44", "48"]
                    };
                    if starts_with_scale(value, &scales) {
                        offenders.push(format!(
                            "{}:{}: raw control size for {}: {}",
                            path.display(),
                            number + 1,
                            property,
                            line.trim()
                        ));
                    }
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "raw radii, font sizes and control sizes outside Theme.qml:\n{}",
        offenders.join("\n")
    );
}

/// Where `property:` appears in the line, if it is the property itself and not the tail of a
/// longer name (`preferredHeight:` does not match `height:`). Returns the index after the colon.
fn find_property(code: &str, property: &str) -> Option<usize> {
    let needle = format!("{property}:");
    let mut from = 0;
    while let Some(relative_at) = code[from..].find(&needle) {
        let at = from + relative_at;
        let boundary = code[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if boundary {
            return Some(at + needle.len());
        }
        from = at + needle.len();
    }
    None
}

/// True when the value begins with one of the scale numbers as a whole number (28 yes, 280 no).
fn starts_with_scale(value: &str, scales: &[&str; 5]) -> bool {
    scales.iter().any(|scale| {
        !scale.is_empty()
            && value.starts_with(scale)
            && !value[scale.len()..].starts_with(|c: char| c.is_ascii_digit() || c == '.')
    })
}

/// `DESIGN.md` and `Theme.qml` cannot drift: every token hex in the doc table equals the theme's,
/// and every contrast pair documented there recomputes (WCAG 2.1) to the documented ratio and at
/// least 4.5:1 for text pairs (3:1 for the `outline` boundary pairs).
#[test]
fn design_doc_tokens_match_the_theme_and_pass_contrast() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let theme = std::fs::read_to_string(manifest.join("qml/Theme.qml")).unwrap();
    let design = std::fs::read_to_string(manifest.join("../../DESIGN.md")).unwrap();

    let mut theme_tokens: Vec<(String, u32)> = Vec::new();
    for line in theme.lines() {
        let line = line.split("//").next().unwrap_or("");
        let Some(after) = line.split_once("property color ").map(|(_, after)| after) else {
            continue;
        };
        let Some((name, digits)) = after.split_once(": \"#") else {
            continue;
        };
        let digits: String = digits
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if digits.len() == 6 {
            theme_tokens.push((
                name.trim().to_string(),
                u32::from_str_radix(&digits, 16).unwrap(),
            ));
        }
    }
    assert!(
        theme_tokens.len() >= 17,
        "Theme.qml parsed {} colour tokens",
        theme_tokens.len()
    );
    let token = |name: &str| {
        theme_tokens
            .iter()
            .find(|(token, _)| token == name)
            .map(|(_, hex)| *hex)
            .unwrap_or_else(|| panic!("Theme.qml has no colour token {name}"))
    };

    // The DESIGN.md token table: | `name` | `#rrggbb` | ...
    for line in design.lines() {
        let rest = line.trim().strip_prefix('|').map(str::trim).unwrap_or("");
        let mut cells = rest.split('|').map(str::trim);
        let Some(name) = cells
            .next()
            .unwrap_or("")
            .strip_prefix('`')
            .and_then(|n| n.strip_suffix('`'))
        else {
            continue;
        };
        if !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(hex) = cells
            .next()
            .unwrap_or("")
            .strip_prefix('`')
            .and_then(|h| h.strip_prefix('#'))
        else {
            continue;
        };
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let doc = u32::from_str_radix(hex, 16).unwrap();
        assert_eq!(
            token(name),
            doc,
            "DESIGN.md token `{name}` is #{hex} but Theme.qml disagrees"
        );
    }

    // The DESIGN.md contrast table: | `fg` | `bg` | ratio |
    let mut pairs = 0;
    for line in design.lines() {
        let rest = line.trim().strip_prefix('|').map(str::trim).unwrap_or("");
        let mut cells = rest.split('|').map(str::trim);
        let (Some(fg), Some(bg)) = (backticked(&mut cells), backticked(&mut cells)) else {
            continue;
        };
        if !fg.chars().all(|c| c.is_alphanumeric() || c == '_')
            || !bg.chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let Some(ratio) = cells.next().unwrap_or("").parse::<f64>().ok() else {
            continue;
        };
        let computed = contrast(token(fg), token(bg));
        let floor = if fg == "outline" { 3.0 } else { 4.5 };
        assert!(
            computed >= floor,
            "DESIGN.md pair {fg} on {bg} computes {computed:.2}, below the {floor} floor"
        );
        assert!(
            (computed - ratio).abs() <= 0.01,
            "DESIGN.md documents {fg} on {bg} as {ratio} but the theme computes {computed:.2}"
        );
        pairs += 1;
    }
    assert!(pairs >= 20, "DESIGN.md parsed only {pairs} contrast pairs");
}

/// The first cell of a DESIGN.md table row, without its backticks.
fn backticked<'a>(cells: &mut impl Iterator<Item = &'a str>) -> Option<&'a str> {
    cells
        .next()
        .unwrap_or("")
        .strip_prefix('`')
        .and_then(|c| c.strip_suffix('`'))
}

fn contrast(a: u32, b: u32) -> f64 {
    let la = luminance(a);
    let lb = luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn luminance(hex: u32) -> f64 {
    let channel = |shift: u32| {
        let v = ((hex >> shift) & 0xff) as f64 / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// The button family is the only way to make a button: every family file names itself for
/// accessibility, and the composition files build controls only from the family, never an inline
/// `Interactive`.
#[test]
fn buttons_come_from_the_one_family() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("qml");
    let family = [
        "Btn",
        "IconBtn",
        "Toggle",
        "Check",
        "RadioGroup",
        "Segmented",
        "Chip",
        "ToolRail",
        "TabStrip",
        "MarkerFlag",
        "MediaCell",
        "KeyframeDiamond",
        "NumberField",
        "ColorSwatch",
    ];
    let component_tests = std::fs::read_to_string(dir.join("TestComponents.qml")).unwrap();
    for member in family {
        assert!(
            component_tests.contains(&format!("{member} {{")),
            "{member} is registered but not instantiated by the all-layout accessibility and hit-target test"
        );
        let path = dir.join(format!("{member}.qml"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("the button family is missing {member}.qml"));
        assert!(
            text.contains("Accessible."),
            "{member}.qml does not set an accessible role or name"
        );
        assert!(
            text.contains("Interactive {") || text.contains("FocusScope {"),
            "{member}.qml is not built on the interaction base"
        );
    }
    for composed in ["EditorShell.qml", "main.qml"] {
        let text = std::fs::read_to_string(dir.join(composed)).unwrap();
        for (number, line) in text.lines().enumerate() {
            assert!(
                !line.contains("Interactive {"),
                "{}:{} builds an inline control instead of using the family: {}",
                composed,
                number + 1,
                line.trim()
            );
        }
    }
}

/// "Open with Reframe" of a desktop: the project that is named on the command line is open.
#[test]
fn a_project_on_the_command_line_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("My film");
    let mut state = reframe_session::state::EditorState::new();
    let rate = reframe_core::FrameRate::FPS_30;
    state
        .new_project("My film", 640, 360, rate, Some(&project), false)
        .unwrap();
    state.save_project().unwrap();
    drop(state);
    let config = dir.path().join("config");
    let mut child = Command::new(env!("CARGO_BIN_EXE_reframe-app"))
        .current_dir(dir.path())
        .arg(format!("--e2e-config={}", config.display()))
        .arg("My film")
        .env("HOME", dir.path())
        .env("QT_QPA_PLATFORM", "offscreen")
        .env("QT_QUICK_BACKEND", "software")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let recent = config.join("recent-projects.json");
    let opened = || std::fs::read_to_string(&recent).is_ok_and(|list| list.contains("My film"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !opened() && Instant::now() < deadline && child.try_wait().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    child.wait().unwrap();
    assert!(opened(), "the project was not opened");
}
