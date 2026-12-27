//! Upgrading older project files to the current format version, on the JSON value before the
//! strict model is deserialized. Every migration keeps every clip: nothing is dropped.
//!
//! * v1 -> v2: a clip's `asset` becomes `kind: {"type": "media", "asset": ...}`; everything new in
//!   v2 (transform, effects, markers, captions, ...) has a default.
//! * v2 -> v3: version stamp only. Everything v3 adds is optional with a default and is skipped
//!   when empty: clip `stabilization`, `deflicker`, `slowmo` and `cutout`, and the caption style's
//!   `highlight_color` and `highlight_words`. The bump exists because the model rejects unknown
//!   fields, so a v2 build must refuse a file that uses them instead of misreading it.
//! * v3 -> v4: a clip's `audio.vocal_isolation` boolean (`true` meant isolate) becomes the mode
//!   string `"isolate"`/`"off"`; the new optional `audio.duck` (auto-ducking) has a default.
//! * v4 -> v5: version stamp only; v5 adds optional track switches `locked`, `muted`, `hidden` and
//!   `solo`, all defaulting to false.
//! * v5 -> v6: version stamp only. Everything v6 adds is optional with a default and is skipped
//!   when empty: cue `lane` (stacked bilingual caption lanes) and project `teleprompter` settings.
//! * v6 -> v7: a clip's `stabilization` and `deflicker` held one measured value per clip frame,
//!   which a split, trim or re-time made wrong. Only the setting stays; the app measures the video
//!   again and keeps the values beside the project ([`crate::analysis`]).
//!   `animation_in`, `animation_out` and `animation_loop` become the list `animations`.
//!   The `bold` switch of text becomes `weight`.
//! * v7 -> v8: version stamp only; v8 adds the optional `kind` of a project, `page` clips and more
//!   that is left out when it is not used. A file without anything of v8 says with `min_version`
//!   that v7 can read it.

use serde_json::{Value, json};

use crate::project::{FORMAT_VERSION, ProjectError, check_version};

