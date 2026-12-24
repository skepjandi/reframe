#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! The audio mix: analytic levels, timing, speed, fades and presets.

mod common;

use common::*;
use reframe_audio::fft::dominant_frequency;
use reframe_core::audio::{Duck, VocalIsolation};
use reframe_core::clip::ClipKind;
use reframe_core::keyframe::{Interpolation, Keyframe, KeyframeTrack};
use reframe_core::project::Id;
use reframe_core::property::PropertyPath;
use reframe_core::rational::Rational;
use reframe_core::speed::{Speed, SpeedCurve, SpeedPoint};
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_render::{MixOptions, RenderError};

const SEC: i64 = TICKS_PER_SECOND;

fn secs(s: f64) -> Ticks {
    Ticks((s * SEC as f64) as i64)
}

fn mono(a: &Audio) -> Vec<f32> {
    a.samples()
        .chunks_exact(usize::from(a.channels()))
        .map(|f| f[0])
        .collect()
}

/// A project with one audio clip of `source` (frames at 48 kHz) lasting `frames` frames.
fn one_clip(source: &Audio, frames: i64) -> (Fixture, Id) {
    let mut fx = Fixture::new();
    let asset = fx.audio_file("a.wav", source);
    let t = fx.audio_track();
    let c = fx.clip(t, ClipKind::Media { asset }, 0, frames, 0);
    (fx, c)
}

fn full(fx: &Fixture, frames: i64) -> Audio {
    fx.renderer()
        .audio_mix(&fx.project, Ticks(0)..at(frames))
        .unwrap()
}

#[test]
fn an_untouched_clip_plays_back_unchanged() {
    let src = sine(48_000, 2, 48_000, 440.0, 0.5);
    let (fx, _) = one_clip(&src, 10);
    fx.check();
    let out = full(&fx, 10);
    assert_eq!(
        (out.sample_rate(), out.channels(), out.frames()),
        (48_000, 2, 48_000)
    );
    let err = out
        .samples()
        .iter()
        .zip(src.samples())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(err < 1e-3, "16-bit WAV round trip: {err}");
}

#[test]
fn speed_curve_audio_uses_integrated_time_map_and_keeps_pitch() {
    let src = sine(48_000, 2, 144_000, 440.0, 0.4);
    let (mut fx, clip) = one_clip(&src, 20);
    fx.clip_mut(clip).speed.curve = Some(SpeedCurve {
        points: vec![
            SpeedPoint::new(Ticks::ZERO, Rational::ONE),
            SpeedPoint::new(secs(1.0), Rational::ONE),
            SpeedPoint::new(secs(2.0), Rational::new(2, 1).unwrap()),
        ],
    });
    fx.check();
    let out = full(&fx, 20);
    assert_eq!(out.frames(), 96_000);
    for (start, end) in [(8_000, 40_000), (56_000, 88_000)] {
        let segment = Audio::from_interleaved(48_000, 1, mono(&out)[start..end].to_vec()).unwrap();
        assert!(
            (dominant_frequency(segment.samples(), 48_000).unwrap() - 440.0).abs() < 8.0,
            "pitch changed in output samples {start}..{end}"
        );
    }
}

/// Presets go far past the rates a plain stretch takes, and the sound stays in one piece: no clicks
/// where the rate changes.
#[test]
fn every_speed_preset_plays_without_clicks() {
    let src = sine(48_000, 2, 4 * 48_000, 440.0, 0.4);
    let steepest = 0.4 * std::f32::consts::TAU * 440.0 / 48_000.0;
    for preset in reframe_core::speed::SpeedPreset::ALL {
        let (mut fx, clip) = one_clip(&src, 40);
        let curve = preset.curve_for_source(secs(4.0)).unwrap();
        fx.clip_mut(clip).speed.curve = Some(curve);
        let out = mono(&full(&fx, 40));
        let jump = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 1.5 * steepest, "{}: a step of {jump}", preset.name());
        assert!(peak_of(&out) > 0.3, "{} lost the sound", preset.name());
    }
}

fn peak_of(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |top, s| top.max(s.abs()))
}

#[test]
fn gain_is_in_decibels() {
    let src = sine(48_000, 2, 48_000, 440.0, 0.5);
    let (mut fx, c) = one_clip(&src, 10);
    fx.clip_mut(c).audio.gain_db = -6.0206;
    assert!((peak(&full(&fx, 10)) - 0.25).abs() < 0.002);
    fx.clip_mut(c).audio.gain_db = 6.0206;
    let p = peak(&full(&fx, 10));
    assert!(p > 0.9 && p <= 1.0, "boosted and soft limited: {p}");
    fx.clip_mut(c).audio.gain_db = 0.0;
    fx.clip_mut(c).audio.mute = true;
    let out = full(&fx, 10);
    assert_eq!(out.frames(), 48_000);
    assert_eq!(peak(&out), 0.0, "muted");
}

