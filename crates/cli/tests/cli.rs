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

fn project_in(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let folder = tmp.path().join("p");
    assert!(reframe(&["new", folder.to_str().unwrap()]).status.success());
    folder
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A sound that can be read, of 0.1 seconds.
fn write_sound(path: &std::path::Path) {
    let mut file = b"RIFF\xa4\x0c\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    file.extend(16_000_u32.to_le_bytes());
    file.extend(32_000_u32.to_le_bytes());
    file.extend(b"\x02\0\x10\0data\x80\x0c\0\0");
    file.resize(44 + 3200, 0);
    std::fs::write(path, file).unwrap();
}

fn write_picture(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut picture = png::Encoder::new(file, 16, 16).write_header().unwrap();
    picture.write_image_data(&[90; 256]).unwrap();
}

#[test]
fn import_refuses_files_that_are_no_media() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let import = |name: &str, bytes: &[u8]| {
        let file = tmp.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        reframe(&["import", folder.to_str().unwrap(), file.to_str().unwrap()])
    };
    let mut refused = vec![import("empty.mp4", b"")];
    if cfg!(feature = "render") {
        refused.push(import("broken.mp4", b"garbage"));
        refused.push(import(
            "truncated.mp4",
            b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2\0\0\xff\xffmdat",
        ));
    } else {
        let unknown = import("broken.mp4", b"garbage");
        assert!(
            stderr(&unknown).contains("not checked"),
            "{}",
            stderr(&unknown)
        );
    }
    for out in refused {
        assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
    }
    assert!(!folder.join("media/empty.mp4").exists());
    assert_eq!(
        folder.join("media/broken.mp4").exists(),
        !cfg!(feature = "render")
    );
}

#[test]
fn import_then_ops_apply_builds_a_timeline() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let media = tmp.path().join("clip.png");
    write_picture(&media);
    let imported = reframe(&["import", f, media.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", stderr(&imported));
    assert!(stdout(&imported).contains("as asset 2"));
    assert!(folder.join("media/clip.png").is_file());

    let ops = tmp.path().join("ops.json");
    std::fs::write(
        &ops,
        r#"[
          {"op":"add_clip","track":1,"kind":{"type":"media","asset":2},"start":0,"duration":2822400000},
          {"op":"add_clip","track":1,"kind":{"type":"media","asset":2},"start":2822400000,"duration":2822400000},
          {"op":"split_clip","clip":3,"at":1411200000},
          {"op":"add_marker","time":705600000,"label":"beat"}
        ]"#,
    )
    .unwrap();
    let dry = reframe(&["ops", "apply", f, ops.to_str().unwrap(), "--dry-run"]);
    assert!(dry.status.success(), "{}", stderr(&dry));
    assert!(stdout(&dry).contains("not saved"));
    assert!(stdout(&reframe(&["info", f])).contains("clips:    0"));

    let applied = reframe(&["ops", "apply", f, ops.to_str().unwrap()]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    let text = stdout(&applied);
    assert!(text.contains("applied 4 operation(s) and saved"), "{text}");
    assert!(text.contains("created:  3, 4, 5, 6"), "{text}");
    assert!(text.contains("clips, markers"), "{text}");

    let info = stdout(&reframe(&["info", f]));
    assert!(info.contains("clips:    3"), "{info}");
    assert!(info.contains("markers:  1"), "{info}");
    assert!(info.contains("duration: 8.000 s"), "{info}");
    assert!(
        info.contains(&format!("format:   v{}", reframe_core::FORMAT_VERSION)),
        "{info}"
    );
    assert!(!folder.join("project.json.part").exists());
}

#[test]
fn ops_apply_is_all_or_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let before = std::fs::read_to_string(folder.join("project.json")).unwrap();
    let ops = tmp.path().join("ops.json");
    std::fs::write(
        &ops,
        r#"[{"op":"rename_project","name":"Changed"},{"op":"remove_marker","marker":99}]"#,
    )
    .unwrap();
    let out = reframe(&["ops", "apply", f, ops.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("marker"), "{}", stderr(&out));
    assert_eq!(
        std::fs::read_to_string(folder.join("project.json")).unwrap(),
        before
    );
}

#[test]
fn ops_apply_sets_auto_duck_and_classical_vocal_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let media = tmp.path().join("tone.wav");
    write_sound(&media);
    let imported = reframe(&["import", f, media.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", stderr(&imported));

    let ops = tmp.path().join("audio-ops.json");
    std::fs::write(
        &ops,
        r#"[
          {"op":"add_track","kind":"audio"},
          {"op":"add_clip","track":3,"kind":{"type":"media","asset":2},"start":0,"duration":705600000},
          {"op":"set_audio_props","clip":4,"audio":{"duck":{"amount_db":18.0,"attack":14112000,"release":282240000},"vocal_isolation":"remove"}}
        ]"#,
    )
    .unwrap();
    let applied = reframe(&["ops", "apply", f, ops.to_str().unwrap()]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    let project: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("project.json")).unwrap())
            .unwrap();
    assert_eq!(
        project["format_version"],
        u64::from(reframe_core::FORMAT_VERSION)
    );
    let audio = &project["timeline"]["audio"][0]["clips"][0]["audio"];
    assert_eq!(audio["duck"]["amount_db"], 18.0);
    assert_eq!(audio["duck"]["attack"], 14_112_000);
    assert_eq!(audio["duck"]["release"], 282_240_000);
    assert_eq!(audio["vocal_isolation"], "remove");
}

