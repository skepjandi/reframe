#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_core::clip::{DeflickerGain, keyed_by_source_time};
use reframe_core::migrate;
use reframe_core::project::{Id, Project};
use reframe_core::time::Ticks;
use reframe_core::{Deflicker, Operation, Stabilization, StabilizeSample, apply};
use serde_json::{Value, json};

/// One second of source at the 10 fps used by the v6 projects below.
const SECOND: i64 = 705_600_000;
/// One frame at 10 fps.
const STEP: i64 = 70_560_000;
/// The 1 ms step a reversed clip looks back by.
const REVERSE_MS: i64 = 705_600;

fn gain(at: i64, gain: f64) -> DeflickerGain {
    DeflickerGain {
        at: Ticks(at),
        gain,
    }
}

fn sample(at: i64, translate_x: f64) -> StabilizeSample {
    StabilizeSample {
        at: Ticks(at),
        translate_x,
        translate_y: 0.0,
        rotation: 0.0,
        scale: 1.0,
    }
}

fn v6_stabilization(samples: usize) -> Value {
    let samples: Vec<Value> = (0..samples)
        .map(|i| {
            json!({
                "translate_x": i as f64,
                "translate_y": 0.0,
                "rotation": 0.0,
                "scale": 1.0
            })
        })
        .collect();
    json!({"samples": samples, "zoom": 1.0})
}

fn v6_deflicker(gains: usize) -> Value {
    let gains: Vec<f64> = (0..gains).map(|i| (i + 1) as f64).collect();
    json!({"gains": gains})
}

/// A v6 media clip on asset 50; `extra` is merged over the base fields.
fn clip_with(id: i64, duration: i64, trim_in: i64, extra: Value) -> Value {
    let mut clip = json!({
        "id": id,
        "start": 0,
        "duration": duration,
        "trim_in": trim_in,
        "kind": {"type": "media", "asset": 50}
    });
    clip.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    clip
}

/// A v6 project at 10 fps with the given main-track clips.
fn v6_project(mut clips: Vec<Value>) -> Value {
    let mut start = 0_i64;
    for clip in &mut clips {
        clip["start"] = json!(start);
        start = start.saturating_add(clip["duration"].as_i64().unwrap_or(0));
    }
    json!({
        "format_version": 6,
        "name": "Test",
        "canvas": {"width": 1080, "height": 1920, "frame_rate": {"num": 10, "den": 1}},
        "assets": [{"id": 50, "kind": "video", "path": "media/a.mp4"}],
        "timeline": {"main": {"id": 90, "clips": clips}, "overlay": [], "audio": []},
        "markers": [],
        "captions": {"cues": []},
        "next_id": 100
    })
}

fn load(value: Value) -> Project {
    Project::from_json(&value.to_string()).unwrap()
}

fn upgraded(mut value: Value) -> Value {
    migrate::upgrade(&mut value).unwrap();
    value
}

#[test]
fn gain_is_looked_up_by_the_last_source_time_at_or_before_the_query() {
    let deflicker = Deflicker {
        gains: vec![gain(0, 0.5), gain(10, 1.0), gain(20, 2.0)],
    };
    assert_eq!(deflicker.gain_at(Ticks(-5)), Some(0.5));
    assert_eq!(deflicker.gain_at(Ticks(4)), Some(0.5));
    assert_eq!(deflicker.gain_at(Ticks(5)), Some(0.5));
    assert_eq!(deflicker.gain_at(Ticks(6)), Some(0.5));
    assert_eq!(deflicker.gain_at(Ticks(9)), Some(0.5));
    assert_eq!(deflicker.gain_at(Ticks(10)), Some(1.0));
    assert_eq!(deflicker.gain_at(Ticks(99)), Some(2.0));
}

#[test]
fn correction_is_looked_up_by_the_last_source_time_at_or_before_the_query() {
    let stabilization = Stabilization {
        samples: vec![sample(0, 1.0), sample(10, 2.0)],
        zoom: 1.0,
    };
    assert_eq!(
        stabilization.sample_at(Ticks(4)).map(|s| s.translate_x),
        Some(1.0)
    );
    assert_eq!(
        stabilization.sample_at(Ticks(5)).map(|s| s.translate_x),
        Some(1.0)
    );
    assert_eq!(
        stabilization.sample_at(Ticks(9)).map(|s| s.translate_x),
        Some(1.0)
    );
    assert_eq!(
        stabilization.sample_at(Ticks(10)).map(|s| s.translate_x),
        Some(2.0)
    );
}