#[test]
fn pan_is_constant_power() {
    let src = sine(48_000, 2, 48_000, 440.0, 0.4);
    let (mut fx, c) = one_clip(&src, 10);
    fx.clip_mut(c).audio.pan = -1.0;
    let out = full(&fx, 10);
    let (mut l, mut r) = (0.0_f32, 0.0_f32);
    for f in out.samples().as_chunks::<2>().0 {
        l = l.max(f[0].abs());
        r = r.max(f[1].abs());
    }
    assert!(
        (l - 0.4 * std::f32::consts::SQRT_2).abs() < 0.01,
        "left {l}"
    );
    assert!(r < 1e-6, "right {r}");
    fx.clip_mut(c).audio.pan = 1.0;
    let out = full(&fx, 10);
    let l = out
        .samples()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f[0].abs())
        .fold(0.0, f32::max);
    assert!(l < 1e-6);
}

#[test]
fn pan_keyframes_animate_constant_power_panning() {
    let source = Audio::from_interleaved(48_000, 2, vec![0.25; 96_000]).unwrap();
    let (mut fx, clip) = one_clip(&source, 10);
    let track = KeyframeTrack::new(vec![
        Keyframe {
            time: Ticks::ZERO,
            value: (-1.0).into(),
            interpolation: Interpolation::Linear,
        },
        Keyframe {
            time: at(10),
            value: (1.0).into(),
            interpolation: Interpolation::Linear,
        },
    ])
    .unwrap();
    fx.clip_mut(clip).keyframes.insert(PropertyPath::Pan, track);
    let output = full(&fx, 10);
    let frame = |index: usize| &output.samples()[index * 2..index * 2 + 2];
    assert!((frame(0)[0] - 0.25 * std::f32::consts::SQRT_2).abs() < 0.002);
    assert!(frame(0)[1].abs() < 1e-6);
    assert!((frame(24_000)[0] - 0.25).abs() < 0.002);
    assert!((frame(24_000)[1] - 0.25).abs() < 0.002);
    assert!(frame(47_999)[0].abs() < 0.002);
    assert!((frame(47_999)[1] - 0.25 * std::f32::consts::SQRT_2).abs() < 0.002);
}

#[test]
fn fades_ramp_the_gain() {
    let (mut fx, c) = one_clip(&dc(48_000, 48_000, 0.5), 10);
    fx.clip_mut(c).audio.fade_in = secs(0.4);
    fx.clip_mut(c).audio.fade_out = secs(0.4);
    fx.check();
    let m = mono(&full(&fx, 10));
    let at_s = |s: f64| m[(s * 48_000.0) as usize];
    assert!(at_s(0.0).abs() < 0.01, "starts silent");
    assert!(
        (at_s(0.2) - 0.25).abs() < 0.01,
        "half way up: {}",
        at_s(0.2)
    );
    assert!((at_s(0.5) - 0.5).abs() < 0.001, "full level in the middle");
    assert!(
        (at_s(0.8) - 0.25).abs() < 0.01,
        "half way down: {}",
        at_s(0.8)
    );
    assert!(m[m.len() - 1].abs() < 0.01, "ends silent");
}

#[test]
fn keyframed_volume_follows_the_curve_in_decibels() {
    let (mut fx, c) = one_clip(&dc(48_000, 48_000, 0.5), 10);
    let track = KeyframeTrack::new(vec![
        Keyframe {
            time: Ticks(0),
            value: (0.0).into(),
            interpolation: Interpolation::Linear,
        },
        Keyframe {
            time: at(10),
            value: (-20.0).into(),
            interpolation: Interpolation::Linear,
        },
    ])
    .unwrap();
    fx.clip_mut(c).keyframes.insert(PropertyPath::Volume, track);
    fx.check();
    let m = mono(&full(&fx, 10));
    let db = |i: usize| 20.0 * (m[i] / 0.5).log10();
    assert!(db(0).abs() < 0.2, "start 0 dB: {}", db(0));
    assert!(
        (db(24_000) + 10.0).abs() < 0.3,
        "middle -10 dB: {}",
        db(24_000)
    );
    assert!(
        (db(47_999) + 20.0).abs() < 0.3,
        "end -20 dB: {}",
        db(47_999)
    );
}

