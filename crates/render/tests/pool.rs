#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The decoder pool: scattered reads reuse one decoder, the open count stays within the budget,
//! layers of one file decode to the same frames for any thread count, and releasing memory keeps
//! the counters.

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::keyframe::Interpolation;
use reframe_core::visual::Transition;
use reframe_render::BUDGET;

/// Every frame of 0..n once, in a scattered order (37 is coprime with 60).
fn scattered(n: i64) -> Vec<i64> {
    (0..n).map(|k| (k * 37) % n).collect()
}

#[test]
fn scattered_reads_of_one_file_reuse_one_decoder() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 60);
    fx.main_clip(a, 0, 60, 0);
    fx.check();
    let r = fx.renderer();
    for n in scattered(60) {
        let out = r.render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(px(&out, 5, 5), palette(n as u32), "frame {n}");
    }
    assert_eq!(r.counters().decoders_opened, 1);
}

#[test]
fn fifty_files_never_hold_more_decoders_than_the_budget() {
    let mut fx = Fixture::new();
    for k in 0..50i64 {
        let asset = fx.video_with(&format!("f{k}.mkv"), W, H, 10, move |_| {
            index_frame(W, H, k as u32)
        });
        fx.main_clip(asset, k * 10, 10, 0);
    }
    fx.check();
    let r = fx.renderer();
    for k in 0..50i64 {
        let out = r.render_frame(&fx.project, at(k * 10)).unwrap();
        assert_eq!(px(&out, 5, 5), palette(k as u32), "file {k}");
        let open = r.cache_stats().decoders;
        assert!(
            open <= BUDGET.decoders,
            "{open} decoders open after file {k}"
        );
    }
    // A file whose decoder was closed reopens and still decodes its own frames.
    let out = r.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!(px(&out, 5, 5), palette(0));
}

#[test]
fn two_layers_of_one_file_give_the_same_frames_on_any_thread_count() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 60);
    fx.main_clip(a, 0, 60, 0);
    let track = fx.overlay_track();
    let c = fx.clip(track, ClipKind::Media { asset: a }, 0, 60, 20);
    fx.clip_mut(c).opacity = 0.5;
    fx.check();

    let render = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let r = fx.renderer();
                (0..5)
                    .map(|n| r.render_frame(&fx.project, at(n)).unwrap())
                    .collect::<Vec<_>>()
            })
    };
    let one = render(1);
    assert_eq!(one, render(4));
}

#[test]
fn release_memory_frees_decoders_and_pictures_but_keeps_counters() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 30);
    fx.main_clip(a, 0, 30, 0);
    fx.check();
    let r = fx.renderer();
    let first = r.render_frame(&fx.project, at(7)).unwrap();
    let before = r.counters();

    r.release_memory();
    let freed = r.cache_stats();
    assert_eq!((freed.decoders, freed.pictures), (0, 0));
    assert_eq!(r.counters(), before, "counters survive release_memory");

    let again = r.render_frame(&fx.project, at(7)).unwrap();
    assert_eq!(again, first);
    assert_eq!(r.counters().decoders_opened, before.decoders_opened + 1);
}

/// Layers that are not read ahead come one after another, so the second finds the first one's
/// decoder idle. It must not take it, or both seek on every frame.
#[test]
fn a_crossfade_inside_one_recording_does_not_seek_back_and_forth() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 150);
    fx.main_clip(a, 0, 40, 0);
    let second = fx.main_clip(a, 40, 40, 90);
    fx.clip_mut(second).transition_in = Some(Transition {
        kind: "fade".to_owned(),
        duration: at(20),
        ease: Interpolation::Linear,
    });
    fx.check();
    let r = fx.renderer();
    for n in 0..80 {
        r.render_frame(&fx.project, at(n)).unwrap();
    }
    let counters = r.counters();
    assert_eq!(counters.decoders_opened, 2);
    assert!(counters.seeks <= 3, "{} seeks", counters.seeks);
}

/// More layers than decoders share them, on one thread and on many.
#[test]
fn more_layers_than_decoders_still_render() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 60);
    fx.main_clip(a, 0, 20, 0);
    for k in 1..=(2 * BUDGET.decoders as i64) {
        let track = fx.overlay_track();
        let clip = fx.clip(track, ClipKind::Media { asset: a }, 0, 20, 2 * k);
        fx.clip_mut(clip).opacity = 0.5;
    }
    fx.check();
    let r = fx.renderer();
    let played: Vec<_> = (0..5)
        .map(|n| r.render_frame(&fx.project, at(n)).unwrap())
        .collect();
    assert!(r.cache_stats().decoders <= BUDGET.decoders);
    for (n, shown) in (0i64..).zip(&played) {
        let alone = fx.renderer().render_frame(&fx.project, at(n)).unwrap();
        assert_eq!(&alone, shown, "frame {n}");
    }
}

/// A file that cannot be read frees its slot every time.
#[test]
fn failed_reads_do_not_use_up_the_pool() {
    let mut fx = Fixture::new();
    let good = fx.video("good.mkv", 10);
    let bad = fx.video("bad.mkv", 10);
    std::fs::write(fx.media("bad.mkv"), b"not a video").unwrap();
    fx.main_clip(bad, 0, 10, 0);
    fx.main_clip(good, 10, 10, 0);
    fx.check();
    let r = fx.renderer();
    for _ in 0..2 * BUDGET.decoders {
        r.render_frame(&fx.project, at(0)).unwrap_err();
    }
    assert_eq!(r.cache_stats().decoders, 0);
    r.render_frame(&fx.project, at(10)).unwrap();
}
