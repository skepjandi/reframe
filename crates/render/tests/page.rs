//! Clips that are pages of HTML and CSS.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::Fit;
use reframe_core::page::Page;
use reframe_core::project::Id;
use reframe_frame::Frame;
use reframe_media::{CancelToken, DecodeOptions, HwPolicy, VideoDecoder};
use reframe_render::{
    ExportRequest, Preset, Quality, RenderError, RenderOptions, Renderer, export, unavailable,
};

const BLUE: [u8; 4] = [0, 0, 255, 255];

fn page(size: &str, inside: &str) -> ClipKind {
    ClipKind::Page(Box::new(Page::new(format!(
        "<meta name=\"size\" content=\"{size}\"><style>body{{margin:0}}</style>{inside}"
    ))))
}

/// A box that goes from the left to the right in one second.
const MOVING: &str = "<style>@keyframes go { to { left: 80px } } div { position: absolute; left: 0; top: 0; width: 20px; height: 100px; background: #00f; animation: go 1s linear both }</style><div></div>";

/// A canvas of 200 x 100 with a red picture, and the page over it for two seconds.
fn over_red(kind: ClipKind) -> (Fixture, Id) {
    let mut fixture = Fixture::sized(200, 100);
    let red = fixture.image(
        "red.png",
        &Frame::filled(200, 100, [255, 0, 0, 255]).unwrap(),
    );
    fixture.main_clip(red, 0, 60, 0);
    let track = fixture.overlay_track();
    let clip = fixture.clip(track, kind, 0, 60, 0);
    (fixture, clip)
}

/// Where the blue begins in the middle row.
fn left_edge(frame: &Frame) -> Option<u32> {
    (0..frame.width()).find(|x| frame.pixel(*x, frame.height() / 2) == Some(BLUE))
}

#[test]
fn a_page_lies_over_what_is_below() {
    let (fixture, _) = over_red(page("200x100", MOVING));
    let renderer = fixture.renderer();
    let frame = renderer.render_frame(&fixture.project, at(0)).unwrap();
    assert_px(&frame, 10, 50, BLUE, 0, "the box");
    assert_px(&frame, 100, 50, [255, 0, 0, 255], 2, "see-through");
}

#[test]
fn it_moves_with_the_time_of_the_clip_and_then_stands_still() {
    let (mut fixture, clip) = over_red(page("200x100", MOVING));
    let edge = |fixture: &Fixture, frame: i64| {
        left_edge(
            &fixture
                .renderer()
                .render_frame(&fixture.project, at(frame))
                .unwrap(),
        )
    };
    let half = second() / 2;
    assert_eq!(edge(&fixture, half), Some(40));
    assert_eq!(edge(&fixture, second() + 9), Some(80));
    // The right half of a clip that was split goes on where the left one stopped.
    fixture.clip_mut(clip).trim_in = at(half);
    assert_eq!(edge(&fixture, 0), Some(40));
    fixture.clip_mut(clip).trim_in = at(0);
    fixture.clip_mut(clip).speed =
        reframe_core::speed::Speed::constant(reframe_core::rational::Rational::from_int(2));
    assert_eq!(edge(&fixture, 2), Some(32));
}

fn second() -> i64 {
    reframe_core::time::TICKS_PER_SECOND / tpf()
}

#[test]
fn any_order_gives_the_same_frames() {
    let (fixture, _) = over_red(page("200x100", MOVING));
    let frames = [0, 3, 9, 20, 40];
    let fresh = |n: i64| {
        fixture
            .renderer()
            .render_frame(&fixture.project, at(n))
            .unwrap()
    };
    let alone = frames.map(fresh);
    let renderer = fixture.renderer();
    for place in [4, 0, 2, 1, 3, 0, 4] {
        let frame = renderer
            .render_frame(&fixture.project, at(frames[place]))
            .unwrap();
        assert!(frame == alone[place], "frame {}", frames[place]);
    }
    let seen: Vec<Frame> = std::thread::scope(|scope| {
        let draw = |n: i64| renderer.render_frame(&fixture.project, at(n)).unwrap();
        let threads: Vec<_> = frames
            .iter()
            .map(|n| scope.spawn(move || draw(*n)))
            .collect();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    });
    assert!(seen == alone, "drawn at the same time");
}

#[test]
fn it_fills_the_canvas_or_keeps_its_shape() {
    let corner = "<div style=\"position:absolute;right:0;bottom:0;width:10px;height:10px;background:#00f\"></div>";
    let kind = page("100x100", corner);
    let (mut fixture, clip) = over_red(kind);
    let frame = fixture
        .renderer()
        .render_frame(&fixture.project, at(0))
        .unwrap();
    assert_px(&frame, 195, 95, BLUE, 0, "laid out for the canvas");
    if let ClipKind::Page(page) = &mut fixture.clip_mut(clip).kind {
        page.fit = Fit::Own;
    }
    let frame = fixture
        .renderer()
        .render_frame(&fixture.project, at(0))
        .unwrap();
    assert_px(
        &frame,
        145,
        95,
        BLUE,
        0,
        "in the middle, with its own shape",
    );
    assert_px(&frame, 195, 95, [255, 0, 0, 255], 2, "beside it");
}

#[test]
fn a_smaller_preview_shows_the_same() {
    let (fixture, _) = over_red(page("200x100", MOVING));
    let renderer = fixture.renderer();
    let quality = Quality {
        scale: 0.5,
        use_proxies: false,
    };
    let small = renderer
        .render_frame_with(&fixture.project, at(6), quality)
        .unwrap();
    let large = renderer.render_frame(&fixture.project, at(6)).unwrap();
    assert_eq!((small.width(), large.width()), (100, 200));
    let (small, large) = (left_edge(&small).unwrap(), left_edge(&large).unwrap());
    assert!((2 * small).abs_diff(large) <= 2, "{small} {large}");
}