#[test]
fn start_and_trim_place_the_sound() {
    let ramp: Vec<f32> = (0..96_000).flat_map(|i| [i as f32 / 96_000.0; 2]).collect();
    let src = Audio::from_interleaved(48_000, 2, ramp).unwrap();
    let mut fx = Fixture::new();
    let asset = fx.audio_file("r.wav", &src);
    let t = fx.audio_track();
    // Source seconds 0.5..1.0 placed at timeline 1.0..1.5.
    fx.clip(t, ClipKind::Media { asset }, 10, 5, 5);
    fx.check();
    let out = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(20))
        .unwrap();
    let m = mono(&out);
    assert_eq!(m.len(), 96_000);
    assert!(
        m[..47_900].iter().all(|v| *v == 0.0),
        "silence before the clip"
    );
    assert!((m[48_100] - 0.25).abs() < 0.002, "{}", m[48_100]);
    assert!((m[71_000] - 0.5 * (0.5 + 23_000.0 / 48_000.0)).abs() < 0.003);
    assert!(m[72_100..].iter().all(|v| *v == 0.0), "silence after");
}

#[test]
fn ranges_are_sample_exact_slices_of_the_whole() {
    let src = sine(48_000, 2, 96_000, 300.0, 0.5);
    let (fx, _) = one_clip(&src, 20);
    let r = fx.renderer();
    let whole = r.audio_mix(&fx.project, Ticks(0)..at(20)).unwrap();
    let part = r.audio_mix(&fx.project, at(7)..at(13)).unwrap();
    assert_eq!(part.frames(), 28_800);
    assert_eq!(
        part.samples(),
        &whole.samples()[2 * 33_600..2 * (33_600 + 28_800)]
    );
    let empty = r.audio_mix(&fx.project, at(5)..at(5)).unwrap();
    assert_eq!(empty.frames(), 0);
    let past = r.audio_mix(&fx.project, at(30)..at(31)).unwrap();
    assert_eq!(peak(&past), 0.0);
    assert_eq!(past.frames(), 48_000 / 10);
    assert!(r.audio_mix(&fx.project, at(5)..at(4)).is_err());
}

#[test]
fn sources_mix_additively() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("a.wav", &dc(48_000, 48_000, 0.2));
    let b = fx.audio_file("b.wav", &dc(48_000, 48_000, 0.3));
    let t1 = fx.audio_track();
    let t2 = fx.audio_track();
    fx.clip(t1, ClipKind::Media { asset: a }, 0, 10, 0);
    fx.clip(t2, ClipKind::Media { asset: b }, 5, 5, 0);
    fx.check();
    let m = mono(&full(&fx, 10));
    assert!((m[10_000] - 0.2).abs() < 2e-3);
    assert!(
        (m[30_000] - 0.5).abs() < 2e-3,
        "overlap sums: {}",
        m[30_000]
    );
}

#[test]
fn double_speed_keeps_pitch_and_halves_the_length() {
    let src = sine(48_000, 2, 96_000, 440.0, 0.5);
    let (mut fx, c) = one_clip(&src, 10);
    fx.clip_mut(c).trim_in = Ticks(0);
    fx.clip_mut(c).speed = Speed::constant(Rational::from_int(2));
    fx.check();
    let out = full(&fx, 10);
    assert_eq!(out.frames(), 48_000);
    let freq = dominant_frequency(&mono(&out)[4_800..43_200], 48_000).unwrap();
    assert!((freq - 440.0).abs() < 8.0, "pitch preserved: {freq} Hz");
    assert!(peak(&out) > 0.4, "level preserved");
}

#[test]
fn half_speed_stretches() {
    let src = sine(48_000, 2, 24_000, 440.0, 0.5);
    let (mut fx, c) = one_clip(&src, 10);
    fx.clip_mut(c).speed = Speed::constant(Rational::new(1, 2).unwrap());
    fx.check();
    let out = full(&fx, 10);
    assert_eq!(out.frames(), 48_000);
    let freq = dominant_frequency(&mono(&out)[4_800..43_200], 48_000).unwrap();
    assert!((freq - 440.0).abs() < 8.0, "{freq}");
}

#[test]
fn extreme_speeds_play_as_varispeed() {
    let src = sine(48_000, 2, 48_000 * 10, 100.0, 0.5);
    let (mut fx, c) = one_clip(&src, 20);
    fx.clip_mut(c).duration = at(10);
    fx.clip_mut(c).speed = Speed::constant(Rational::from_int(10));
    let out = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(10))
        .unwrap();
    assert_eq!(out.frames(), 48_000);
    let freq = dominant_frequency(&mono(&out)[4_800..43_200], 48_000).unwrap();
    assert!(
        (freq - 1000.0).abs() < 25.0,
        "10x varispeed shifts 100 Hz to 1 kHz: {freq}"
    );
}

