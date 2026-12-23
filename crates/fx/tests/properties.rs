//! Property tests over the registries: arbitrary in-range parameters never panic, never change
//! dimensions, and arbitrary hostile numbers are rejected with typed errors.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proptest::prelude::*;
use reframe_frame::Frame;
use reframe_fx::effects::{self, Context, ParamKind, Params};
use reframe_fx::{FxError, filters};

fn is_bad_param(e: &FxError) -> bool {
    matches!(e, FxError::BadParam { .. })
}

fn frame(w: u32, h: u32, seed: u8) -> Frame {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..w * h {
        let v = (i as u8).wrapping_mul(31).wrapping_add(seed);
        data.extend_from_slice(&[
            v,
            v.wrapping_mul(3),
            v.wrapping_add(90),
            255 - (i % 200) as u8,
        ]);
    }
    Frame::from_rgba(w, h, data).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn effects_with_arbitrary_in_range_params_keep_size_and_never_panic(
        w in 1u32..40,
        h in 1u32..40,
        seed in any::<u8>(),
        t in 0.0f64..120.0,
        unit in proptest::collection::vec(0.0f64..=1.0, 16),
    ) {
        let f = frame(w, h, seed);
        for d in effects::all() {
            let mut p = Params::new();
            for (spec, u) in d.params.iter().zip(unit.iter().cycle()) {
                let mut v = spec.min + (spec.max - spec.min) * u;
                if matches!(spec.kind, ParamKind::Int | ParamKind::Bool | ParamKind::Seed) {
                    v = v.round();
                }
                p.set(spec.name, v);
            }
            let out = d.apply(&f, &p, &Context::at(t)).unwrap_or_else(|e| panic!("{}: {e}", d.id));
            prop_assert_eq!((out.width(), out.height()), (w, h), "{}", d.id);
            let again = d.apply(&f, &p, &Context::at(t)).unwrap();
            prop_assert_eq!(out, again, "{} deterministic", d.id);
        }
    }

    #[test]
    fn hostile_numbers_are_rejected_not_panicked_on(
        which in 0usize..64,
        bad in prop_oneof![
            Just(f64::NAN), Just(f64::INFINITY), Just(f64::NEG_INFINITY),
            Just(1.0e300), Just(-1.0e300), any::<f64>(),
        ],
    ) {
        let f = frame(8, 8, 1);
        let all = effects::all();
        let d = all[which % all.len()];
        if let Some(spec) = d.params.first() {
            let p = Params::new().with(spec.name, bad);
            match d.apply(&f, &p, &Context::at(0.0)) {
                Ok(out) => prop_assert!(spec.min <= bad && bad <= spec.max && (out.width(), out.height()) == (8, 8)),
                Err(e) => prop_assert!(is_bad_param(&e)),
            }
        }
        let p = Params::new().with("no_such_param", 1.0);
        prop_assert!(matches!(d.apply(&f, &p, &Context::at(0.0)), Err(FxError::UnknownParam(_))));
        for t in [f64::NAN, f64::INFINITY] {
            prop_assert!(matches!(d.apply_default(&f, &Context::at(t)), Err(FxError::BadTime(_))));
        }
    }

    #[test]
    fn filters_keep_alpha_and_size_on_arbitrary_frames(w in 1u32..30, h in 1u32..30, seed in any::<u8>()) {
        let f = frame(w, h, seed);
        for filter in filters::all() {
            let out = filter.apply(&f).unwrap();
            prop_assert_eq!((out.width(), out.height()), (w, h));
            for (a, b) in out.data().as_chunks::<4>().0.iter().zip(f.data().as_chunks::<4>().0.iter()) {
                prop_assert_eq!(a[3], b[3]);
            }
        }
    }

    #[test]
    fn text_with_arbitrary_strings_never_panics(s in "\\PC{0,40}", size in 1.0f32..80.0) {
        let style = reframe_fx::text::TextStyle { size, ..Default::default() };
        let r = reframe_fx::text::render_text_detailed(&style, &s);
        prop_assert!(r.is_ok(), "{:?}", r.err());
    }
}
