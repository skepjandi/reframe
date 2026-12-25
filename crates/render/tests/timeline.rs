#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::chunks_exact_to_as_chunks
)]
//! Timeline thumbnails and waveforms, and their caches.

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::rational::Rational;
use reframe_core::speed::Speed;
use reframe_core::text::TextContent;
use reframe_core::time::Ticks;
use reframe_frame::Audio;
use reframe_render::RenderError;

fn cache_files(fx: &Fixture, folder: &str) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(fx.root().join("cache").join(folder))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

#[test]
fn thumbnails_show_the_middle_of_each_slice() {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 10);
    let c = fx.main_clip(v, 0, 10, 0);
    fx.check();
    let thumbs = fx
        .renderer()
        .clip_thumbnails(&fx.project, c, 5, 24)
        .unwrap();
    assert_eq!(thumbs.len(), 5);
    for (i, t) in thumbs.iter().enumerate() {
        assert_eq!((t.width(), t.height()), (32, 24));
        assert_eq!(index_of(px(t, 16, 12), 10), 2 * i as u32 + 1, "slice {i}");
    }
    assert_eq!(cache_files(&fx, "thumbs").len(), 1);
}

#[test]
fn thumbnails_follow_trim_and_speed() {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 12);
    let c = fx.main_clip(v, 0, 4, 2);
    fx.clip_mut(c).speed = Speed::constant(Rational::from_int(2));
    let t = fx
        .renderer()
        .clip_thumbnails(&fx.project, c, 2, 48)
        .unwrap();
    assert_eq!(index_of(px(&t[0], 10, 10), 12), 2 + 2);
    assert_eq!(index_of(px(&t[1], 10, 10), 12), 2 + 6);
    let full = fx
        .renderer()
        .clip_thumbnails(&fx.project, c, 1, 1000)
        .unwrap();
    assert_eq!(
        (full[0].width(), full[0].height()),
        (W, H),
        "never enlarged"
    );
}

#[test]
fn thumbnails_are_cached_and_a_corrupt_cache_is_rebuilt() {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 6);
    let c = fx.main_clip(v, 0, 6, 0);
    let r = fx.renderer();
    let first = r.clip_thumbnails(&fx.project, c, 3, 24).unwrap();
    let path = cache_files(&fx, "thumbs").remove(0);
    assert!(path.extension().is_some_and(|e| e == "rfth"));

    let mut bytes = std::fs::read(&path).unwrap();
    let n = bytes.len();
    bytes[n - 1] ^= 0xFF;
    std::fs::write(&path, &bytes).unwrap();
    let cached = r.clip_thumbnails(&fx.project, c, 3, 24).unwrap();
    assert_ne!(cached, first, "the cache file is what is returned");

    std::fs::write(&path, &bytes[..n - 10]).unwrap();
    let rebuilt = r.clip_thumbnails(&fx.project, c, 3, 24).unwrap();
    assert_eq!(rebuilt, first, "a truncated cache is recomputed");
    assert_eq!(std::fs::read(&path).unwrap().len(), n, "and rewritten");

    assert_eq!(r.clip_thumbnails(&fx.project, c, 4, 24).unwrap().len(), 4);
    assert_eq!(
        cache_files(&fx, "thumbs").len(),
        2,
        "different parameters, different entries"
    );
}

#[test]
fn thumbnail_cache_misses_when_the_media_changes() {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 6);
    let c = fx.main_clip(v, 0, 6, 0);
    let r = fx.renderer();
    let before = r.clip_thumbnails(&fx.project, c, 2, 24).unwrap();
    // Closes the file, too: Windows does not replace one that is open.
    r.clear_caches();
    write_video(&fx.media("a.mkv"), W, H, fps(), 8, |n| {
        index_frame(W, H, n + 10)
    });
    let after = r.clip_thumbnails(&fx.project, c, 2, 24).unwrap();
    assert_ne!(before, after);
    assert_eq!(index_of(px(&after[0], 5, 5), 20), 11);
}

