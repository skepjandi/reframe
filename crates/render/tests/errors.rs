#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! Hostile and broken projects: typed errors that name what failed, never panics.

mod common;

use common::*;
use reframe_core::Rgba;
use reframe_core::canvas::Background as CanvasBackground;
use reframe_core::clip::ClipKind;
use reframe_core::effects::EffectInstance;
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::project::{Asset, AssetKind};
use reframe_core::visual::{Filter, Transition};
use reframe_render::{RenderError, RenderOptions, Renderer};
use std::collections::BTreeMap;

#[test]
fn a_missing_file_names_the_asset() {
    let mut fx = Fixture::new();
    let a = fx.asset(AssetKind::Video, "gone.mkv");
    fx.main_clip(a, 0, 4, 0);
    fx.check();
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    match &e {
        RenderError::MissingMedia { asset, path } => {
            assert_eq!(*asset, a.0);
            assert!(path.ends_with("media/gone.mkv"), "{path:?}");
        }
        other => panic!("{other:?}"),
    }
    let msg = e.to_string();
    assert!(
        msg.contains(&format!("asset {}", a.0)) && msg.contains("gone.mkv"),
        "{msg}"
    );
}

#[test]
fn garbage_media_is_a_media_error_for_that_asset() {
    let mut fx = Fixture::new();
    std::fs::write(fx.media("bad.mkv"), b"this is not a video at all").unwrap();
    let a = fx.asset(AssetKind::Video, "bad.mkv");
    fx.main_clip(a, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(&e, RenderError::Media { asset, .. } if *asset == a.0),
        "{e:?}"
    );
    std::fs::write(fx.media("bad.png"), b"\x89PNG\r\n\x1a\nnonsense").unwrap();
    let img = fx.asset(AssetKind::Image, "bad.png");
    fx.project.timeline.main.clips.clear();
    fx.main_clip(img, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(&e, RenderError::Media { asset, .. } if *asset == img.0),
        "{e:?}"
    );
}

#[test]
fn an_empty_video_file_is_an_error_not_a_panic() {
    let mut fx = Fixture::new();
    std::fs::write(fx.media("empty.mkv"), b"").unwrap();
    let a = fx.asset(AssetKind::Video, "empty.mkv");
    fx.main_clip(a, 0, 4, 0);
    assert!(fx.renderer().render_frame(&fx.project, at(0)).is_err());
}

#[cfg(unix)]
#[test]
fn symlinks_out_of_the_project_are_refused() {
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("secret.png");
    write_png(&target, &index_frame(W, H, 1));
    let mut fx = Fixture::new();
    std::os::unix::fs::symlink(&target, fx.media("link.png")).unwrap();
    let a = fx.asset(AssetKind::Image, "link.png");
    fx.main_clip(a, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(e, RenderError::PathEscape { asset, .. } if asset == a.0),
        "{e:?}"
    );
}

#[test]
fn the_wrong_asset_kind_is_typed() {
    let mut fx = Fixture::new();
    std::fs::write(fx.media("x.cube"), "LUT_3D_SIZE 2\n").unwrap();
    let lut = fx.asset(AssetKind::Lut, "x.cube");
    let c = fx.main_clip(lut, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(e, RenderError::WrongAsset { asset, .. } if asset == lut.0),
        "{e:?}"
    );

    let img = fx.image("i.png", &index_frame(W, H, 1));
    fx.project.timeline.main.clips.clear();
    let c2 = fx.main_clip(img, 0, 4, 0);
    fx.clip_mut(c2).lut = Some(img);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(
            e,
            RenderError::WrongAsset {
                expected: "a LUT",
                ..
            }
        ),
        "{e:?}"
    );
    let _ = c;
}

#[test]
fn a_clip_naming_an_unknown_asset_is_typed() {
    let mut fx = Fixture::new();
    let ghost = fx.project.alloc_id();
    let c = fx.main_clip(ghost, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(e, RenderError::BadClip { clip, .. } if clip == c.0),
        "{e:?}"
    );
}

#[test]
fn a_corrupt_lut_is_a_typed_error() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let c = fx.main_clip(img, 0, 4, 0);
    std::fs::write(fx.media("bad.cube"), "LUT_3D_SIZE 2\n1 2\n").unwrap();
    let lut = fx.asset(AssetKind::Lut, "bad.cube");
    fx.clip_mut(c).lut = Some(lut);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::Fx(_)), "{e:?}");
}