#[test]
fn it_shows_pictures_of_the_project() {
    let mut fixture = Fixture::sized(200, 100);
    let green = fixture.image("green.png", &Frame::filled(8, 8, [0, 200, 0, 255]).unwrap());
    let track = fixture.overlay_track();
    let picture = format!(
        "<img src=\"media:{}\" width=\"100\" height=\"100\">",
        green.0
    );
    fixture.clip(track, page("200x100", &picture), 0, 30, 0);
    let frame = fixture
        .renderer()
        .render_frame(&fixture.project, at(0))
        .unwrap();
    assert_px(&frame, 50, 50, [0, 200, 0, 255], 2, "the picture");
}

#[test]
fn what_cannot_be_shown_is_said() {
    let (fixture, clip) = over_red(page("200x100", "<script>x</script>"));
    let frame = fixture
        .renderer()
        .render_frame(&fixture.project, at(0))
        .unwrap();
    assert_px(
        &frame,
        10,
        50,
        [255, 0, 0, 255],
        2,
        "a refused page draws nothing",
    );
    let found = unavailable(&fixture.project);
    assert!(
        found
            .iter()
            .any(|one| one.clip == clip && one.what == "page"),
        "{found:?}"
    );

    let (fixture, clip) = over_red(page(
        "200x100",
        "<p style=\"font-family:Nobody Has This\">a</p>",
    ));
    let found = unavailable(&fixture.project);
    let named = |one: &reframe_render::Unavailable| (one.clip, one.what, one.id.clone());
    assert_eq!(
        found.iter().map(named).collect::<Vec<_>>(),
        [(clip, "font", "Nobody Has This".to_owned())]
    );

    let (fixture, clip) = over_red(page("200x100", "<p>\u{1f389} ä → &nbsp; سلام</p>"));
    let found = unavailable(&fixture.project);
    assert_eq!(
        found.iter().map(named).collect::<Vec<_>>(),
        [(clip, "sign", "\u{1f389}".to_owned())]
    );

    let many =
        "<i style=\"position:absolute;inset:0;background:#f004;filter:blur(2px)\"></i>".repeat(30);
    let (fixture, clip) = over_red(page("200x100", &many));
    let error = fixture
        .renderer()
        .render_frame(&fixture.project, at(0))
        .unwrap_err();
    assert!(
        matches!(error, RenderError::Page { clip: found, .. } if found == clip.0),
        "{error}"
    );
}

#[test]
fn an_export_has_the_picture_of_the_player_and_its_soft_edges() {
    let mut fixture = Fixture::sized(200, 100);
    let soft = "<div style=\"width:200px;height:100px;background:linear-gradient(90deg,#00f0,#00f)\"></div>";
    let track = fixture.overlay_track();
    let clip = fixture.clip(track, page("200x100", soft), 0, 3, 0);
    let options = RenderOptions {
        no_background: true,
        ..RenderOptions::exact()
    };
    let renderer = Renderer::new(fixture.root(), options).unwrap();
    let drawn = renderer.clip_layer(&fixture.project, clip, at(1)).unwrap();
    assert!((100..156).contains(&drawn.pixel(100, 50).unwrap()[3]));
    for (preset, file, far) in [
        (Preset::MovProRes, "a.mov", 4),
        (Preset::MkvFfv1, "a.mkv", 0),
        (Preset::WebmVp9, "a.webm", 24),
    ] {
        let out = fixture.root().join(file);
        let request = ExportRequest {
            transparent: true,
            only: Some(clip),
            hardware: HwPolicy::Off,
            ..ExportRequest::from_preset(preset, &out)
        };
        export(
            fixture.root(),
            &fixture.project,
            &request,
            &mut |_| {},
            &CancelToken::new(),
        )
        .unwrap();
        let written = VideoDecoder::open(
            &out,
            DecodeOptions {
                hardware: HwPolicy::Off,
                ..DecodeOptions::default()
            },
        )
        .unwrap()
        .frame_at(at(1))
        .unwrap();
        for x in (4..200).step_by(8) {
            let alpha = |frame: &Frame| frame.pixel(x, 50).unwrap()[3];
            assert!(
                alpha(&written).abs_diff(alpha(&drawn)) <= far,
                "{file} at {x}"
            );
        }
    }
}

#[test]
fn it_has_thumbnails() {
    let (fixture, clip) = over_red(page("200x100", MOVING));
    let small = fixture
        .renderer()
        .clip_thumbnails(&fixture.project, clip, 12, 50)
        .unwrap();
    assert_eq!(small.len(), 12);
    // The first is of a quarter of a second, when the box still moves.
    assert!(small[0] != small[11]);
}

#[test]
fn parts_can_be_found_at_a_time_of_the_timeline() {
    let moving = MOVING.replace("<div>", "<div id=\"box\">");
    let (mut fixture, clip) = over_red(page("200x100", &moving));
    fixture.clip_mut(clip).start = at(10);
    let found = fixture
        .renderer()
        .page_boxes(&fixture.project, clip, at(15));
    let found = found.unwrap().unwrap();
    assert_eq!((found.size, found.by), ([200, 100], 1.0));
    assert_eq!(found.elements[0].corners()[0], [40.0, 0.0]);
    let red = fixture.project.timeline.main.clips[0].id;
    let none = fixture.renderer().page_boxes(&fixture.project, red, at(0));
    assert_eq!(none.unwrap(), None);
}