#[test]
fn reversed_clips_play_backwards() {
    let ramp: Vec<f32> = (0..48_000).flat_map(|i| [i as f32 / 96_000.0; 2]).collect();
    let src = Audio::from_interleaved(48_000, 2, ramp).unwrap();
    let (mut fx, c) = one_clip(&src, 10);
    let fwd = mono(&full(&fx, 10));
    fx.clip_mut(c).speed.reverse = true;
    let back = mono(&full(&fx, 10));
    assert!(fwd[100] < fwd[40_000]);
    assert!(back[100] > back[40_000], "{} {}", back[100], back[40_000]);
    for i in [0, 1_000, 24_000, 47_000] {
        assert!((back[i] - fwd[47_999 - i]).abs() < 2e-3, "mirror at {i}");
    }
}

#[test]
fn video_sound_is_mixed_unless_muted_and_stills_are_silent() {
    let mut fx = Fixture::new();
    write_video_with_audio(&fx.media("v.mkv"), W, H, fps(), 10, 440.0, 0.5);
    let v = fx.asset(reframe_core::project::AssetKind::Video, "v.mkv");
    let c = fx.main_clip(v, 0, 10, 0);
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Media { asset: img }, 0, 10, 0);
    fx.check();
    let r = fx.renderer();
    let plan = r.audio_plan(&fx.project, MixOptions::default()).unwrap();
    assert_eq!(plan.source_count(), 1, "the still has no sound");
    let out = plan.mix(Ticks(0)..at(10)).unwrap();
    assert!(peak(&out) > 0.4);
    let f = dominant_frequency(&mono(&out), 48_000).unwrap();
    assert!((f - 440.0).abs() < 4.0, "{f}");
    fx.clip_mut(c).audio.mute = true;
    let plan = r.audio_plan(&fx.project, MixOptions::default()).unwrap();
    assert_eq!(plan.source_count(), 0);
    assert_eq!(peak(&plan.mix(Ticks(0)..at(10)).unwrap()), 0.0);
}

#[test]
fn a_video_without_an_audio_stream_is_silent() {
    let mut fx = Fixture::new();
    let v = fx.video("silent.mkv", 6);
    fx.main_clip(v, 0, 6, 0);
    let plan = fx
        .renderer()
        .audio_plan(&fx.project, MixOptions::default())
        .unwrap();
    assert_eq!(plan.source_count(), 0);
}

#[test]
fn mix_formats() {
    let src = sine(48_000, 2, 48_000, 440.0, 0.5);
    let (fx, _) = one_clip(&src, 10);
    let r = fx.renderer();
    let m = r
        .audio_plan(
            &fx.project,
            MixOptions {
                sample_rate: 44_100,
                channels: 1,
            },
        )
        .unwrap()
        .mix(Ticks(0)..at(10))
        .unwrap();
    assert_eq!(
        (m.sample_rate(), m.channels(), m.frames()),
        (44_100, 1, 44_100)
    );
    let f = dominant_frequency(m.samples(), 44_100).unwrap();
    assert!((f - 440.0).abs() < 4.0);
    let six = r
        .audio_plan(
            &fx.project,
            MixOptions {
                sample_rate: 48_000,
                channels: 6,
            },
        )
        .unwrap();
    assert_eq!(six.config().channels, 6);
    assert_eq!(six.mix(Ticks(0)..at(1)).unwrap().channels(), 6);
    assert!(
        r.audio_plan(
            &fx.project,
            MixOptions {
                sample_rate: 44_101,
                channels: 2
            }
        )
        .is_err()
    );
    assert!(
        r.audio_plan(
            &fx.project,
            MixOptions {
                sample_rate: 48_000,
                channels: 3
            }
        )
        .unwrap()
        .mix(Ticks(0)..at(1))
        .is_err()
    );
}

#[test]
fn voice_effects_change_the_sound_and_unknown_ones_fail() {
    let src = sine(48_000, 2, 48_000, 300.0, 0.4);
    let (mut fx, c) = one_clip(&src, 10);
    let plain = full(&fx, 10);
    for id in [
        "chipmunk",
        "deep",
        "robot",
        "echo",
        "telephone",
        "megaphone",
        "cave",
    ] {
        fx.clip_mut(c).audio.voice_effect = Some(id.to_owned());
        let out = full(&fx, 10);
        assert_eq!(out.frames(), plain.frames(), "{id}");
        assert_ne!(out.samples(), plain.samples(), "{id} changes the signal");
    }
    fx.clip_mut(c).audio.voice_effect = Some("nope".to_owned());
    assert_eq!(full(&fx, 10).samples(), plain.samples(), "skipped");
    assert_eq!(reframe_render::unavailable(&fx.project)[0].what, "voice");
}