#[test]
fn reversed_or_frozen_source_times_become_one_ascending_run_for_the_stored_gains() {
    let reversed =
        keyed_by_source_time(vec![gain(30, 1.0), gain(20, 4.0), gain(10, 2.0)], |g| g.at);
    assert_eq!(reversed, vec![gain(10, 2.0), gain(20, 4.0), gain(30, 1.0)]);

    let frozen = keyed_by_source_time(vec![gain(10, 2.0), gain(10, 3.0), gain(20, 4.0)], |g| g.at);
    assert_eq!(frozen, vec![gain(10, 2.0), gain(20, 4.0)]);
    assert!(Deflicker { gains: frozen }.validate());
}

#[test]
fn migrated_samples_are_keyed_by_the_source_time_each_frame_showed() {
    let project = load(v6_project(vec![clip_with(
        1,
        SECOND,
        SECOND,
        json!({"stabilization": v6_stabilization(10), "deflicker": v6_deflicker(10)}),
    )]));
    let clip = project.clip(Id(1)).unwrap();
    assert!(clip.analyse_again.is_empty());
    let stabilization = clip.stabilization.as_ref().unwrap();
    let deflicker = clip.deflicker.as_ref().unwrap();
    assert_eq!(stabilization.samples.len(), 10);
    assert_eq!(deflicker.gains.len(), 10);
    for i in 0..10i64 {
        let idx = usize::try_from(i).unwrap();
        let at = Ticks(SECOND + i * STEP);
        assert_eq!(stabilization.samples[idx].at, at);
        assert_eq!(stabilization.samples[idx].translate_x, i as f64);
        assert_eq!(deflicker.gains[idx], gain(at.0, (i + 1) as f64));
    }
}

#[test]
fn a_reversed_clip_is_keyed_by_the_times_it_showed_in_ascending_order() {
    let project = load(v6_project(vec![clip_with(
        1,
        SECOND,
        0,
        json!({"speed": {"reverse": true}, "deflicker": v6_deflicker(10)}),
    )]));
    let deflicker = project.clip(Id(1)).unwrap().deflicker.as_ref().unwrap();
    assert_eq!(deflicker.gains.len(), 10);
    for (j, g) in deflicker.gains.iter().enumerate() {
        // Frame 9 shows the earliest source time, so it is the first sample after sorting.
        let frame = 9 - i64::try_from(j).unwrap();
        assert_eq!(g.at, Ticks(SECOND - frame * STEP - REVERSE_MS));
        assert_eq!(g.gain, (frame + 1) as f64);
    }
}

#[test]
fn a_double_speed_clip_shows_twice_the_source_per_frame() {
    let project = load(v6_project(vec![clip_with(
        1,
        SECOND,
        0,
        json!({"speed": {"rate": {"num": 2, "den": 1}}, "deflicker": v6_deflicker(10)}),
    )]));
    let deflicker = project.clip(Id(1)).unwrap().deflicker.as_ref().unwrap();
    for i in 0..10i64 {
        let idx = usize::try_from(i).unwrap();
        assert_eq!(deflicker.gains[idx].at, Ticks(2 * i * STEP));
    }
}

#[test]
fn a_clip_whose_frame_count_changed_flags_only_the_kind_that_cannot_convert() {
    let project = load(v6_project(vec![clip_with(
        1,
        SECOND,
        0,
        json!({"stabilization": v6_stabilization(10), "deflicker": v6_deflicker(5)}),
    )]));
    let clip = project.clip(Id(1)).unwrap();
    assert!(clip.stabilization.is_some());
    assert!(clip.deflicker.is_none());
    assert!(!clip.analyse_again.stabilize);
    assert!(clip.analyse_again.deflicker);
}

