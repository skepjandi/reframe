#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use common::*;
use reframe_core::color::Rgba;
use reframe_core::otio::{Draw, Loss, Written, file_url, to_draw, write};
use reframe_core::project::{Marker, Timeline, Track};
use reframe_core::speed::Speed;
use reframe_core::text::TextContent;
use reframe_core::visual::Transition;
use reframe_core::{Asset, Clip, ClipKind, FrameRate, Id, Project, Ticks};

fn transition(kind: &str, duration: Ticks) -> Option<Transition> {
    let ease = reframe_core::keyframe::Interpolation::Linear;
    let kind = kind.to_owned();
    Some(Transition {
        kind,
        duration,
        ease,
    })
}

fn clip_of(kind: ClipKind, id: u64, start: i64, duration: i64) -> Clip {
    Clip::new(Id(id), kind, secs(start), secs(duration), Ticks::ZERO)
}

/// A bit of everything the format has a place for, and of what it has none for.
fn cut() -> Project {
    let Fixture {
        mut project,
        video,
        video2,
        audio,
        ..
    } = fixture();
    project.canvas.frame_rate = FrameRate::FPS_30;
    let [a, b] = &mut project.timeline.main.clips[..] else {
        panic!("two clips")
    };
    a.trim_in = secs(1);
    a.speed = Speed::constant(r(2, 1));
    a.transition_out = transition("fade", secs(1));
    b.speed.reverse = true;
    b.transition_in = transition("slide_left", Ticks(SEC / 2));
    b.transform.scale_x = 1.5;
    b.audio.gain_db = -6.0;

    let mut nested = Timeline::new(Id(900));
    let inside = ClipKind::Media { asset: video2 };
    nested.main.clips.push(clip_of(inside, 901, 1, 2));
    let mut top = Track::new(Id(902));
    let words = Box::new(TextContent::new("Hello\n there"));
    top.clips.push(clip_of(ClipKind::Text(words), 903, 2, 3));
    let timeline = Box::new(nested);
    top.clips
        .push(clip_of(ClipKind::Compound { timeline }, 904, 6, 3));
    let mut below = Track::new(Id(905));
    below.hidden = true;
    let still = ClipKind::Freeze {
        asset: video,
        source_time: secs(3),
    };
    below.clips.push(clip_of(still, 906, 3, 1));
    project.timeline.overlay = vec![top, below];
    let mut song = Track::new(Id(907));
    song.muted = true;
    song.clips
        .push(clip_of(ClipKind::Media { asset: audio }, 908, 1, 4));
    project.timeline.audio = vec![song];
    project.markers.push(Marker {
        id: Id(909),
        time: secs(2),
        label: "Drop".to_owned(),
        color: Rgba::new(0xff, 0x20, 0x20, 0xff),
        follow: false,
    });
    project
}

fn url(asset: &Asset) -> String {
    file_url(&Path::new("/My cuts").join(&asset.path))
}

fn written(project: &Project) -> Written {
    write(project, &url, &BTreeMap::new())
}

/// The numbers are read by the format's own library, so what it understands is what counts.
/// `OTIO_PYTHON` is a Python with `opentimelineio`; CI sets it.
#[test]
fn the_formats_own_library_puts_everything_where_it_is() {
    let Some(python) = std::env::var_os("OTIO_PYTHON") else {
        eprintln!("skipped: OTIO_PYTHON is not set");
        return;
    };
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("cut.otio");
    std::fs::write(&file, written(&cut()).timeline.to_string()).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/check-otio.py");
    let read = Command::new(python).arg(script).arg(&file).output();
    let read = read.unwrap();
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    let text = String::from_utf8(read.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines,
        [
            "Untitled: 600 at 30",
            "/Video 1: 0 +300 from 30 x2 a.mp4",
            "/Video 1: slide_left -30 +15",
            "/Video 1: 300 +300 from 0 x-1 b.mov",
            "/Video 2 (off): 90 +30 from 90 x0 a.mp4",
            "/Video 3: 60 +90 from 0 x1 Text: Hello there",
            "/Video 3: 180 +90 Compound clip",
            "/Video 3/Compound clip/Video 1: 30 +60 from 0 x1 b.mov",
            "/Video 3/Compound clip/Audio 1: 30 +60 from 0 x1 b.mov",
            "/Audio 1: 0 +300 from 30 x2 a.mp4",
            "/Audio 1: 300 +300 from 0 x-1 b.mov",
            "/Audio 2 (off): 30 +120 from 0 x1 song.wav",
            "marker: 60 RED Drop",
        ]
    );
}