#[test]
fn thumbnails_of_other_clip_kinds() {
    let mut fx = Fixture::new();
    let img = fx.image("i.png", &index_frame(W, H, 4));
    let main = fx.main_clip(img, 0, 4, 0);
    let t = fx.overlay_track();
    let mut content = TextContent::new("HI");
    content.size = 16.0;
    let text = fx.clip(t, ClipKind::Text(Box::new(content)), 0, 4, 0);
    let effects = fx.overlay_track();
    let layer = fx.clip(effects, ClipKind::Effect, 0, 4, 0);
    let audio = fx.audio_file("a.wav", &sine(48_000, 2, 48_000, 440.0, 0.5));
    let at_track = fx.audio_track();
    let sound = fx.clip(at_track, ClipKind::Media { asset: audio }, 0, 4, 0);
    let r = fx.renderer();
    assert_eq!(
        px(
            &r.clip_thumbnails(&fx.project, main, 1, 24).unwrap()[0],
            3,
            3
        ),
        palette(4)
    );
    let text_thumbs = r.clip_thumbnails(&fx.project, text, 2, 24).unwrap();
    assert_eq!(text_thumbs.len(), 2);
    assert!(text_thumbs[0].height() <= 24);
    assert!(
        r.clip_thumbnails(&fx.project, layer, 2, 24)
            .unwrap()
            .is_empty(),
        "no picture"
    );
    assert!(
        r.clip_thumbnails(&fx.project, sound, 2, 24)
            .unwrap()
            .is_empty(),
        "audio has none"
    );
}

#[test]
fn thumbnail_arguments_are_checked() {
    let mut fx = Fixture::new();
    let v = fx.video("a.mkv", 4);
    let c = fx.main_clip(v, 0, 4, 0);
    let r = fx.renderer();
    for (count, height) in [(0, 24), (1025, 24), (3, 0), (3, 5000)] {
        let e = r
            .clip_thumbnails(&fx.project, c, count, height)
            .unwrap_err();
        assert!(
            matches!(e, RenderError::InvalidRequest(_)),
            "{count} {height}"
        );
    }
    let ghost = fx.project.alloc_id();
    let e = r.clip_thumbnails(&fx.project, ghost, 2, 24).unwrap_err();
    assert!(matches!(e, RenderError::NoSuchClip(id) if id == ghost.0));
}

fn halves(quiet_first: bool) -> Audio {
    let loud = sine(48_000, 2, 24_000, 440.0, 0.8);
    let quiet = Audio::silence(48_000, 2, 24_000).unwrap();
    let (a, b) = if quiet_first {
        (quiet, loud)
    } else {
        (loud, quiet)
    };
    let mut s = a.samples().to_vec();
    s.extend_from_slice(b.samples());
    Audio::from_interleaved(48_000, 2, s).unwrap()
}

#[test]
fn waveforms_trace_the_source_level() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("a.wav", &sine(48_000, 2, 48_000, 440.0, 0.5));
    let t = fx.audio_track();
    let c = fx.clip(t, ClipKind::Media { asset: a }, 0, 10, 0);
    let w = fx.renderer().track_waveforms(&fx.project, t, 10).unwrap();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].clip, c);
    assert_eq!(w[0].peaks.len(), 10);
    for p in &w[0].peaks {
        assert!(
            (p.max - 0.5).abs() < 0.02 && (p.min + 0.5).abs() < 0.02,
            "{p:?}"
        );
    }
    assert_eq!(cache_files(&fx, "waveforms").len(), 1);
}