#[test]
fn ops_apply_rejects_bad_input() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let ops = tmp.path().join("ops.json");
    for (content, needle) in [
        ("{ nope", "not valid JSON"),
        (r#"[{"op":"no_such_op"}]"#, "operation 1"),
        (
            r#"[{"op":"rename_project","name":"x","bogus":1}]"#,
            "operation 1",
        ),
        (r#"{"ops":5}"#, "array"),
    ] {
        std::fs::write(&ops, content).unwrap();
        let out = reframe(&["ops", "apply", f, ops.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(2), "{content}");
        assert!(stderr(&out).contains(needle), "{content}: {}", stderr(&out));
    }
    let missing = reframe(&[
        "ops",
        "apply",
        f,
        tmp.path().join("none.json").to_str().unwrap(),
    ]);
    assert_eq!(missing.status.code(), Some(2));
    std::fs::write(&ops, [0xff, 0xfe]).unwrap();
    assert_eq!(
        reframe(&["ops", "apply", f, ops.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    let not_a_project = reframe(&[
        "ops",
        "apply",
        tmp.path().to_str().unwrap(),
        ops.to_str().unwrap(),
    ]);
    assert_eq!(not_a_project.status.code(), Some(2));
}

#[test]
fn captions_import_and_export_round_trip_every_format() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let srt = tmp.path().join("in.srt");
    std::fs::write(
        &srt,
        "1\n00:00:01,000 --> 00:00:02,500\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n",
    )
    .unwrap();
    let imported = reframe(&["captions", "import", f, srt.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", stderr(&imported));
    assert!(stdout(&imported).contains("imported 2 cue(s)"));
    assert!(stdout(&reframe(&["info", f])).contains("captions: 2"));

    for name in ["out.srt", "out.vtt", "out.lrc", "out.ass"] {
        let out = tmp.path().join(name);
        let exported = reframe(&["captions", "export", f, out.to_str().unwrap()]);
        assert!(exported.status.success(), "{name}: {}", stderr(&exported));
        assert!(out.is_file());
        assert!(!tmp.path().join(format!("{name}.part")).exists());
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("Hello") && text.contains("World"), "{name}");
    }
    // Re-import the WebVTT export, replacing: still two cues with the same times.
    let vtt = tmp.path().join("out.vtt");
    let again = reframe(&["captions", "import", f, vtt.to_str().unwrap(), "--replace"]);
    assert!(again.status.success(), "{}", stderr(&again));
    assert!(stdout(&reframe(&["info", f])).contains("captions: 2"));
    // Without --replace the cues are added.
    reframe(&["captions", "import", f, vtt.to_str().unwrap()]);
    assert!(stdout(&reframe(&["info", f])).contains("captions: 4"));
    // An explicit --format overrides the extension.
    let odd = tmp.path().join("captions.txt");
    let exported = reframe(&[
        "captions",
        "export",
        f,
        odd.to_str().unwrap(),
        "--format",
        "srt",
    ]);
    assert!(exported.status.success());
    assert!(std::fs::read_to_string(&odd).unwrap().starts_with("1\n"));
}

#[test]
fn captions_errors_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let bad = tmp.path().join("bad.srt");
    std::fs::write(&bad, "this is not a subtitle file").unwrap();
    let out = reframe(&["captions", "import", f, bad.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("line 1"), "{}", stderr(&out));
    let unknown = tmp.path().join("x.txt");
    std::fs::write(&unknown, "x").unwrap();
    let out = reframe(&["captions", "import", f, unknown.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("--format"));
    let out = reframe(&["captions", "export", f, unknown.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    let out = reframe(&[
        "captions",
        "import",
        f,
        tmp.path().join("none.srt").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    std::fs::write(&bad, [0xff, 0xfe]).unwrap();
    assert_eq!(
        reframe(&["captions", "import", f, bad.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        reframe(&[
            "captions",
            "import",
            f,
            bad.to_str().unwrap(),
            "--format",
            "nope"
        ])
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn import_rejects_unknown_media() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let f = folder.to_str().unwrap();
    let text = tmp.path().join("notes.txt");
    std::fs::write(&text, "x").unwrap();
    let out = reframe(&["import", f, text.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("notes.txt"));
}

#[test]
fn info_reports_missing_media_migrations_and_recoverable_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("old");
    std::fs::create_dir_all(folder.join("media")).unwrap();
    let v1 = include_str!("../../core/tests/fixtures/project_v1.json");
    std::fs::write(folder.join("project.json"), v1).unwrap();
    let f = folder.to_str().unwrap();
    let text = stdout(&reframe(&["info", f]));
    assert!(text.contains("migrated: from format v1"), "{text}");
    assert!(text.contains("missing:  media/"), "{text}");

    // A crashed session: ops applied through the store but never saved.
    let ops = tmp.path().join("ops.json");
    std::fs::write(&ops, r#"{"op":"rename_project","name":"Recovered"}"#).unwrap();
    let project = project_in(&tmp);
    let p = project.to_str().unwrap();
    {
        let (mut store, _) = reframe_core::store::ProjectStore::open(&project).unwrap();
        store
            .apply(
                reframe_core::Operation::RenameProject {
                    name: "Recovered".into(),
                },
                None,
            )
            .unwrap();
    }
    let info = stdout(&reframe(&["info", p]));
    assert!(info.contains("recover:  1 unsaved operation(s)"), "{info}");
    let blocked = reframe(&["ops", "apply", p, ops.to_str().unwrap()]);
    assert_eq!(blocked.status.code(), Some(2));
    assert!(stderr(&blocked).contains("recover or discard"));
    let recovered = reframe(&["recover", p]);
    assert!(recovered.status.success(), "{}", stderr(&recovered));
    assert!(stdout(&recovered).contains("recovered 1 operation(s)"));
    assert!(stdout(&reframe(&["info", p])).contains("name:     Recovered"));

    {
        let (mut store, _) = reframe_core::store::ProjectStore::open(&project).unwrap();
        store
            .apply(
                reframe_core::Operation::RenameProject {
                    name: "Gone".into(),
                },
                None,
            )
            .unwrap();
    }
    let discarded = reframe(&["recover", p, "--discard"]);
    assert!(discarded.status.success());
    let info = stdout(&reframe(&["info", p]));
    assert!(
        info.contains("name:     Recovered") && !info.contains("recover:"),
        "{info}"
    );
}

#[test]
fn info_names_the_clips_to_measure_again_after_an_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("old");
    std::fs::create_dir_all(folder.join("media")).unwrap();
    let v6 = include_str!("../../core/tests/fixtures/project_v6.json");
    std::fs::write(folder.join("project.json"), v6).unwrap();
    let text = stdout(&reframe(&["info", folder.to_str().unwrap()]));
    assert!(
        text.contains("measure:  at the next export: clip 3, 3, 4\n"),
        "{text}"
    );
}

#[test]
fn projects_commands_list_duplicate_and_delete_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let target = tmp.path().join("copy");
    assert!(reframe(&["new", source.to_str().unwrap()]).status.success());

    let duplicate = reframe(&[
        "projects",
        "duplicate",
        source.to_str().unwrap(),
        target.to_str().unwrap(),
    ]);
    assert!(duplicate.status.success(), "{}", stderr(&duplicate));
    assert!(target.join("project.json").is_file());

    let listed = reframe(&["projects", "list", tmp.path().to_str().unwrap()]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    let listed = stdout(&listed);
    assert!(
        listed.contains("copy") && listed.contains("source"),
        "{listed}"
    );

    let deleted = reframe(&["projects", "delete", target.to_str().unwrap()]);
    assert!(deleted.status.success(), "{}", stderr(&deleted));
    assert!(!target.exists());
}

/// CRC-32 (IEEE 802.3), as the autosave journal records it.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn journal_line(json: &str) -> String {
    format!("{:08x} {json}\n", crc32(json.as_bytes()))
}

#[test]
fn recover_reports_damaged_and_stuck_journals() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let p = folder.to_str().unwrap();

    // A crash mid-write leaves a partial final record: recovery keeps the whole ops.
    {
        let (mut store, _) = reframe_core::store::ProjectStore::open(&folder).unwrap();
        store
            .apply(
                reframe_core::Operation::RenameProject {
                    name: "Recovered".into(),
                },
                None,
            )
            .unwrap();
    }
    let journal = folder.join("autosave").join("journal.log");
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&journal)
        .unwrap();
    file.write_all(b"partial record without a newline").unwrap();
    drop(file);
    let out = reframe(&["recover", p]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("recovered 1 operation(s)"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("the journal's last record was damaged and skipped"),
        "{}",
        stdout(&out)
    );

    // A journal whose operation no longer applies replays nothing and says why.
    let stale = tmp.path().join("stale");
    assert!(reframe(&["new", stale.to_str().unwrap()]).status.success());
    let base = crc32(&std::fs::read(stale.join("project.json")).unwrap());
    let records = format!(
        "{}{}",
        journal_line(&format!("{{\"record\":\"header\",\"base_crc\":{base}}}")),
        journal_line("{\"record\":\"op\",\"op\":{\"op\":\"delete_clip\",\"clip\":999}}")
    );
    std::fs::create_dir_all(stale.join("autosave")).unwrap();
    std::fs::write(stale.join("autosave").join("journal.log"), records).unwrap();
    let out = reframe(&["recover", stale.to_str().unwrap()]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("recovered 0 operation(s)"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("replay stopped at an operation that no longer applies"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn oversize_files_are_refused_before_they_are_read() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let p = folder.to_str().unwrap();
    let before = std::fs::read(folder.join("project.json")).unwrap();

    let big_ops = tmp.path().join("big-ops.json");
    std::fs::File::create(&big_ops)
        .unwrap()
        .set_len(16 * 1024 * 1024 + 1)
        .unwrap();
    let out = reframe(&["ops", "apply", p, big_ops.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("file is too large"),
        "{}",
        stderr(&out)
    );

    let big_captions = tmp.path().join("big.srt");
    std::fs::File::create(&big_captions)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    let out = reframe(&["captions", "import", p, big_captions.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("file is too large"),
        "{}",
        stderr(&out)
    );
    assert_eq!(std::fs::read(folder.join("project.json")).unwrap(), before);
}

#[test]
fn camera_command_applies_clears_and_refuses_unknown_presets() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let folder_arg = folder.to_str().unwrap();
    let media = tmp.path().join("camera.png");
    write_picture(&media);
    let imported = reframe(&["import", folder_arg, media.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", stderr(&imported));

    let ops = tmp.path().join("clip.json");
    std::fs::write(
        &ops,
        r#"[{"op":"add_clip","track":1,"kind":{"type":"media","asset":2},"start":0,"duration":1411200000}]"#,
    )
    .unwrap();
    let added = reframe(&["ops", "apply", folder_arg, ops.to_str().unwrap()]);
    assert!(added.status.success(), "{}", stderr(&added));

    let applied = reframe(&["camera", folder_arg, "--clip", "3", "--preset", "push_in"]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert!(stdout(&applied).contains("applied push_in"));
    let saved = std::fs::read_to_string(folder.join("project.json")).unwrap();
    assert!(saved.contains("push_in"));

    let cleared = reframe(&["camera", folder_arg, "--clip", "3", "--clear"]);
    assert!(cleared.status.success(), "{}", stderr(&cleared));
    let saved = std::fs::read_to_string(folder.join("project.json")).unwrap();
    assert!(!saved.contains("push_in"));

    let unknown = reframe(&["camera", folder_arg, "--clip", "3", "--preset", "warp"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(stderr(&unknown).contains("no camera preset"));
}

#[cfg(feature = "render")]
#[test]
fn smart_transcribe_reports_models_that_must_be_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = project_in(&tmp);
    let wav = tmp.path().join("tone.wav");
    let frames = 16_000u32;
    let data_bytes = frames * 2;
    let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&32_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_bytes.to_le_bytes());
    bytes.resize(44 + data_bytes as usize, 0);
    std::fs::write(&wav, bytes).unwrap();
    let imported = reframe(&["import", folder.to_str().unwrap(), wav.to_str().unwrap()]);
    assert!(imported.status.success(), "{}", stderr(&imported));
    let models = tmp.path().join("missing-models");
    let result = reframe(&[
        "smart",
        folder.to_str().unwrap(),
        "transcribe",
        "2",
        "--models-dir",
        models.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        stderr(&result).contains("not installed"),
        "{}",
        stderr(&result)
    );
    assert!(stderr(&result).contains(models.to_str().unwrap()));
}

#[test]
fn skills_are_installed_only_after_a_yes() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("agent/skills");
    let place = folder.to_str().unwrap();

    let list = reframe(&["skill", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).contains("rough-cut  Turns raw footage"));

    // Standard input is no terminal here.
    let asked = reframe(&["skill", "install", "--to", place]);
    assert_eq!(asked.status.code(), Some(2));
    let shown = String::from_utf8_lossy(&asked.stdout).into_owned();
    let first = folder.join("reframe-rough-cut").join("SKILL.md");
    assert!(
        shown.contains(&format!("{}  (new)", first.display())),
        "{shown}"
    );
    assert!(!folder.exists());

    let done = reframe(&["skill", "install", "--to", place, "--yes"]);
    assert!(done.status.success(), "{done:?}");
    assert!(first.exists());
    let again = reframe(&["skill", "install", "--to", place]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("Nothing to do."));

    let check = reframe(&["skill", "check", first.parent().unwrap().to_str().unwrap()]);
    let text = String::from_utf8_lossy(&check.stdout).into_owned();
    assert!(check.status.success() && !text.contains("note"), "{text}");
    assert_eq!(reframe(&["skill", "check", place]).status.code(), Some(2));
    assert_eq!(reframe(&["skill", "install"]).status.code(), Some(2));
}

#[cfg(feature = "render")]
#[test]
fn a_page_is_added_changed_and_printed() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("p.reframe");
    let folder = folder.to_str().unwrap();
    assert!(reframe(&["new", folder]).status.success());
    let html = "<!doctype html>\n<html>\n<head>\n<meta name=\"size\" content=\"1280x720\">\n\
                <style>:root { --accent: #ffcc00; }</style>\n</head>\n<body>\n\
                <h1 id=\"title\" data-control=\"Title\">One</h1>\n</body>\n</html>\n";
    let file = tmp.path().join("page.html");
    std::fs::write(&file, html).unwrap();
    let file = file.to_str().unwrap();

    let added = reframe(&[
        "page",
        "add",
        folder,
        file,
        "--at",
        "1.5",
        "--set",
        "Title=Two",
    ]);
    assert!(added.status.success(), "{added:?}");
    let said = String::from_utf8(added.stdout).unwrap();
    let clip = said.trim().strip_prefix("added clip ").unwrap();
    let shown = reframe(&["page", "show", folder, "--clip", clip]);
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert_eq!(shown, html.replace("One", "Two"));

    let color = "Accent=#FF0000FF";
    let changed = reframe(&["page", "set", folder, "--clip", clip, "--set", color]);
    let said = String::from_utf8(changed.stdout).unwrap();
    assert_eq!(said, "Title = \"Two\"\nAccent = \"#FF0000FF\"\n");

    std::fs::write(file, html.replace("<body>", "<body><script></script>")).unwrap();
    let refused = reframe(&["page", "set", folder, "--clip", clip, "--html", file]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("line "));
}