#[test]
fn parts_this_build_does_not_know_are_skipped_listed_and_kept() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let c = fx.main_clip(img, 0, 8, 0);
    let r = fx.renderer();
    let plain = [at(0), at(7)].map(|t| r.render_frame(&fx.project, t).unwrap());
    assert!(reframe_render::unavailable(&fx.project).is_empty());

    let uids = [fx.project.alloc_id(), fx.project.alloc_id()];
    let known = reframe_fx::effects::all().first().unwrap().id.to_owned();
    let cut = || Transition {
        kind: "from.the.future".to_owned(),
        duration: at(2),
        ease: Interpolation::Linear,
    };
    let ids = [0; 3].map(|_| fx.project.alloc_id());
    let animation = |slot| Animation::new("from.the.future", slot, at(2));
    let clip = fx.clip_mut(c);
    clip.filter = Some(Filter {
        id: "from.the.future".to_owned(),
        intensity: 1.0,
    });
    // One effect with an unknown name, and one we have whose settings mean something newer.
    for (uid, id, version) in [
        (uids[0], "from.the.future".to_owned(), 1),
        (uids[1], known.clone(), 2),
    ] {
        clip.effects.push(EffectInstance {
            uid,
            version,
            id,
            params: BTreeMap::new(),
            enabled: true,
        });
    }
    (clip.transition_in, clip.transition_out) = (Some(cut()), Some(cut()));
    let slots = [AnimationSlot::In, AnimationSlot::Out, AnimationSlot::Loop];
    clip.animations = slots
        .into_iter()
        .zip(ids)
        .map(|(slot, id)| Animation {
            id,
            ..animation(slot)
        })
        .collect();

    for (t, plain) in [at(0), at(7)].into_iter().zip(&plain) {
        assert_eq!(&r.render_frame(&fx.project, t).unwrap(), plain);
    }
    let listed = reframe_render::unavailable(&fx.project);
    let what: Vec<&str> = listed.iter().map(|part| part.what).collect();
    assert_eq!(
        what,
        [
            "effect",
            "effect",
            "filter",
            "transition",
            "transition",
            "animation",
            "animation",
            "animation"
        ]
    );
    assert!(listed.iter().all(|part| part.clip == c));
    assert_eq!(listed[1].id, known);
    let reopened = reframe_core::Project::from_json(&fx.project.to_json().unwrap()).unwrap();
    assert_eq!(reopened, fx.project);
}

#[test]
fn effect_params_the_effect_does_not_have_are_errors() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let c = fx.main_clip(img, 0, 8, 0);
    let uid = fx.project.alloc_id();
    let mut params = BTreeMap::new();
    params.insert(
        "bogus".to_owned(),
        reframe_core::effects::ParamValue::Float(1.0),
    );
    fx.clip_mut(c).effects.push(EffectInstance {
        uid,
        version: 1,
        id: "invert".to_owned(),
        params,
        enabled: true,
    });
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::Fx(_)), "{e:?}");
}

#[test]
fn out_of_range_values_in_an_unvalidated_project_are_errors() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let c = fx.main_clip(img, 0, 4, 0);
    let r = fx.renderer();
    for (what, apply) in [
        (
            "nan scale",
            Box::new(|c: &mut reframe_core::Clip| c.transform.scale_x = f64::NAN)
                as Box<dyn Fn(&mut reframe_core::Clip)>,
        ),
        ("zero scale", Box::new(|c| c.transform.scale_x = 0.0)),
        (
            "inf position",
            Box::new(|c| c.transform.position_x = f64::INFINITY),
        ),
        (
            "nan rotation",
            Box::new(|c| c.transform.rotation = f64::NAN),
        ),
        ("crop > 1", Box::new(|c| c.transform.crop.left = 2.0)),
        (
            "nan adjustment",
            Box::new(|c| c.adjustments.contrast = f64::NAN),
        ),
    ] {
        let mut fresh = fx.project.clone();
        let loc = fresh.timeline.find_clip(c).unwrap();
        let (t, _) = fresh.timeline.track_mut(loc.track).unwrap();
        apply(&mut t.clips[loc.index]);
        assert!(r.render_frame(&fresh, at(0)).is_err(), "{what}");
    }
    fx.clip_mut(c).opacity = f64::NAN;
    let f = r.render_frame(&fx.project, at(0));
    assert!(f.is_ok() || f.is_err(), "NaN opacity must not panic");
}