#[test]
fn loudness_normalize_targets_minus_14_lufs() {
    let src = sine(48_000, 2, 48_000 * 3, 997.0, 0.03);
    let (mut fx, c) = one_clip(&src, 30);
    fx.clip_mut(c).audio.loudness_normalize = true;
    fx.check();
    let out = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(30))
        .unwrap();
    let lufs = reframe_audio::loudness::measure(&out)
        .unwrap()
        .integrated_lufs
        .unwrap();
    assert!((lufs + 14.0).abs() < 0.5, "{lufs}");
    let (fx2, _) = one_clip(&Audio::silence(48_000, 2, 48_000).unwrap(), 10);
    let mut fx2 = fx2;
    let id = fx2.project.timeline.audio[0].clips[0].id;
    fx2.clip_mut(id).audio.loudness_normalize = true;
    let silent = fx2
        .renderer()
        .audio_mix(&fx2.project, Ticks(0)..at(10))
        .unwrap();
    assert_eq!(peak(&silent), 0.0, "silence stays silent");
}

#[test]
fn compound_clips_carry_their_inner_sound() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("a.wav", &dc(48_000, 48_000, 0.3));
    let inner_audio_track = fx.project.alloc_id();
    let inner_main = fx.project.alloc_id();
    let inner_clip = fx.project.alloc_id();
    let mut inner = reframe_core::Timeline::new(inner_main);
    inner.audio.push(reframe_core::project::Track {
        id: inner_audio_track,
        clips: vec![reframe_core::Clip::media(
            inner_clip,
            a,
            at(0),
            at(10),
            at(0),
        )],
        ..reframe_core::project::Track::new(inner_audio_track)
    });
    let id = fx.project.alloc_id();
    let mut outer = reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        at(2),
        at(6),
        at(0),
    );
    outer.audio.gain_db = -6.0206;
    fx.project.timeline.main.clips.push(outer);
    fx.check();
    let m = mono(&full(&fx, 10));
    assert!(
        m[..9_000].iter().all(|v| v.abs() < 1e-6),
        "silent before the compound starts"
    );
    assert!(
        (m[20_000] - 0.15).abs() < 2e-3,
        "inner sound at the compound's gain: {}",
        m[20_000]
    );
    assert!(m[40_000].abs() < 1e-6, "silent after it ends (0.2 + 0.6 s)");
}

#[test]
fn a_missing_audio_file_names_the_asset() {
    let mut fx = Fixture::new();
    let a = fx.asset(reframe_core::project::AssetKind::Audio, "gone.wav");
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: a }, 0, 5, 0);
    let e = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(5))
        .unwrap_err();
    assert!(
        matches!(e, RenderError::MissingMedia { asset, .. } if asset == a.0),
        "{e:?}"
    );
}

#[test]
fn garbage_audio_is_a_media_error() {
    let mut fx = Fixture::new();
    std::fs::write(fx.media("bad.wav"), b"RIFFnonsense").unwrap();
    let a = fx.asset(reframe_core::project::AssetKind::Audio, "bad.wav");
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: a }, 0, 5, 0);
    let e = fx
        .renderer()
        .audio_mix(&fx.project, Ticks(0)..at(5))
        .unwrap_err();
    assert!(
        matches!(e, RenderError::Media { asset, .. } if asset == a.0),
        "{e:?}"
    );
}
#[test]
fn noise_reduction_flag_improves_snr_through_the_render_audio_path() {
    let rate = 48_000;
    let mut samples = Vec::with_capacity(rate * 2);
    let mut clean = Vec::with_capacity(rate);
    for i in 0..rate {
        let t = i as f32 / rate as f32;
        let voice = if (0.2..0.8).contains(&t) {
            0.2 * (std::f32::consts::TAU * 440.0 * t).sin()
        } else {
            0.0
        };
        let noise = 0.04
            * ((std::f32::consts::TAU * 1700.0 * t).sin()
                + 0.7 * (std::f32::consts::TAU * 2300.0 * t).sin());
        clean.push(voice);
        samples.extend([voice + noise, voice + noise]);
    }
    let source = Audio::from_interleaved(rate as u32, 2, samples).unwrap();
    let (mut fx, clip) = one_clip(&source, 10);
    let untreated = mono(&full(&fx, 10));
    fx.clip_mut(clip).audio.noise_reduction = true;
    let treated = mono(&full(&fx, 10));
    let signal_error_energy = |output: &[f32]| {
        let mut signal = 0.0;
        let mut error = 0.0;
        for i in 9_600..38_400 {
            signal += f64::from(clean[i]).powi(2);
            error += f64::from(output[i] - clean[i]).powi(2);
        }
        (signal, error)
    };
    let snr = |output: &[f32]| {
        let (signal, error) = signal_error_energy(output);
        10.0 * (signal / error).log10()
    };
    assert!(snr(&treated) > snr(&untreated) + 1.0);
}

