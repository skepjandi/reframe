#![allow(clippy::unwrap_used, clippy::panic)]
//! The library from a search to the timeline, and what is said about the files in the end.

use std::path::Path;

use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::{ClipKind, FrameRate, Operation, TICKS_PER_SECOND, Ticks};
use reframe_session::audio_engine::silent_factory;
use reframe_session::state::EditorState;
use serde_json::{Value, json};
use tempfile::TempDir;

fn bench() -> (EditorState, TempDir) {
    let folder = TempDir::new().unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(folder.path().join("settings")));
    let project = folder.path().join("project");
    state
        .new_project("Trip", 160, 90, FrameRate::FPS_30, Some(&project), false)
        .unwrap();
    (state, folder)
}

fn ok(state: &mut EditorState, action: &str, args: Value) -> Value {
    let result = state.invoke(action, &args);
    assert!(result.ok, "{action} {args}: {:?}", result.error);
    result.data
}

fn seconds(seconds: f64) -> Ticks {
    Ticks((seconds * TICKS_PER_SECOND as f64) as i64)
}

/// A picture on the main track, so that there is something to put sounds on.
fn scene(state: &mut EditorState, start: f64, duration: f64) -> reframe_core::Id {
    let track = state.project().timeline.main.id;
    let (graphic, _) = reframe_session::stock::drawn("shape/circle", [160.0, 90.0], None).unwrap();
    let kind = ClipKind::Graphic(Box::new(graphic));
    let (start, duration) = (seconds(start), seconds(duration));
    let add = Operation::AddClip {
        track,
        kind,
        start,
        duration,
        trim_in: Ticks::ZERO,
    };
    state.apply(add).unwrap().created[0]
}

#[test]
fn everything_is_one_step_and_drawn_or_heard() {
    let (mut state, _folder) = bench();
    scene(&mut state, 0.0, 4.0);
    for (key, kind) in [
        ("icon/heart", "graphic"),
        ("shape/arrow", "graphic"),
        ("background/aurora", "graphic"),
        ("stickers/star", "sticker"),
        ("sfx/ding", "media"),
    ] {
        let before = state.project().clone();
        ok(
            &mut state,
            "add_from_library",
            json!({ "key": key, "at": "0" }),
        );
        let project = state.project();
        assert_eq!(project.clip_count(), before.clip_count() + 1, "{key}");
        let clip = project
            .timeline
            .tracks()
            .flat_map(|(track, _)| &track.clips)
            .find(|clip| before.clip(clip.id).is_none())
            .unwrap();
        let is = match clip.kind {
            ClipKind::Graphic(_) => "graphic",
            ClipKind::Sticker { .. } => "sticker",
            _ => "media",
        };
        assert_eq!(is, kind, "{key}");
        if key == "background/aurora" {
            assert_eq!(
                clip.start,
                seconds(4.0),
                "behind everything means on the main track"
            );
            assert!(clip.animations.iter().all(|a| a.node.is_some()) && clip.animations.len() == 4);
        }
        assert!(state.undo().unwrap());
        assert_eq!(state.project().timeline, before.timeline, "{key}");
        assert_eq!(
            state.project().assets,
            before.assets,
            "{key}: one undo takes the file too"
        );
        assert!(state.redo().unwrap());
    }
    // The second time the file is there already.
    let assets = state.project().assets.len();
    ok(
        &mut state,
        "add_from_library",
        json!({ "key": "sfx/ding", "at": "0" }),
    );
    assert_eq!(state.project().assets.len(), assets);
    assert!(
        !state
            .invoke("add_from_library", &json!({ "key": "sfx/nothing" }))
            .ok
    );
}

#[test]
fn music_goes_on_until_the_end_of_the_video() {
    let (mut state, _folder) = bench();
    scene(&mut state, 0.0, 30.0);
    ok(
        &mut state,
        "add_from_library",
        json!({ "key": "beds/pulse-bed", "at": "0" }),
    );
    let audio = &state.project().timeline.audio[0].clips;
    // 120 beats a minute, four bars: 8 seconds.
    let starts: Vec<f64> = audio
        .iter()
        .map(|clip| clip.start.as_secs_f64().round())
        .collect();
    assert_eq!(starts, [0.0, 8.0, 16.0, 24.0]);
    assert_eq!(audio.last().unwrap().end().unwrap(), seconds(30.0));
    assert!(state.undo().unwrap());
    assert!(state.project().timeline.audio.is_empty());
}