#[test]
fn options_are_validated() {
    for scale in [0.0, -1.0, 2.0, f64::NAN] {
        let e = Renderer::new(
            ".",
            RenderOptions {
                preview_scale: scale,
                ..RenderOptions::default()
            },
        );
        assert!(matches!(e, Err(RenderError::InvalidOptions(_))), "{scale}");
    }
}

#[test]
fn a_bad_background_asset_is_typed() {
    let mut fx = Fixture::new();
    let a = fx.asset(AssetKind::Image, "missing.png");
    fx.project.canvas.background = CanvasBackground::Image { asset: a };
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::MissingMedia { .. }), "{e:?}");
    let v = fx.video("v.mkv", 2);
    fx.project.canvas.background = CanvasBackground::Image { asset: v };
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::WrongAsset { .. }), "{e:?}");
    fx.project.canvas.background = CanvasBackground::Solid(Rgba::BLACK);
    assert!(fx.renderer().render_frame(&fx.project, at(0)).is_ok());
}

#[test]
fn compound_nesting_beyond_the_limit_is_an_error() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let mut timeline = reframe_core::Timeline::new(fx.project.alloc_id());
    let leaf = fx.project.alloc_id();
    timeline
        .main
        .clips
        .push(reframe_core::Clip::media(leaf, img, at(0), at(2), at(0)));
    for _ in 0..8 {
        let id = fx.project.alloc_id();
        let mut outer = reframe_core::Timeline::new(fx.project.alloc_id());
        outer.main.clips.push(reframe_core::Clip::new(
            id,
            ClipKind::Compound {
                timeline: Box::new(timeline),
            },
            at(0),
            at(2),
            at(0),
        ));
        timeline = outer;
    }
    let id = fx.project.alloc_id();
    fx.project.timeline.main.clips.push(reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(timeline),
        },
        at(0),
        at(2),
        at(0),
    ));
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(matches!(e, RenderError::BadClip { .. }), "{e:?}");
}

#[test]
fn project_assets_outside_media_are_still_confined_to_the_folder() {
    let mut fx = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    write_png(&outside.path().join("o.png"), &index_frame(W, H, 1));
    let id = fx.project.alloc_id();
    fx.project.assets.push(Asset::new(
        id,
        AssetKind::Image,
        format!(
            "media/../../{}/o.png",
            outside.path().file_name().unwrap().to_string_lossy()
        ),
    ));
    fx.main_clip(id, 0, 4, 0);
    let e = fx.renderer().render_frame(&fx.project, at(0)).unwrap_err();
    assert!(
        matches!(
            e,
            RenderError::PathEscape { .. } | RenderError::MissingMedia { .. }
        ),
        "{e:?}"
    );
}

#[test]
fn nested_compounds_beyond_the_limit_fail_the_audio_plan_too() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let mut timeline = reframe_core::Timeline::new(fx.project.alloc_id());
    let leaf = fx.project.alloc_id();
    timeline
        .main
        .clips
        .push(reframe_core::Clip::media(leaf, img, at(0), at(2), at(0)));
    for _ in 0..8 {
        let id = fx.project.alloc_id();
        let mut outer = reframe_core::Timeline::new(fx.project.alloc_id());
        outer.main.clips.push(reframe_core::Clip::new(
            id,
            ClipKind::Compound {
                timeline: Box::new(timeline),
            },
            at(0),
            at(2),
            at(0),
        ));
        timeline = outer;
    }
    let id = fx.project.alloc_id();
    fx.project.timeline.main.clips.push(reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(timeline),
        },
        at(0),
        at(2),
        at(0),
    ));
    let e = fx
        .renderer()
        .audio_plan(&fx.project, reframe_render::MixOptions::default())
        .err()
        .unwrap();
    assert!(matches!(e, RenderError::BadClip { .. }), "{e:?}");
}

#[test]
fn silent_compounds_add_no_audio_source() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 1));
    let inner_track = fx.project.alloc_id();
    let inner_clip = fx.project.alloc_id();
    let mut inner = reframe_core::Timeline::new(inner_track);
    inner.main.clips.push(reframe_core::Clip::media(
        inner_clip,
        img,
        at(0),
        at(2),
        at(0),
    ));
    let id = fx.project.alloc_id();
    fx.project.timeline.main.clips.push(reframe_core::Clip::new(
        id,
        ClipKind::Compound {
            timeline: Box::new(inner),
        },
        at(0),
        at(2),
        at(0),
    ));
    let plan = fx
        .renderer()
        .audio_plan(&fx.project, reframe_render::MixOptions::default())
        .unwrap();
    assert_eq!(plan.source_count(), 0);
}