#[test]
fn enhance_voice_flag_changes_audio_in_the_render_path() {
    let source = sine(48_000, 2, 48_000, 440.0, 0.1);
    let (mut fx, clip) = one_clip(&source, 10);
    let untreated = full(&fx, 10);
    fx.clip_mut(clip).audio.enhance_voice = true;
    let treated = full(&fx, 10);
    assert_ne!(treated.samples(), untreated.samples());
}

fn tone_component(audio: &Audio, hz: f32, start: usize, end: usize) -> f32 {
    let samples = audio.samples();
    let mut sum = 0.0_f64;
    for frame in start..end {
        let phase =
            std::f64::consts::TAU * f64::from(hz) * frame as f64 / f64::from(audio.sample_rate());
        sum += f64::from(samples[frame * usize::from(audio.channels())]) * phase.sin();
    }
    (2.0 * sum / (end - start) as f64) as f32
}

#[test]
fn auto_duck_attenuates_music_under_detected_speech_and_recovers() {
    let rate = 48_000_u32;
    let frames = rate as usize * 4;
    let music = sine(rate, 2, frames, 440.0, 0.3);
    let mut speech = vec![0.0_f32; frames * 2];
    for frame in rate as usize / 2..rate as usize * 3 / 2 {
        let sample = 0.5 * (std::f32::consts::TAU * 1000.0 * frame as f32 / rate as f32).sin();
        speech[2 * frame] = sample;
        speech[2 * frame + 1] = sample;
    }
    let speech = Audio::from_interleaved(rate, 2, speech).unwrap();
    let mut fx = Fixture::new();
    let music_asset = fx.audio_file("music.wav", &music);
    let speech_asset = fx.audio_file("speech.wav", &speech);
    let music_track = fx.audio_track();
    let speech_track = fx.audio_track();
    let music_clip = fx.clip(
        music_track,
        ClipKind::Media { asset: music_asset },
        0,
        40,
        0,
    );
    fx.clip(
        speech_track,
        ClipKind::Media {
            asset: speech_asset,
        },
        0,
        40,
        0,
    );
    fx.clip_mut(music_clip).audio.duck = Some(Duck {
        amount_db: 12.0,
        attack: Ticks(TICKS_PER_SECOND / 50),
        release: Ticks(TICKS_PER_SECOND / 2),
    });
    fx.check();
    let out = fx
        .renderer()
        .audio_mix(&fx.project, Ticks::ZERO..secs(4.0))
        .unwrap();
    let during = tone_component(&out, 440.0, 48_000 * 3 / 4, 48_000 * 5 / 4);
    let recovered = tone_component(&out, 440.0, 48_000 * 3, 48_000 * 4);
    let expected = 0.3 * 10.0_f32.powf(-12.0 / 20.0);
    assert!((during - expected).abs() < 0.01, "{during} != {expected}");
    assert!((recovered - 0.3).abs() < 0.01, "{recovered} != 0.3");
}