#[test]
fn sounds_are_suggested_where_something_happens() {
    let (mut state, _folder) = bench();
    let none = state.invoke("suggest_sounds", &json!({}));
    assert!(!none.ok, "nothing happens in an empty project");
    for start in [0.0, 3.0, 6.0] {
        scene(&mut state, start, 3.0);
    }
    let made = state.add_text("Title", None, None, Some(seconds(4.5)), Some(seconds(1.0)));
    let clip = reframe_core::Id(made.unwrap().created.last().copied().unwrap());
    let clip = if state.project().clip(clip).is_some() {
        clip
    } else {
        state.project().timeline.overlay[0].clips[0].id
    };
    let animations = vec![Animation::new("pop", AnimationSlot::In, seconds(0.3))];
    state
        .apply(Operation::AddAnimations { clip, animations })
        .unwrap();
    let before = state.project().clone();
    ok(&mut state, "suggest_sounds", json!({}));
    let project = state.project();
    let mut starts: Vec<f64> = project
        .timeline
        .audio
        .iter()
        .flat_map(|track| &track.clips)
        .inspect(|clip| assert!(clip.audio.gain_db < -6.0, "they stay behind the voice"))
        .map(|clip| (clip.start.as_secs_f64() * 10.0).round() / 10.0)
        .collect();
    starts.sort_by(f64::total_cmp);
    assert_eq!(starts, [2.9, 4.5, 5.9]);
    assert!(state.undo().unwrap());
    assert_eq!(state.project().timeline, before.timeline);
}

#[test]
fn favourites_and_folders_are_kept_on_this_device() {
    let (mut state, folder) = bench();
    ok(
        &mut state,
        "set_favourite",
        json!({ "key": "icon/heart", "on": true }),
    );
    let mine = folder.path().join("mine");
    std::fs::create_dir(&mine).unwrap();
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/packs/stickers/star.png"),
        mine.join("logo.png"),
    )
    .unwrap();
    std::fs::write(folder.path().join("secret.png"), "x").unwrap();
    ok(&mut state, "set_library_folder", json!({ "folder": mine }));
    let kept = ok(&mut state, "search_library", json!({ "kind": "favourite" }));
    assert_eq!(kept["items"][0]["key"], "icon/heart");
    let own = ok(
        &mut state,
        "search_library",
        json!({ "kind": "own", "query": "LOGO" }),
    );
    let key = own["items"][0]["key"].clone();
    ok(&mut state, "add_from_library", json!({ "key": key }));
    // Not everything on the disk is in a folder of the user.
    for other in [folder.path().join("secret.png"), mine.join("../secret.png")] {
        assert!(
            !state
                .invoke("add_from_library", &json!({ "key": other }))
                .ok
        );
    }
    ok(
        &mut state,
        "set_library_folder",
        json!({ "folder": mine, "on": false }),
    );
    assert!(!state.invoke("add_from_library", &json!({ "key": key })).ok);
}

#[test]
fn the_credits_name_what_is_used_and_go_beside_the_video() {
    let (mut state, folder) = bench();
    scene(&mut state, 0.0, 1.0);
    ok(
        &mut state,
        "add_from_library",
        json!({ "key": "stickers/star", "at": "0" }),
    );
    ok(
        &mut state,
        "import_bundled",
        json!({ "key": "stickers/heart" }),
    );
    let star = state.project().assets[0].id.0.to_string();
    let credit = json!({ "asset": star, "author": "Ada", "licence": "CC BY-NC 4.0" });
    ok(&mut state, "set_credit", credit);
    let credits = ok(&mut state, "credits", json!({}));
    assert_eq!(
        credits["used"].as_array().unwrap().len(),
        1,
        "the heart is not on the timeline"
    );
    assert_eq!(credits["used"][0]["terms"], "non_commercial");
    let output = folder.path().join("film.mp4");
    let export = json!({ "output": output, "credits": true, "software": true });
    ok(&mut state, "start_export", export);
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !output.is_file()
        || state.export_status().state == reframe_session::export_job::ExportState::Running
    {
        state.poll();
        assert!(std::time::Instant::now() < limit);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let text = std::fs::read_to_string(folder.path().join("film-credits.txt")).unwrap();
    assert_eq!(
        text,
        "Trip\n\nMade with:\n- star.png by Ada, CC BY-NC 4.0\n"
    );
    assert!(state.undo().unwrap());
    let credits = ok(&mut state, "credits", json!({}));
    assert_eq!(credits["used"][0]["credit"]["author"], "Reframe");
}
