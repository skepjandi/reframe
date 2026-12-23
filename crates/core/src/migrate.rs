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
//! * v6 -> v7: a clip's `stabilization` and `deflicker` samples were keyed by clip frame, which
//!   a split, trim or re-time invalidates. Each sample is re-keyed to the source time the renderer
//!   shows at that frame, so the data survives the edits it describes. A kind that cannot be
//!   converted (its sample count does not match the clip's current frames, the clip's timing is
//!   invalid, or the result fails validation) is dropped, and the clip's `analyse_again` names
//!   that kind only. A trim-in change that keeps the duration and frame count cannot be detected,
//!   so such samples convert as if the trim had not changed.

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};

use crate::clip::{
    Deflicker, DeflickerGain, Stabilization, StabilizeSample, keyed_by_source_time,
    shown_source_time,
};
use crate::project::{FORMAT_VERSION, ProjectError, check_version};
use crate::speed::{Speed, TimeMap};
use crate::time::{FrameRate, Ticks};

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
    let frame_rate: Option<FrameRate> = value
        .get("canvas")
        .and_then(|canvas| canvas.get("frame_rate"))
        .and_then(|rate| serde_json::from_value(rate.clone()).ok());
    if let Some(timeline) = value.get_mut("timeline") {
        convert_timeline(timeline, frame_rate);
    }
    value["format_version"] = json!(7);
}

/// Stabilization as v6 stored it: one correction per frame, with no source time.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V6Stabilization {
    samples: Vec<V6StabilizeSample>,
    zoom: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V6StabilizeSample {
    translate_x: f64,
    translate_y: f64,
    rotation: f64,
    scale: f64,
}

/// Deflicker as v6 stored it: one bare gain per frame.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct V6Deflicker {
    gains: Vec<f64>,
}

/// The clip's frame grid as v6 sampled it: frame `i` is at clip time `i * step`, and the renderer
/// shows that frame through the clip's speed and trim.
struct FrameGrid {
    map: TimeMap,
    duration: Ticks,
    reverse: bool,
    step: i64,
}

impl FrameGrid {
    fn new(clip: &Map<String, Value>, frame_rate: Option<FrameRate>) -> Option<FrameGrid> {
        let step = frame_rate?.ticks_per_frame().0;
        let duration: Ticks = field(clip, "duration")?;
        let trim_in: Ticks = field(clip, "trim_in")?;
        let speed: Speed = match clip.get("speed") {
            Some(value) => serde_json::from_value(value.clone()).ok()?,
            None => Speed::default(),
        };
        if step <= 0 || duration.0 <= 0 {
            return None;
        }
        let map = TimeMap::new(&speed, trim_in, duration).ok()?;
        Some(FrameGrid {
            map,
            duration,
            reverse: speed.reverse,
            step,
        })
    }

    /// The source time shown at each of `len` frames, or None when `len` is not this clip's frame
    /// count. The count is checked before any time is computed.
    fn source_times(&self, len: usize) -> Option<Vec<Ticks>> {
        let count = self.duration.0.checked_add(self.step - 1)? / self.step;
        if i64::try_from(len).ok()? != count {
            return None;
        }
        (0..count)
            .map(|i| {
                let rel = Ticks(i.checked_mul(self.step)?);
                shown_source_time(&self.map, self.duration, self.reverse, rel).ok()
            })
            .collect()
    }
}

fn field<T: DeserializeOwned>(object: &Map<String, Value>, key: &str) -> Option<T> {
    serde_json::from_value(object.get(key)?.clone()).ok()
}

fn convert_stabilization(value: Value, grid: Option<&FrameGrid>) -> Option<Value> {
    let v6: V6Stabilization = serde_json::from_value(value).ok()?;
    let times = grid?.source_times(v6.samples.len())?;
    let samples: Vec<StabilizeSample> = v6
        .samples
        .iter()
        .zip(times)
        .map(|(s, at)| StabilizeSample {
            at,
            translate_x: s.translate_x,
            translate_y: s.translate_y,
            rotation: s.rotation,
            scale: s.scale,
        })
        .collect();
    let stabilization = Stabilization {
        samples: keyed_by_source_time(samples, |s| s.at),
        zoom: v6.zoom,
    };
    if !stabilization.validate() {
        return None;
    }
    serde_json::to_value(stabilization).ok()
}

fn convert_deflicker(value: Value, grid: Option<&FrameGrid>) -> Option<Value> {
    let v6: V6Deflicker = serde_json::from_value(value).ok()?;
    let times = grid?.source_times(v6.gains.len())?;
    let gains: Vec<DeflickerGain> = v6
        .gains
        .iter()
        .zip(times)
        .map(|(&gain, at)| DeflickerGain { at, gain })
        .collect();
    let deflicker = Deflicker {
        gains: keyed_by_source_time(gains, |g| g.at),
    };
    if !deflicker.validate() {
        return None;
    }
    serde_json::to_value(deflicker).ok()
}

fn convert_timeline(timeline: &mut Value, frame_rate: Option<FrameRate>) {
    if let Some(main) = timeline.get_mut("main") {
        convert_track(main, frame_rate);
    }
    for list in ["overlay", "audio"] {
        if let Some(Value::Array(tracks)) = timeline.get_mut(list) {
            for track in tracks {
                convert_track(track, frame_rate);
            }
        }
    }
}

fn convert_track(track: &mut Value, frame_rate: Option<FrameRate>) {
    let Some(Value::Array(clips)) = track.get_mut("clips") else {
        return;
    };
    for clip in clips {
        convert_clip(clip, frame_rate);
    }
}

fn convert_clip(clip: &mut Value, frame_rate: Option<FrameRate>) {
    let Some(object) = clip.as_object_mut() else {
        return;
    };
    let stabilization = object.remove("stabilization").filter(|v| !v.is_null());
    let deflicker = object.remove("deflicker").filter(|v| !v.is_null());
    if stabilization.is_some() || deflicker.is_some() {
        let grid = FrameGrid::new(object, frame_rate);
        let mut again = Map::new();
        if let Some(value) = stabilization {
            match convert_stabilization(value, grid.as_ref()) {
                Some(converted) => {
                    object.insert("stabilization".into(), converted);
                }
                None => {
                    again.insert("stabilize".into(), json!(true));
                }
            }
        }
        if let Some(value) = deflicker {
            match convert_deflicker(value, grid.as_ref()) {
                Some(converted) => {
                    object.insert("deflicker".into(), converted);
                }
                None => {
                    again.insert("deflicker".into(), json!(true));
                }
            }
        }
        if !again.is_empty() {
            object.insert("analyse_again".into(), Value::Object(again));
        }
    }
    if let Some(timeline) = object.get_mut("kind").and_then(|k| k.get_mut("timeline")) {
        convert_timeline(timeline, frame_rate);
    }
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
    fn v6_fixture_keeps_analysis_that_still_fits_and_names_the_clip_where_it_does_not() {
        let project = Project::from_json(V6).unwrap();
        let clips = &project.timeline.main.clips;
        let times: Vec<i64> = clips[0]
            .stabilization
            .as_ref()
            .unwrap()
            .samples
            .iter()
            .map(|sample| sample.at.0)
            .collect();
        let frame = 23_520_000;
        assert_eq!(times, [10 * frame, 11 * frame, 12 * frame, 13 * frame]);
        assert_eq!(clips[0].deflicker.as_ref().unwrap().gains[1].gain, 0.9);
        // Trimmed from four frames to two after it was analysed.
        assert!(clips[1].stabilization.is_none());
        assert_eq!(project.clips_to_analyse_again(), [Id(4)]);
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
