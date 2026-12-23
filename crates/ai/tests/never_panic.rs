//! Hostile and degenerate input across the public API: typed errors or valid output, never a panic.

#![allow(clippy::unwrap_used)]
use proptest::prelude::*;
use reframe_ai::beat::{BeatConfig, analyze_beats, beat_markers};
use reframe_ai::motion::{MotionConfig, estimate_path};
use reframe_ai::scene::{SceneConfig, detect_scenes};
use reframe_ai::stabilize::{StabilizeConfig, apply_plan, plan_stabilization};
use reframe_ai::track::{Rect, TrackerConfig, track_region};
use reframe_ai::vad::{VadConfig, detect_silences, detect_speech};
use reframe_core::FrameRate;
use reframe_frame::{Audio, Frame};

fn frames(n: usize, w: u32, h: u32, seed: u8, constant: bool) -> Vec<Frame> {
    (0..n)
        .map(|i| {
            if constant {
                Frame::filled(w, h, [seed, seed, seed, 255]).unwrap()
            } else {
                let data = (0..(w * h * 4) as usize)
                    .map(|k| ((k * 31 + i * 17) as u8).wrapping_mul(seed | 1))
                    .collect();
                Frame::from_rgba(w, h, data).unwrap()
            }
        })
        .collect()
}

fn audio(samples: Vec<f32>, rate: u32, channels: u16) -> Option<Audio> {
    Audio::from_interleaved(rate, channels, samples).ok()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn video_pipelines(n in 0usize..5, w in 1u32..24, h in 1u32..24, seed in 0u8..=255, constant in any::<bool>()) {
        let fs = frames(n, w, h, seed, constant);
        let _ = detect_scenes(&fs, FrameRate::FPS_30, &SceneConfig::default());
        let _ = estimate_path(&fs, &MotionConfig::default());
        if let Ok(plan) = plan_stabilization(&fs, &StabilizeConfig::default()) {
            let out = apply_plan(&fs, &plan).unwrap();
            prop_assert_eq!(out.len(), fs.len());
        }
        let r = Rect { x: 0.0, y: 0.0, w: w as f32, h: h as f32 };
        let _ = track_region(&fs, FrameRate::FPS_30, 0, r, &TrackerConfig::default());
    }

    #[test]
    fn audio_pipelines(samples in proptest::collection::vec(prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(0.0f32), -1.0f32..1.0], 0..4000), rate in prop_oneof![Just(8000u32), Just(44_100u32), Just(48_000u32)], stereo in any::<bool>()) {
        let channels = if stereo { 2 } else { 1 };
        let mut s = samples;
        if stereo && s.len() % 2 == 1 { s.pop(); }
        if let Some(a) = audio(s, rate, channels) {
            if let Ok(an) = analyze_beats(&a, &BeatConfig::default()) {
                let _ = beat_markers(&an, 4);
            }
            let _ = detect_speech(&a, &VadConfig::default());
            let _ = detect_silences(&a, &VadConfig::default(), 0.2);
        }
    }
}

#[test]
fn empty_inputs_are_typed_errors_or_empty_results() {
    assert!(
        detect_scenes(&[], FrameRate::FPS_30, &SceneConfig::default())
            .unwrap()
            .is_empty()
    );
    assert!(plan_stabilization(&[], &StabilizeConfig::default()).is_err());
    assert!(
        estimate_path(&[], &MotionConfig::default()).is_err()
            || estimate_path(&[], &MotionConfig::default())
                .unwrap()
                .is_empty()
    );
    let silent = Audio::from_interleaved(48_000, 1, vec![]).ok();
    if let Some(a) = silent {
        assert!(analyze_beats(&a, &BeatConfig::default()).is_err());
    }
}
