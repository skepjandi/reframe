#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Work counters that the performance issues must lower. These are ordinary tests, not timings:
//! they count seeks, decoder opens and converted pixels for fixed scenarios and assert against
//! the values measured on the current code. The constants are today's behaviour. An improvement
//! passes; a regression fails. When an issue lowers a count, lower its constant in the same change.

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_media::HwPolicy;
use reframe_render::{RenderCounters, RenderOptions, Renderer};

/// Two clips of one file, both starting at timeline zero for 100 frames, the second trimmed
/// 40 frames into the source. Seeks while playing 100 frames. Lowered by #134 (decoder reuse).
const ONE_FILE_SEEKS_MAX: u64 = 80;
/// Decoders opened for the same two clips on one file. #134.
const ONE_FILE_OPENS_MAX: u64 = 1;
/// Decoders opened when the second clip is on a second file. #134 must keep this at two.
const TWO_FILES_OPENS_MAX: u64 = 2;
/// Decoders still open after one frame from each of 20 one-second files. #134.
const TWENTY_FILES_DECODERS_MAX: usize = 20;
/// Pixels converted for one preview frame of a 1080p file at half scale (converted frames times
/// the scaled frame area, 960 by 540). #135 lowers this by converting only what is shown.
const HALF_SCALE_PREVIEW_PIXELS_MAX: u64 = 518_400;

/// Renders 100 frames at 10 fps from timeline zero and returns the renderer's counters.
fn play_100(fx: &Fixture, renderer: &Renderer) -> RenderCounters {
    for n in 0..100i64 {
        renderer.render_frame(&fx.project, at(n)).unwrap();
    }
    renderer.counters()
}

#[test]
fn two_clips_of_one_file_seek_and_open_counts() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 150);
    fx.main_clip(a, 0, 100, 0);
    let track = fx.overlay_track();
    fx.clip(track, ClipKind::Media { asset: a }, 0, 100, 40);
    fx.check();
    let counters = play_100(&fx, &fx.renderer());
    assert!(
        counters.seeks <= ONE_FILE_SEEKS_MAX,
        "seeks {} > {ONE_FILE_SEEKS_MAX}",
        counters.seeks
    );
    assert!(
        counters.decoders_opened <= ONE_FILE_OPENS_MAX,
        "decoders opened {} > {ONE_FILE_OPENS_MAX}",
        counters.decoders_opened
    );
}

#[test]
fn two_clips_on_two_files_open_two_decoders() {
    let mut fx = Fixture::new();
    let a = fx.video("a.mkv", 150);
    let b = fx.video("b.mkv", 150);
    fx.main_clip(a, 0, 100, 0);
    let track = fx.overlay_track();
    fx.clip(track, ClipKind::Media { asset: b }, 0, 100, 40);
    fx.check();
    let counters = play_100(&fx, &fx.renderer());
    assert!(
        counters.decoders_opened <= TWO_FILES_OPENS_MAX,
        "decoders opened {} > {TWO_FILES_OPENS_MAX}",
        counters.decoders_opened
    );
}

#[test]
fn twenty_files_leave_their_decoders_open() {
    let mut fx = Fixture::new();
    for k in 0..20i64 {
        let asset = fx.video(&format!("f{k}.mkv"), 10);
        fx.main_clip(asset, k * 10, 10, 0);
    }
    fx.check();
    let renderer = fx.renderer();
    for k in 0..20i64 {
        renderer.render_frame(&fx.project, at(k * 10)).unwrap();
    }
    let open = renderer.cache_stats().decoders;
    assert!(
        open <= TWENTY_FILES_DECODERS_MAX,
        "decoders left open {open} > {TWENTY_FILES_DECODERS_MAX}"
    );
}

#[test]
fn half_scale_preview_converts_only_the_scaled_frame() {
    let mut fx = Fixture::sized(1920, 1080);
    let asset = fx.video_with("hd.mkv", 1920, 1080, 1, |n| index_frame(1920, 1080, n));
    fx.main_clip(asset, 0, 1, 0);
    fx.check();
    let options = RenderOptions {
        preview_scale: 0.5,
        use_proxies: false,
        hardware: HwPolicy::Off,
        ..RenderOptions::default()
    };
    let renderer = Renderer::new(fx.root(), options).unwrap();
    let out = renderer.render_frame(&fx.project, at(0)).unwrap();
    assert_eq!((out.width(), out.height()), (960, 540));
    let counters = renderer.counters();
    let pixels = counters.frames_converted * u64::from(out.width()) * u64::from(out.height());
    assert!(
        pixels <= HALF_SCALE_PREVIEW_PIXELS_MAX,
        "pixels converted {pixels} > {HALF_SCALE_PREVIEW_PIXELS_MAX}"
    );
}