pub fn upgrade(value: &mut Value) -> Result<(), ProjectError> {
    let version = value
        .get("format_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ProjectError::Malformed("format_version missing or not a number".into()))?;
    if version > u64::from(FORMAT_VERSION) {
        // Checked before the fields: a newer file may have some this build has never heard of.
        let number = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        let min = value.get("min_version").and_then(Value::as_u64);
        return check_version(number(version), min.map(number));
    }
    if version == 0 {
        return Err(ProjectError::Malformed(
            "format_version 0 never existed".into(),
        ));
    }
    if version == 1 {
        v1_to_v2(value);
    }
    if version <= 2 {
        v2_to_v3(value);
    }
    if version <= 3 {
        v3_to_v4(value);
    }
    if version <= 4 {
        v4_to_v5(value);
    }
    if version <= 5 {
        v5_to_v6(value);
    }
    if version <= 6 {
        v6_to_v7(value);
    }
    if version <= 7 {
        v7_to_v8(value);
    }
    // Also for files of version 7 that builds between two releases have written.
    list_animations(value);
    weigh_text(value);
    Ok(())
}

fn v1_to_v2(value: &mut Value) {
    if let Some(timeline) = value.get_mut("timeline") {
        if let Some(main) = timeline.get_mut("main") {
            upgrade_track(main);
        }
        for list in ["overlay", "audio"] {
            if let Some(Value::Array(tracks)) = timeline.get_mut(list) {
                tracks.iter_mut().for_each(upgrade_track);
            }
        }
    }
    value["format_version"] = json!(2);
}

fn v2_to_v3(value: &mut Value) {
    value["format_version"] = json!(3);
}

fn v3_to_v4(value: &mut Value) {
    if let Some(timeline) = value.get_mut("timeline") {
        upgrade_v4_timeline(timeline);
    }
    value["format_version"] = json!(4);
}

fn upgrade_v4_timeline(timeline: &mut Value) {
    if let Some(main) = timeline.get_mut("main") {
        upgrade_v4_track(main);
    }
    for list in ["overlay", "audio"] {
        if let Some(Value::Array(tracks)) = timeline.get_mut(list) {
            tracks.iter_mut().for_each(upgrade_v4_track);
        }
    }
}

fn upgrade_v4_track(track: &mut Value) {
    let Some(Value::Array(clips)) = track.get_mut("clips") else {
        return;
    };
    for clip in clips {
        let Some(object) = clip.as_object_mut() else {
            continue;
        };
        let legacy_vocal = object
            .get("audio")
            .and_then(|audio| audio.get("vocal_isolation"))
            .and_then(Value::as_bool);
        if let Some(on) = legacy_vocal {
            object["audio"]["vocal_isolation"] = json!(if on { "isolate" } else { "off" });
        }
        if let Some(timeline) = object.get_mut("kind").and_then(|k| k.get_mut("timeline")) {
            upgrade_v4_timeline(timeline);
        }
    }
}
fn v4_to_v5(value: &mut Value) {
    value["format_version"] = json!(5);
}
fn v5_to_v6(value: &mut Value) {
    value["format_version"] = json!(6);
}

fn v6_to_v7(value: &mut Value) {
    if let Some(timeline) = value.get_mut("timeline") {
        each_clip(timeline, &mut drop_measured);
    }
    value["format_version"] = json!(7);
}

fn v7_to_v8(value: &mut Value) {
    value["format_version"] = json!(8);
    if let Some(project) = value.as_object_mut() {
        // It was about the file as version 7 wrote it.
        project.remove("min_version");
    }
}

/// Every clip of a timeline, with those in compound clips.
fn each_clip(timeline: &mut Value, change: &mut dyn FnMut(&mut Value)) {
    for list in ["main", "overlay", "audio"] {
        let tracks = match timeline.get_mut(list) {
            Some(Value::Array(tracks)) => tracks.iter_mut().collect(),
            Some(track) => vec![track],
            None => Vec::new(),
        };
        let clips = tracks
            .into_iter()
            .filter_map(|track| track.get_mut("clips")?.as_array_mut());
        for clip in clips.flatten() {
            change(clip);
            if let Some(nested) = clip.get_mut("kind").and_then(|k| k.get_mut("timeline")) {
                each_clip(nested, change);
            }
        }
    }
}

fn drop_measured(clip: &mut Value) {
    for kind in ["stabilization", "deflicker"] {
        if let Some(setting) = clip.get_mut(kind).filter(|setting| setting.is_object()) {
            *setting = json!({});
        }
    }
}

/// The three fields for animations become one list, whose members have ids.
fn list_animations(value: &mut Value) {
    let Some(mut next) = value.get("next_id").and_then(Value::as_u64) else {
        return;
    };
    let Some(timeline) = value.get_mut("timeline") else {
        return;
    };
    each_clip(timeline, &mut |clip| {
        let Some(clip) = clip.as_object_mut() else {
            return;
        };
        let mut animations = Vec::new();
        for slot in ["in", "out", "loop"] {
            let Some(old) = clip.remove(&format!("animation_{slot}")) else {
                continue;
            };
            if old.is_null() {
                continue;
            }
            animations.push(json!({
                "id": next,
                "preset": old.get("id"),
                "slot": slot,
                "duration": old.get("duration"),
            }));
            next += 1;
        }
        if !animations.is_empty() {
            clip.insert("animations".into(), Value::Array(animations));
        }
    });
    value["next_id"] = json!(next);
}

/// The bold switch of text became a weight.
fn weigh_text(value: &mut Value) {
    fn content(text: &mut Value) {
        let Some(text) = text.as_object_mut() else {
            return;
        };
        if text.remove("bold") == Some(Value::Bool(true)) {
            text.insert("weight".into(), json!(crate::text::BOLD));
        }
    }
    fn nodes(list: Option<&mut Value>) {
        for node in list.and_then(Value::as_array_mut).into_iter().flatten() {
            let Some(kind) = node.get_mut("kind") else {
                continue;
            };
            if let Some(text) = kind.get_mut("content") {
                content(text);
            }
            nodes(kind.get_mut("children"));
        }
    }
    let Some(timeline) = value.get_mut("timeline") else {
        return;
    };
    each_clip(timeline, &mut |clip| {
        let Some(kind) = clip.get_mut("kind") else {
            return;
        };
        match kind.get("type").and_then(Value::as_str) {
            Some("text") => content(kind),
            Some("graphic") => nodes(kind.get_mut("nodes")),
            _ => {}
        }
    });
}

fn upgrade_track(track: &mut Value) {
    let Some(Value::Array(clips)) = track.get_mut("clips") else {
        return;
    };
    for clip in clips {
        let Some(object) = clip.as_object_mut() else {
            continue;
        };
        if let Some(asset) = object.remove("asset") {
            object.insert("kind".into(), json!({"type": "media", "asset": asset}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{Deflicker, Stabilization};
    use crate::motion::{Animation, AnimationSlot};
    use crate::project::{Id, Project};
    use crate::time::Ticks;

    const V1: &str = include_str!("../tests/fixtures/project_v1.json");
    const V2: &str = include_str!("../tests/fixtures/project_v2.json");
    const V3: &str = include_str!("../tests/fixtures/project_v3.json");
    const V4: &str = include_str!("../tests/fixtures/project_v4.json");
    const V5: &str = include_str!("../tests/fixtures/project_v5.json");
    const V6: &str = include_str!("../tests/fixtures/project_v6.json");

    #[test]
    fn v1_fixture_loads_and_keeps_every_clip() {
        let project = Project::from_json(V1).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        assert_eq!(project.clip_count(), 4);
        assert_eq!(project.name, "Trip");
        assert_eq!(project.assets.len(), 2);
        assert_eq!(project.next_id(), 10);
        let clip = project.clip(Id(7)).unwrap();
        assert_eq!(clip.start, Ticks(2_116_800_000));
        assert_eq!(clip.trim_in, Ticks(705_600_000));
        assert_eq!(clip.asset(), Some(Id(2)));
        assert!(project.timeline.magnet);
        assert!(project.markers.is_empty());
    }

    #[test]
    fn v1_resaves_as_current_and_round_trips() {
        let project = Project::from_json(V1).unwrap();
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert!(!json.contains("\"asset\": 2,\n"));
        let again = Project::from_json(&json).unwrap();
        assert_eq!(again, project);
        assert_eq!(again.to_json().unwrap(), json);
    }

    #[test]
    fn upgrade_is_idempotent_and_refuses_nonsense() {
        let mut value: Value = serde_json::from_str(V1).unwrap();
        upgrade(&mut value).unwrap();
        let once = value.clone();
        upgrade(&mut value).unwrap();
        assert_eq!(value, once);
        for bad in [
            json!({}),
            json!({"format_version": "1"}),
            json!({"format_version": 0}),
        ] {
            let mut v = bad;
            assert!(matches!(upgrade(&mut v), Err(ProjectError::Malformed(_))));
        }
        let mut future = json!({"format_version": 99});
        assert!(matches!(
            upgrade(&mut future),
            Err(ProjectError::UnsupportedVersion { found: 99, .. })
        ));
        let mut readable = json!({"format_version": 99, "min_version": FORMAT_VERSION});
        let before = readable.clone();
        assert_eq!(upgrade(&mut readable), Ok(()));
        assert_eq!(readable, before);
    }

    #[test]
    fn malformed_v1_shapes_do_not_panic() {
        for text in [
            r#"{"format_version":1}"#,
            r#"{"format_version":1,"timeline":5}"#,
            r#"{"format_version":1,"timeline":{"main":{"clips":5},"overlay":[5],"audio":5}}"#,
            r#"{"format_version":1,"timeline":{"main":{"clips":[5,{"asset":1}]},"overlay":[],"audio":[]}}"#,
        ] {
            assert!(Project::from_json(text).is_err(), "{text}");
        }
    }

    #[test]
    fn v2_fixture_loads_unchanged_and_resaves_as_current() {
        let project = Project::from_json(V2).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        assert_eq!(project.clip_count(), 4);
        assert_eq!(project.assets.len(), 2);
        // The v1 chain and the direct v2 file describe the same project.
        assert_eq!(project, Project::from_json(V1).unwrap());
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    }

    #[test]
    fn v3_fixture_loads_unchanged_and_resaves_as_current() {
        let project = Project::from_json(V3).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        assert_eq!(project.clip_count(), 4);
        assert_eq!(project.markers.len(), 1);
        assert_eq!(project.captions.cues.len(), 1);
        assert!(project.teleprompter.is_default());
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert!(!json.contains("lane"));
        assert!(!json.contains("teleprompter"));
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    }

    #[test]
    fn v3_fixture_upgrades_vocal_isolation_and_resaves_as_current() {
        let project = Project::from_json(V3).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        let clip = project.clip(Id(5)).unwrap();
        assert_eq!(
            clip.audio.vocal_isolation,
            crate::audio::VocalIsolation::Isolate
        );
        assert_eq!(clip.audio.duck, None);
        // The same v3 project with the isolation never enabled migrates to Off.
        let plain = V3.replace("\"vocal_isolation\": true", "\"vocal_isolation\": false");
        let project = Project::from_json(&plain).unwrap();
        assert_eq!(
            project.clip(Id(5)).unwrap().audio.vocal_isolation,
            crate::audio::VocalIsolation::Off
        );
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert_eq!(Project::from_json(&json).unwrap().to_json().unwrap(), json);
    }

    #[test]
    fn v4_fixture_loads_and_migrates_to_current() {
        let project = Project::from_json(V4).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        assert_eq!(
            project.clip(Id(5)).unwrap().audio.vocal_isolation,
            crate::audio::VocalIsolation::Isolate
        );
        assert!(!project.timeline.main.locked);
        assert!(!project.timeline.main.muted);
        assert!(!project.timeline.main.hidden);
        assert!(!project.timeline.main.solo);
        assert!(project.teleprompter.is_default());
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert_eq!(Project::from_json(&json).unwrap(), project);
    }

    #[test]
    fn bold_text_becomes_heavy_text() {
        let mut value: Value = serde_json::from_str(V6).unwrap();
        let clip = json!({
            "id": 901, "start": 0, "duration": 100, "trim_in": 0,
            "kind": {"type": "text", "text": "Hi", "bold": true}
        });
        let node = json!({
            "id": 902, "x": 0.0, "y": 0.0,
            "kind": {"type": "text", "content": {"text": "Hi", "bold": false}}
        });
        let mut graphic = clip.clone();
        graphic["id"] = json!(903);
        graphic["start"] = json!(100);
        graphic["kind"] = json!({"type": "graphic", "width": 9.0, "height": 9.0, "nodes": [node]});
        value["next_id"] = json!(1000);
        let track = json!({"id": 904, "clips": [clip, graphic]});
        value["timeline"]["overlay"]
            .as_array_mut()
            .unwrap()
            .push(track);
        let project = Project::from_json(&value.to_string()).unwrap();
        let clips = &project.timeline.overlay.last().unwrap().clips;
        let crate::clip::ClipKind::Text(content) = &clips[0].kind else {
            panic!("a text")
        };
        assert_eq!(content.weight, 700);
    }

    #[test]
    fn three_animation_fields_become_one_list() {
        let mut value: Value = serde_json::from_str(V6).unwrap();
        let next = value["next_id"].as_u64().unwrap();
        let clip = &mut value["timeline"]["main"]["clips"][0];
        clip["animation_in"] = json!({"id": "fade", "duration": 100});
        clip["animation_loop"] = json!({"id": "float", "duration": 200});
        let project = Project::from_json(&value.to_string()).unwrap();
        let clip = &project.timeline.main.clips[0];
        for (i, id, slot, preset, ticks) in [
            (0, next, AnimationSlot::In, "fade", 100),
            (1, next + 1, AnimationSlot::Loop, "float", 200),
        ] {
            let expected = Animation {
                id: Id(id),
                ..Animation::new(preset, slot, Ticks(ticks))
            };
            assert_eq!(clip.animations[i], expected);
        }
        assert_eq!(project.next_id(), next + 2);
    }

    #[test]
    fn v6_fixture_keeps_that_clips_are_stabilized_and_measures_them_again() {
        let project = Project::from_json(V6).unwrap();
        let clips = &project.timeline.main.clips;
        let measure = Some(Stabilization {
            strength: 1.0,
            analysis: None,
        });
        assert_eq!(clips[0].stabilization, measure);
        assert_eq!(clips[0].deflicker, Some(Deflicker { analysis: None }));
        assert_eq!(clips[1].stabilization, measure);
        let json = project.to_json().unwrap();
        assert_eq!(Project::from_json(&json).unwrap(), project);
    }

    #[test]
    fn v5_fixture_migrates_to_current_without_losing_track_switches() {
        let project = Project::from_json(V5).unwrap();
        assert_eq!(project.format_version, FORMAT_VERSION);
        assert!(project.timeline.main.locked);
        assert!(!project.timeline.main.muted);
        assert!(!project.timeline.main.hidden);
        assert!(!project.timeline.main.solo);
        assert!(project.teleprompter.is_default());
        let json = project.to_json().unwrap();
        assert!(json.contains(&format!("\"format_version\": {FORMAT_VERSION}")));
        assert_eq!(Project::from_json(&json).unwrap(), project);
    }
}
