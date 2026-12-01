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

use serde_json::{Value, json};

use crate::project::{FORMAT_VERSION, ProjectError};

pub fn upgrade(value: &mut Value) -> Result<(), ProjectError> {
    let version = value
        .get("format_version")
        .and_then(Value::as_u64)
        .ok_or_else(|| ProjectError::Malformed("format_version missing or not a number".into()))?;
    if version > u64::from(FORMAT_VERSION) {
        return Ok(());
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
    use crate::project::{Id, Project};
    use crate::time::Ticks;

    const V1: &str = include_str!("../tests/fixtures/project_v1.json");
    const V2: &str = include_str!("../tests/fixtures/project_v2.json");
    const V3: &str = include_str!("../tests/fixtures/project_v3.json");
    const V4: &str = include_str!("../tests/fixtures/project_v4.json");
    const V5: &str = include_str!("../tests/fixtures/project_v5.json");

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
        assert_eq!(upgrade(&mut future), Ok(()));
        assert_eq!(future["format_version"], 99);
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