#[test]
fn render_vocal_modes_keep_center_or_sides() {
    let rate = 48_000_u32;
    let frames = rate as usize;
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in 0..frames {
        let t = frame as f32 / rate as f32;
        let center = 0.25 * (std::f32::consts::TAU * 440.0 * t).sin();
        let side = 0.15 * (std::f32::consts::TAU * 220.0 * t).sin();
        samples.push(center + side);
        samples.push(center - side);
    }
    let source = Audio::from_interleaved(rate, 2, samples).unwrap();
    let (mut fx, clip) = one_clip(&source, 10);
    fx.clip_mut(clip).audio.vocal_isolation = VocalIsolation::Remove;
    let preview = fx
        .renderer()
        .audio_mix(&fx.project, Ticks::ZERO..at(10))
        .unwrap();
    assert!(
        preview
            .samples()
            .as_chunks::<2>()
            .0
            .iter()
            .all(|f| (f[0] + f[1]).abs() < 1e-5)
    );

    fx.clip_mut(clip).audio.vocal_isolation = VocalIsolation::Isolate;
    let isolated = fx
        .renderer()
        .audio_mix(&fx.project, Ticks::ZERO..at(10))
        .unwrap();
    assert!(
        isolated
            .samples()
            .as_chunks::<2>()
            .0
            .iter()
            .all(|f| (f[0] - f[1]).abs() < 1e-5)
    );
}
#[test]
fn track_mute_and_solo_filter_the_export_audio_plan() {
    let source = sine(48_000, 2, 48_000, 440.0, 0.2);
    let (mut fx, _) = one_clip(&source, 10);
    let asset = fx.project.assets[0].id;
    let second = fx.audio_track();
    fx.clip(second, ClipKind::Media { asset }, 0, 10, 0);
    fx.project.timeline.audio[0].muted = true;
    let plan = fx
        .renderer()
        .audio_plan(&fx.project, MixOptions::default())
        .unwrap();
    assert_eq!(plan.source_count(), 1);
    fx.project.timeline.audio[0].muted = false;
    fx.project.timeline.audio[1].solo = true;
    let plan = fx
        .renderer()
        .audio_plan(&fx.project, MixOptions::default())
        .unwrap();
    assert_eq!(plan.source_count(), 1);
}

fn loud(samples: &[f32]) -> f32 {
    let power: f32 = samples.iter().map(|s| s * s).sum();
    (power / samples.len() as f32).sqrt()
}

/// A tone that swells and falls, with noise, so that every second differs.
fn wavy(seconds: f64) -> Audio {
    let frames = (seconds * 48_000.0) as usize;
    let mut noise = 1_u32;
    let samples = (0..frames).flat_map(|i| {
        let t = i as f64 / 48_000.0;
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = f64::from(noise >> 16) / 65_536.0 - 0.5;
        let level = 0.25 + 0.15 * (t * 0.9).sin();
        let tone = (t * 440.0 * std::f64::consts::TAU).sin() * level;
        [
            (tone + hiss * 0.01) as f32,
            (tone * 0.5 - hiss * 0.01) as f32,
        ]
    });
    Audio::from_interleaved(48_000, 2, samples.collect()).unwrap()
}

/// Whatever the order and size of the parts asked for, they are the parts of one mix.
#[test]
fn parts_of_a_mix_are_the_same_in_any_order() {
    type Change = fn(&mut reframe_core::Clip);
    let changes: [(&str, Change); 9] = [
        ("as it is", |_| ()),
        ("reversed", |c| c.speed.reverse = true),
        ("faster", |c| {
            c.speed.rate = Rational::new(3, 2).unwrap();
        }),
        ("slower and reversed", |c| {
            c.speed.rate = Rational::new(1, 2).unwrap();
            c.speed.reverse = true;
        }),
        ("cleaned", |c| {
            c.audio.noise_reduction = true;
            c.audio.hum_removal = true;
        }),
        ("enhanced", |c| c.audio.enhance_voice = true),
        ("in a cave", |c| c.audio.voice_effect = Some("cave".into())),
        ("deep", |c| c.audio.voice_effect = Some("deep".into())),
        ("normalized", |c| c.audio.loudness_normalize = true),
    ];
    let (mut fx, clip) = one_clip(&wavy(50.0), 25 * 10);
    let original = fx.clip_mut(clip).clone();
    for (name, change) in changes {
        for seconds in [12, 33] {
            *fx.clip_mut(clip) = original.clone();
            change(fx.clip_mut(clip));
            fx.clip_mut(clip).duration = secs(f64::from(seconds));
            let speed = fx.clip_mut(clip).speed.rate.to_f64();
            // Pieces work alike for every effect; the long clip shows it for the slowest three.
            let long = ["faster", "cleaned", "in a cave"].contains(&name);
            if f64::from(seconds) * speed > 50.0 || (seconds > 30 && !long) {
                continue;
            }
            let whole = full(&fx, i64::from(seconds) * 10);
            assert!(loud(whole.samples()) > 0.01, "{name}");
            let plan = fx
                .renderer()
                .audio_plan(&fx.project, MixOptions::default())
                .unwrap();
            for (from, length) in [(9.7, 1.3), (9.99, 0.2), (0.0, 0.5), (1.99, 9.0), (6.0, 4.9)] {
                let part = plan.mix(secs(from)..secs(from + length)).unwrap();
                let at = (from * 48_000.0) as usize * 2;
                let expected = &whole.samples()[at..at + part.samples().len()];
                let worst = part
                    .samples()
                    .iter()
                    .zip(expected)
                    .map(|(a, b)| (a - b).abs());
                let worst = worst.fold(0.0, f32::max);
                assert!(
                    worst < 1e-4,
                    "{name}, {seconds} s, from {from}: off by {worst}"
                );
            }
        }
    }
}

