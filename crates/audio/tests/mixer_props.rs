#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Property tests for the mixer: sample-exact placement, linearity, commutativity, block
//! invariance and never-panic on hostile parameters.

use proptest::prelude::*;
use reframe_audio::mixer::{AudioSource, Limit, MixConfig, Mixer, mix};
use reframe_core::Ticks;
use reframe_frame::Audio;

const R: u32 = 48_000;

fn at(n: i64) -> Ticks {
    Ticks::from_samples(R, n).unwrap()
}

fn cfg(ch: u16) -> MixConfig {
    MixConfig {
        limit: Limit::Off,
        ..MixConfig::new(R, ch)
    }
}

fn audio(ch: u16, samples: Vec<f32>) -> Audio {
    let n = samples.len() / usize::from(ch) * usize::from(ch);
    Audio::from_interleaved(R, ch, samples[..n].to_vec()).unwrap()
}

fn clip(ch: u16) -> impl Strategy<Value = Audio> {
    proptest::collection::vec(-1.0f32..1.0, 1..300)
        .prop_map(move |s| audio(ch, s.into_iter().chain([0.5, 0.25]).collect()))
}

fn render(sources: Vec<AudioSource>, ch: u16, frames: i64) -> Vec<f32> {
    mix(sources, cfg(ch), Ticks::ZERO..at(frames))
        .unwrap()
        .into_samples()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn impulse_lands_on_exactly_its_start_frame(start in 0i64..5000, len in 1usize..50) {
        let mut s = vec![0.0f32; len];
        s[0] = 1.0;
        let src = AudioSource::from_audio(audio(1, s)).at(at(start));
        let out = render(vec![src], 1, 6000);
        let hot: Vec<usize> = out.iter().enumerate().filter(|(_, v)| **v != 0.0).map(|(i, _)| i).collect();
        prop_assert_eq!(hot, vec![start as usize]);
        prop_assert_eq!(out[start as usize], 1.0);
    }

    #[test]
    fn whole_clip_is_copied_verbatim_at_any_offset(a in clip(2), start in -50i64..400) {
        let frames = a.frames() as i64;
        let out = render(vec![AudioSource::from_audio(a.clone()).at(at(start))], 2, 800);
        for f in 0..800i64 {
            let src = f - start;
            for c in 0..2usize {
                let want = if (0..frames).contains(&src) { a.samples()[src as usize * 2 + c] } else { 0.0 };
                prop_assert_eq!(out[f as usize * 2 + c], want);
            }
        }
    }

    #[test]
    fn mixing_is_commutative(a in clip(1), b in clip(1), c in clip(1), sa in 0i64..200, sb in 0i64..200, sc in 0i64..200) {
        let mk = |x: &Audio, s: i64| AudioSource::from_audio(x.clone()).at(at(s));
        let one = render(vec![mk(&a, sa), mk(&b, sb), mk(&c, sc)], 1, 700);
        let two = render(vec![mk(&c, sc), mk(&a, sa), mk(&b, sb)], 1, 700);
        for (x, y) in one.iter().zip(&two) {
            prop_assert!((x - y).abs() <= 1e-5, "{x} vs {y}");
        }
    }

    #[test]
    fn mixing_is_linear_in_the_sources(a in clip(1), b in clip(1), ga in -12.0f32..12.0, gb in -12.0f32..12.0) {
        let with = |x: &Audio, g: f32| {
            let mut s = AudioSource::from_audio(x.clone());
            s.gain_db = g;
            s
        };
        let both = render(vec![with(&a, ga), with(&b, gb)], 1, 700);
        let only_a = render(vec![with(&a, ga)], 1, 700);
        let only_b = render(vec![with(&b, gb)], 1, 700);
        for i in 0..both.len() {
            prop_assert!((both[i] - (only_a[i] + only_b[i])).abs() <= 1e-5);
        }
        // Scaling the gain scales the output.
        let doubled = render(vec![with(&a, ga + 6.0206)], 1, 700);
        for i in 0..only_a.len() {
            prop_assert!((doubled[i] - 2.0 * only_a[i]).abs() <= 1e-4);
        }
    }

    #[test]
    fn block_splitting_is_bit_identical(a in clip(2), block in 1usize..777, start in 0i64..100) {
        let src = AudioSource::from_audio(a).at(at(start));
        let whole = render(vec![src.clone()], 2, 900);
        let mut m = Mixer::new(cfg(2), vec![src]).unwrap();
        let mut parts = vec![0.0f32; 900 * 2];
        let mut f = 0usize;
        while f < 900 {
            let n = block.min(900 - f);
            m.render_block(f as i64, &mut parts[f * 2..(f + n) * 2]).unwrap();
            f += n;
        }
        prop_assert_eq!(whole, parts);
    }

    #[test]
    fn hostile_parameters_never_panic(
        gain in proptest::num::f32::ANY,
        pan in proptest::num::f32::ANY,
        speed in proptest::num::f32::ANY,
        start in proptest::num::i64::ANY,
        kf in proptest::collection::vec((proptest::num::i64::ANY, proptest::num::f32::ANY), 0..4),
        samples in proptest::collection::vec(proptest::num::f32::ANY, 0..64),
    ) {
        let mut s = AudioSource::from_audio(audio(1, samples));
        s.gain_db = gain;
        s.pan = pan;
        s.speed = speed;
        s.start = Ticks(start);
        s.volume_keyframes = kf.into_iter().map(|(t, g)| (Ticks(t), g)).collect();
        // Either a typed error or finite output; never a panic, never NaN in the master.
        if let Ok(out) = mix(vec![s], MixConfig::new(R, 2), Ticks::ZERO..at(256)) {
            prop_assert!(out.samples().iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn default_limiter_bounds_the_master(a in clip(1), g in 0.0f32..40.0) {
        let mut s = AudioSource::from_audio(a);
        s.gain_db = g;
        let out = mix(vec![s], MixConfig::new(R, 1), Ticks::ZERO..at(400)).unwrap();
        prop_assert!(out.samples().iter().all(|v| v.abs() <= 1.0));
    }
}