#[test]
fn waveforms_follow_trim_and_reverse() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("h.wav", &halves(true));
    let t = fx.audio_track();
    let c = fx.clip(t, ClipKind::Media { asset: a }, 0, 10, 0);
    let r = fx.renderer();
    let loud = |p: &reframe_media::Peak| p.max > 0.5;
    let w = r.track_waveforms(&fx.project, t, 8).unwrap();
    assert_eq!(
        w[0].peaks.iter().map(loud).collect::<Vec<_>>(),
        [false, false, false, false, true, true, true, true]
    );
    fx.clip_mut(c).speed.reverse = true;
    let w = r.track_waveforms(&fx.project, t, 8).unwrap();
    assert_eq!(
        w[0].peaks.iter().map(loud).collect::<Vec<_>>(),
        [true, true, true, true, false, false, false, false]
    );
    fx.clip_mut(c).speed.reverse = false;
    fx.clip_mut(c).trim_in = at(5);
    fx.clip_mut(c).duration = at(5);
    let w = r.track_waveforms(&fx.project, t, 4).unwrap();
    assert!(
        w[0].peaks.iter().all(loud),
        "only the loud half is in the trimmed clip"
    );
}

#[test]
fn waveforms_are_cached_and_recomputed_when_corrupt() {
    let mut fx = Fixture::new();
    let a = fx.audio_file("a.wav", &sine(48_000, 2, 48_000, 440.0, 0.5));
    let t = fx.audio_track();
    fx.clip(t, ClipKind::Media { asset: a }, 0, 10, 0);
    let r = fx.renderer();
    let first = r.track_waveforms(&fx.project, t, 6).unwrap();
    let path = cache_files(&fx, "waveforms").remove(0);
    let mut bytes = std::fs::read(&path).unwrap();
    let n = bytes.len();
    bytes[n - 1] = 0x40;
    std::fs::write(&path, &bytes).unwrap();
    assert_ne!(
        r.track_waveforms(&fx.project, t, 6).unwrap(),
        first,
        "served from the cache"
    );
    std::fs::write(&path, b"junk").unwrap();
    assert_eq!(r.track_waveforms(&fx.project, t, 6).unwrap(), first);
}

#[test]
fn waveforms_cover_video_sound_and_skip_silent_media() {
    let mut fx = Fixture::new();
    write_video_with_audio(&fx.media("v.mkv"), W, H, fps(), 10, 440.0, 0.5);
    let with = fx.asset(reframe_core::project::AssetKind::Video, "v.mkv");
    let without = fx.video("s.mkv", 4);
    let img = fx.image("i.png", &index_frame(W, H, 1));
    fx.main_clip(with, 0, 10, 0);
    fx.main_clip(without, 10, 4, 0);
    fx.main_clip(img, 14, 2, 0);
    let main = fx.project.timeline.main.id;
    let w = fx.renderer().track_waveforms(&fx.project, main, 5).unwrap();
    assert_eq!(w.len(), 1, "only the clip with sound");
    assert!(w[0].peaks.iter().all(|p| p.max > 0.3));
}

#[test]
fn waveform_arguments_are_checked() {
    let mut fx = Fixture::new();
    let t = fx.audio_track();
    let r = fx.renderer();
    assert!(r.track_waveforms(&fx.project, t, 4).unwrap().is_empty());
    for buckets in [0, 70_000] {
        assert!(matches!(
            r.track_waveforms(&fx.project, t, buckets),
            Err(RenderError::InvalidRequest(_))
        ));
    }
    let ghost = fx.project.alloc_id();
    assert!(matches!(
        r.track_waveforms(&fx.project, ghost, 4),
        Err(RenderError::NoSuchTrack(id)) if id == ghost.0
    ));
    let _ = Ticks(0);
}

#[test]
fn clips_that_are_not_media_have_no_waveform() {
    let mut fx = Fixture::new();
    let t = fx.overlay_track();
    fx.clip(t, ClipKind::Text(Box::new(TextContent::new("x"))), 0, 4, 0);
    let img = fx.image("i.png", &index_frame(W, H, 1));
    fx.clip(t, ClipKind::Media { asset: img }, 4, 2, 0);
    assert!(
        fx.renderer()
            .track_waveforms(&fx.project, t, 4)
            .unwrap()
            .is_empty()
    );
}