/// A long clip is treated in pieces of ten seconds. Where they meet nothing clicks, and the sound is
/// what treating the whole clip at once gives.
#[test]
fn pieces_of_a_long_clip_meet_without_a_click() {
    let whole = wavy(45.0);
    let (mut fx, clip) = one_clip(&whole, 45 * 10);
    fx.clip_mut(clip).audio.enhance_voice = true;
    let made = full(&fx, 45 * 10);
    let config = reframe_ai::audio::VoiceEnhanceConfig::default();
    let expected = reframe_ai::audio::enhance_voice(&whole, &config).unwrap();
    let limited = |x: f32| reframe_audio::mixer::soft_clip(x, 0.8);
    let pairs = made.samples().iter().zip(expected.samples());
    let worst = pairs
        .map(|(a, b)| (a - limited(*b)).abs())
        .fold(0.0, f32::max);
    assert!(worst < 2e-3, "off by {worst}");

    fx.clip_mut(clip).audio.enhance_voice = false;
    fx.clip_mut(clip).speed.rate = Rational::new(4, 5).unwrap();
    let made = full(&fx, 45 * 10);
    let left: Vec<f32> = made.samples().iter().step_by(2).copied().collect();
    let step = |range: std::ops::Range<usize>| {
        let steps = left[range].windows(2).map(|pair| (pair[1] - pair[0]).abs());
        steps.fold(0.0, f32::max)
    };
    let usual = step(48_000 * 2..48_000 * 9);
    for seam in [10, 20, 30, 40] {
        let near = step(48_000 * seam - 2400..48_000 * seam + 2400);
        assert!(
            near < usual * 1.5,
            "a click at {seam} s: {near}, usually {usual}"
        );
    }
}

/// Playback of a long project: the plan opens no file, the sound at the playhead is there soon, and
/// an edit makes nothing again that did not change.
#[test]
fn live_sound_is_ready_soon_and_kept_over_an_edit() {
    use std::time::{Duration, Instant};
    let source = wavy(20.0);
    let mut fx = Fixture::new();
    let asset = fx.audio_file("tone.wav", &source);
    let clips: Vec<Id> = (0..180)
        .map(|n| fx.main_clip(asset, n * 20 * 10, 20 * 10, 0))
        .collect();
    fx.clip_mut(clips[91]).audio.noise_reduction = true;
    let renderer = fx.renderer();
    let cache = reframe_render::SoundCache::live();
    let started = Instant::now();
    let mixer = renderer.live_audio(&fx.project, &cache).unwrap();
    let planned = started.elapsed();
    assert_eq!(mixer.end_frame(), 3600 * 48_000);
    let ready = |mixer: &reframe_audio::mixer::Mixer, second: i64| {
        let started = Instant::now();
        while !mixer.prepare(second * 48_000, 4800, 0) {
            assert!(started.elapsed() < Duration::from_secs(20), "never ready");
            std::thread::sleep(Duration::from_millis(1));
        }
        started.elapsed()
    };
    let first = ready(&mixer, 30 * 60);
    println!("planned in {planned:?}, ready after {first:?}");
    let mut mixer = mixer;
    let mut heard = vec![0.0; 9600];
    mixer.render_block(30 * 60 * 48_000, &mut heard).unwrap();
    assert!(loud(&heard) > 0.05);

    // Noise reduction takes longer: until it is there the clip plays without it.
    let at = 91 * 20;
    ready(&mixer, at);
    mixer.render_block(at * 48_000, &mut heard).unwrap();
    assert!(loud(&heard) > 0.05);
    let waited = Instant::now();
    while cache.is_preparing() {
        assert!(waited.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    }

    fx.clip_mut(clips[90]).audio.gain_db = -6.0;
    let mut edited = renderer.live_audio(&fx.project, &cache).unwrap();
    assert!(
        edited.prepare(30 * 60 * 48_000, 4800, 0),
        "nothing to make again"
    );
    let mut quieter = vec![0.0; 9600];
    mixer.render_block(30 * 60 * 48_000, &mut heard).unwrap();
    edited.render_block(30 * 60 * 48_000, &mut quieter).unwrap();
    let ratio = loud(&quieter) / loud(&heard);
    assert!((ratio - 0.501).abs() < 0.01, "{ratio}");
}
