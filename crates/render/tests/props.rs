#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! Property tests: arbitrary, hostile values never panic anywhere in the render path.

mod common;

use common::*;
use proptest::prelude::*;
use reframe_core::clip::ClipKind;
use reframe_core::time::Ticks;
use reframe_core::visual::{BlendMode, Mask, MaskShape};
use reframe_render::{ExportRequest, Preset, RenderOptions, Renderer, export};

fn any_f64() -> impl Strategy<Value = f64> {
    prop_oneof![
        3 => -1000.0_f64..1000.0,
        1 => Just(f64::NAN),
        1 => Just(f64::INFINITY),
        1 => Just(f64::NEG_INFINITY),
        1 => Just(0.0),
        1 => Just(-0.0),
        1 => Just(f64::MAX),
        1 => Just(f64::MIN_POSITIVE),
        1 => any::<f64>(),
    ]
}

fn unit_f64() -> impl Strategy<Value = f64> {
    prop_oneof![3 => 0.0_f64..=1.0, 1 => any_f64()]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn hostile_clip_numbers_never_panic(
        pos_x in any_f64(), pos_y in any_f64(), sx in any_f64(), sy in any_f64(),
        rot in any_f64(), opacity in any_f64(), brightness in any_f64(), contrast in any_f64(),
        crop in unit_f64(), anchor in unit_f64(),
        blend in 0usize..17, t in any::<i64>(),
    ) {
        let mut fx = Fixture::new();
        let img = fx.image("c.png", &marked_frame(W, H, 2));
        let c = fx.main_clip(img, 0, 4, 0);
        {
            let clip = fx.clip_mut(c);
            clip.transform.position_x = pos_x;
            clip.transform.position_y = pos_y;
            clip.transform.scale_x = sx;
            clip.transform.scale_y = sy;
            clip.transform.rotation = rot;
            clip.transform.crop.left = crop;
            clip.transform.anchor_x = anchor;
            clip.opacity = opacity;
            clip.adjustments.brightness = brightness;
            clip.adjustments.contrast = contrast;
            clip.blend = BlendMode::ALL[blend];
        }
        let r = fx.renderer();
        if let Ok(f) = r.render_frame(&fx.project, Ticks(t)) {
            prop_assert_eq!((f.width(), f.height()), (W, H));
        }
    }

    #[test]
    fn hostile_masks_never_panic(
        cx in any_f64(), cy in any_f64(), w in any_f64(), h in any_f64(), rot in any_f64(),
        feather in any_f64(), expansion in any_f64(), shape in 0usize..7, corner in any_f64(),
    ) {
        let mut fx = Fixture::new();
        let img = fx.image("c.png", &index_frame(W, H, 2));
        let c = fx.main_clip(img, 0, 4, 0);
        let shape = match shape {
            0 => MaskShape::Linear,
            1 => MaskShape::Mirror,
            2 => MaskShape::Circle,
            3 => MaskShape::Rectangle { corner_radius: corner },
            4 => MaskShape::Heart,
            5 => MaskShape::Star { points: 5, inner_ratio: corner },
            _ => MaskShape::Path {
                points: vec![
                    reframe_core::visual::PathPoint { x: cx, y: cy, handle_in: None, handle_out: None },
                    reframe_core::visual::PathPoint { x: w, y: h, handle_in: Some(reframe_core::visual::Point { x: rot, y: feather }), handle_out: None },
                    reframe_core::visual::PathPoint { x: 0.5, y: 0.9, handle_in: None, handle_out: None },
                ],
            },
        };
        let mut mask = Mask::new(shape);
        mask.center_x = cx;
        mask.center_y = cy;
        mask.width = w;
        mask.height = h;
        mask.rotation = rot;
        mask.feather = feather;
        mask.expansion = expansion;
        fx.clip_mut(c).mask = Some(mask);
        let _ = fx.renderer().render_frame(&fx.project, Ticks(0));
    }

    #[test]
    fn arbitrary_times_on_a_valid_project_never_panic(t in any::<i64>()) {
        let mut fx = Fixture::new();
        let v = fx.video("a.mkv", 4);
        fx.main_clip(v, 0, 4, 0);
        let txt = fx.overlay_track();
        fx.clip(txt, ClipKind::Text(Box::new(reframe_core::text::TextContent::new("x"))), 0, 4, 0);
        let r = Renderer::new(fx.root(), RenderOptions::exact()).unwrap();
        let _ = r.render_frame(&fx.project, Ticks(t));
        let _ = r.frame_for_clock(&fx.project, Ticks(t));
        let _ = r.audio_mix(&fx.project, Ticks(t.min(0))..Ticks(0));
    }

    #[test]
    fn hostile_export_requests_never_panic_or_leave_files(
        w in prop_oneof![Just(0u32), Just(1), 2u32..120, Just(u32::MAX)],
        h in prop_oneof![Just(0u32), 2u32..120, Just(u32::MAX)],
        start in any::<i64>(), end in any::<i64>(),
        loud in any_f64(), preset in 0usize..11, rate in 0u32..400,
    ) {
        let mut fx = Fixture::new();
        let img = fx.image("c.png", &index_frame(W, H, 2));
        fx.main_clip(img, 0, 2, 0);
        let out = fx.root().join("o.out");
        let mut req = ExportRequest::from_preset(Preset::ALL[preset], &out);
        req.hardware = reframe_media::HwPolicy::Off;
        req.resolution = Some((w, h));
        req.loudness_target = Some(loud);
        req.range = Some(Ticks(start)..Ticks(end));
        req.frame_rate = reframe_core::time::FrameRate::new(rate, 1).ok();
        let result = export(fx.root(), &fx.project, &req, &mut |_| {}, &reframe_media::CancelToken::new());
        if result.is_err() {
            prop_assert!(!out.exists());
        }
        let parts = std::fs::read_dir(fx.root()).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count();
        prop_assert_eq!(parts, 0);
    }
}