#[test]
fn a_clip_with_no_matching_frame_grid_flags_both_kinds_and_leaves_plain_clips_alone() {
    let project = load(v6_project(vec![
        clip_with(
            1,
            SECOND,
            0,
            json!({"stabilization": v6_stabilization(3), "deflicker": v6_deflicker(4)}),
        ),
        clip_with(2, SECOND, 0, json!({})),
    ]));
    let flagged = project.clip(Id(1)).unwrap();
    assert!(flagged.stabilization.is_none() && flagged.deflicker.is_none());
    assert!(flagged.analyse_again.stabilize && flagged.analyse_again.deflicker);
    assert!(project.clip(Id(2)).unwrap().analyse_again.is_empty());
}

#[test]
fn hostile_durations_flag_the_kinds_without_panicking_or_allocating() {
    for duration in [i64::MAX, 0, -1] {
        let value = upgraded(v6_project(vec![clip_with(
            1,
            duration,
            0,
            json!({"stabilization": v6_stabilization(1)}),
        )]));
        let clip = &value["timeline"]["main"]["clips"][0];
        assert!(clip.get("stabilization").is_none(), "duration {duration}");
        assert_eq!(
            clip["analyse_again"],
            json!({"stabilize": true}),
            "duration {duration}"
        );
    }
}

#[test]
fn a_compound_clip_converts_its_inner_clips_against_the_project_frame_rate() {
    let inner = clip_with(
        21,
        SECOND,
        0,
        json!({"deflicker": v6_deflicker(10), "stabilization": v6_stabilization(3)}),
    );
    let compound = clip_with(
        1,
        SECOND,
        0,
        json!({"kind": {
            "type": "compound",
            "timeline": {
                "main": {"id": 20, "clips": [inner]},
                "overlay": [],
                "audio": []
            }
        }}),
    );
    let value = upgraded(v6_project(vec![compound]));
    let outer = &value["timeline"]["main"]["clips"][0];
    assert!(outer.get("analyse_again").is_none());
    let inner = &outer["kind"]["timeline"]["main"]["clips"][0];
    assert!(inner.get("stabilization").is_none());
    assert_eq!(inner["analyse_again"], json!({"stabilize": true}));
    let gains = inner["deflicker"]["gains"].as_array().unwrap();
    assert_eq!(gains.len(), 10);
    for (i, g) in gains.iter().enumerate() {
        let i = i64::try_from(i).unwrap();
        assert_eq!(g["at"], json!(i * STEP));
    }
}

#[test]
fn the_flags_resave_per_kind_and_reload_unchanged() {
    let project = load(v6_project(vec![
        clip_with(1, SECOND, 0, json!({"stabilization": v6_stabilization(3)})),
        clip_with(2, SECOND, 0, json!({})),
    ]));
    let saved = project.to_json().unwrap();
    let value: Value = serde_json::from_str(&saved).unwrap();
    let clips = &value["timeline"]["main"]["clips"];
    assert_eq!(clips[0]["analyse_again"], json!({"stabilize": true}));
    assert!(clips[1].get("analyse_again").is_none());
    assert_eq!(Project::from_json(&saved).unwrap(), project);
}

#[test]
fn a_write_clears_only_the_kind_it_saves() {
    let mut project = load(v6_project(vec![clip_with(
        1,
        SECOND,
        0,
        json!({"stabilization": v6_stabilization(3), "deflicker": v6_deflicker(4)}),
    )]));
    let flags = project.clip(Id(1)).unwrap().analyse_again;
    assert!(flags.stabilize && flags.deflicker);

    let stabilization = Stabilization {
        samples: vec![sample(0, 0.0)],
        zoom: 1.0,
    };
    apply(
        &mut project,
        Operation::SetSmartProcessing {
            clip: Id(1),
            stabilization: Some(stabilization),
            deflicker: None,
            slowmo: false,
            cutout: false,
        },
    )
    .unwrap();
    let flags = project.clip(Id(1)).unwrap().analyse_again;
    assert!(!flags.stabilize);
    assert!(flags.deflicker);

    let deflicker = Deflicker {
        gains: vec![gain(0, 1.0)],
    };
    apply(
        &mut project,
        Operation::SetSmartProcessing {
            clip: Id(1),
            stabilization: None,
            deflicker: Some(deflicker),
            slowmo: false,
            cutout: false,
        },
    )
    .unwrap();
    assert!(project.clip(Id(1)).unwrap().analyse_again.is_empty());
}