#[test]
fn what_does_not_go_along_is_named_with_its_place() {
    let lost = written(&cut()).lost.into_iter();
    let lost: Vec<_> = lost
        .map(|lost| (lost.what, lost.count, lost.first))
        .collect();
    assert_eq!(
        lost,
        [
            (Loss::Text, 1, secs(2)),
            (Loss::Placement, 1, secs(10)),
            (Loss::TransitionKind, 1, secs(10)),
            (Loss::Reversed, 1, secs(10)),
            (Loss::Sound, 1, secs(10)),
        ]
    );
    let mut plain = fixture().project;
    plain.canvas.frame_rate = FrameRate::FPS_30;
    assert_eq!(written(&plain).lost, []);
}

#[test]
fn drawn_clips_lose_nothing_but_what_needs_their_neighbours() {
    let project = cut();
    assert_eq!(to_draw(&project, Draw::Nothing), []);
    assert_eq!(to_draw(&project, Draw::Graphics), [Id(903)]);
    let mut project = project;
    let turned = &mut project.timeline.main.clips[1];
    (turned.transition_in, turned.speed.reverse) = (None, false);
    let turned = turned.id;
    let ids = to_draw(&project, Draw::Effects);
    assert_eq!(ids, [turned, Id(903)]);
    let drawn = ids.iter().map(|id| (*id, format!("file:///{}.mov", id.0)));
    let written = write(&project, &url, &drawn.collect());
    let lost: Vec<_> = written.lost.iter().map(|lost| lost.what).collect();
    assert_eq!(lost, [Loss::Sound], "its sound is still the original");
    let clip = &written.timeline["tracks"]["children"][2]["children"][1];
    assert_eq!(clip["name"], "Text: Hello there");
    let media = &clip["media_references"]["DEFAULT_MEDIA"];
    assert_eq!(media["target_url"], "file:///903.mov");
    assert_eq!(clip["source_range"], media["available_range"]);
    assert_eq!(clip["source_range"]["start_time"]["value"], 0.0);
}

#[test]
fn files_are_named_by_an_address_other_programs_can_open() {
    let timeline = written(&cut()).timeline;
    let clip = &timeline["tracks"]["children"][0]["children"][0];
    let media = &clip["media_references"]["DEFAULT_MEDIA"];
    assert_eq!(media["target_url"], "file:///My%20cuts/media/a.mp4");
    let odd = file_url(Path::new("/a/100% ü #1?.mp4"));
    assert_eq!(odd, "file:///a/100%25%20%C3%BC%20%231%3F.mp4");
    #[cfg(windows)]
    {
        let drive = file_url(Path::new(r"C:\My cuts\a.mp4"));
        assert_eq!(drive, "file:///C:/My%20cuts/a.mp4");
        let long = file_url(Path::new(r"\\?\C:\a.mp4"));
        assert_eq!(long, "file:///C:/a.mp4");
    }
}

/// Clips that begin between two frames may neither overlap nor drift apart.
#[test]
fn clips_off_the_frame_grid_stay_beside_each_other() {
    let mut project = fixture().project;
    project.canvas.frame_rate = FrameRate::FPS_30;
    let third = Ticks(SEC / 7);
    let first = project.timeline.main.clips[0].clone();
    project.timeline.main.clips = (0..70)
        .map(|n| Clip {
            id: Id(1000 + n),
            start: Ticks(third.0 * n as i64),
            duration: third,
            ..first.clone()
        })
        .collect();
    let timeline = written(&project).timeline;
    let children = timeline["tracks"]["children"][0]["children"].as_array();
    let children = children.unwrap();
    assert_eq!(children.len(), 70, "no gap between two of them");
    let frames = children.iter().map(|c| {
        let frames = &c["source_range"]["duration"]["value"];
        frames.as_f64().unwrap()
    });
    assert_eq!(frames.sum::<f64>(), 300.0);
}
