#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A picture in a graphic with the values of a clip looks as that clip does, and its file stays as it is.

mod common;

use common::{Fixture, at};
use reframe_core::clip::ClipKind;
use reframe_core::graphic::photo::{LocalChange, Photo};
use reframe_core::graphic::{Graphic, ImageFit, Node, NodeKind, NodeProperty};
use reframe_core::keyframe::{Interpolation, Keyframe, KeyframeTrack};
use reframe_core::project::{AssetKind, Id};
use reframe_core::property::PropertyPath;
use reframe_core::visual::{
    AdjustmentParam, Adjustments, CropRect, CurvePoint, Curves, Filter, HslQualifier, HslRange,
    Mask, MaskShape,
};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer, Window};

const W: u32 = 120;
const H: u32 = 80;

/// Every colour somewhere, and no two places alike.
fn colourful(w: u32, h: u32) -> Frame {
    let mut picture = Frame::new(w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let (r, g) = (x * 255 / w, y * 255 / h);
            let b = (x + 2 * y) * 255 / (w + 2 * h);
            picture.set_pixel(x, y, [r as u8, g as u8, b as u8, 255]);
        }
    }
    picture
}

struct Scene {
    fx: Fixture,
    asset: Id,
    clip: Id,
    node: Id,
}

impl Scene {
    fn new(picture: &Frame, photo: Photo, place: impl FnOnce(Node) -> Node) -> Scene {
        let mut fx = Fixture::sized(W, H);
        let asset = fx.image("photo.png", picture);
        let kind = NodeKind::Image {
            asset,
            fit: ImageFit::Contain,
            corner_radius: 0.0,
        };
        let id = fx.project.alloc_id();
        let node = Node {
            id,
            photo: Some(Box::new(photo)),
            ..Node::new(kind).at(0.0, 0.0, f64::from(W), f64::from(H))
        };
        let graphic = Graphic {
            nodes: vec![place(node)],
            ..Graphic::new(f64::from(W), f64::from(H))
        };
        let track = fx.overlay_track();
        let clip = fx.clip(track, ClipKind::Graphic(Box::new(graphic)), 0, 10, 0);
        Scene {
            fx,
            asset,
            clip,
            node: id,
        }
    }

    fn frame(&self, frame: i64) -> Frame {
        self.fx.check();
        let renderer = Renderer::new(self.fx.root(), RenderOptions::exact()).unwrap();
        renderer.render_frame(&self.fx.project, at(frame)).unwrap()
    }

    fn photo(&mut self) -> &mut Photo {
        let track = &mut self.fx.project.timeline.overlay[0];
        let ClipKind::Graphic(graphic) = &mut track.clips[0].kind else {
            panic!("a graphic");
        };
        graphic.nodes[0].photo.as_mut().unwrap()
    }
}

fn furthest(a: &Frame, b: &Frame) -> u8 {
    let pairs = a.data().iter().zip(b.data());
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

fn curves() -> Curves {
    let point = |x, y| CurvePoint { x, y };
    Curves {
        master: vec![point(0.0, 0.1), point(0.5, 0.6), point(1.0, 0.9)],
        blue: vec![point(0.0, 0.0), point(1.0, 0.7)],
        ..Curves::default()
    }
}

#[test]
fn the_same_values_look_the_same_in_a_clip_and_in_a_graphic() {
    let light = Adjustments {
        exposure: 12.0,
        contrast: 25.0,
        temperature: -30.0,
        highlights: -40.0,
        shadows: 30.0,
        ..Adjustments::default()
    };
    let detail = Adjustments {
        sharpen: 60.0,
        vignette: 70.0,
        saturation: -35.0,
        ..Adjustments::default()
    };
    let ranges = Adjustments {
        hsl: vec![HslQualifier {
            range: HslRange::Blue,
            hue: 40.0,
            saturation: 20.0,
            luminance: -10.0,
        }],
        curves: curves(),
        ..Adjustments::default()
    };
    let filter = reframe_fx::filters::all().first().unwrap().id.to_owned();
    let filter = Some(Filter {
        id: filter,
        intensity: 0.7,
    });
    let cut = CropRect {
        left: 0.25,
        top: 0.125,
        right: 0.25,
        bottom: 0.375,
    };
    let cases = [
        ("light", light.clone(), None, false, CropRect::default()),
        ("detail", detail, None, false, CropRect::default()),
        (
            "ranges and curves",
            ranges,
            None,
            false,
            CropRect::default(),
        ),
        ("filter", light.clone(), filter, false, CropRect::default()),
        ("lut and crop", light, None, true, cut),
    ];
    for (name, adjustments, filter, lut, crop) in cases {
        let photo = Photo {
            adjustments: adjustments.clone(),
            filter: filter.clone(),
            crop,
            ..Photo::default()
        };
        let mut scene = Scene::new(&colourful(W, H), photo, |node| node);
        let mut table = String::from("LUT_3D_SIZE 2\n");
        for i in 0..8 {
            table.push_str(&format!(
                "{} {} {}\n",
                1 - (i & 1),
                (i >> 1) & 1,
                1 - (i >> 2)
            ));
        }
        std::fs::write(scene.fx.media("x.cube"), table).unwrap();
        let table = scene.fx.asset(AssetKind::Lut, "x.cube");
        let table = lut.then_some(table);
        scene.photo().lut = table;
        let node = scene.frame(0);
        // The same picture as a clip.
        scene.fx.project.timeline.overlay.clear();
        let clip = scene.fx.main_clip(scene.asset, 0, 10, 0);
        let clip = scene.fx.clip_mut(clip);
        (clip.adjustments, clip.filter, clip.lut) = (adjustments, filter, table);
        clip.transform.crop = crop;
        let expected = scene.frame(0);
        assert!(furthest(&expected, &colourful(W, H)) > 10, "{name}");
        let far = furthest(&node, &expected);
        // An enlarged picture is drawn by two libraries, which round differently.
        let most = if crop == CropRect::default() { 1 } else { 6 };
        assert!(far <= most, "{name}: {far}");
    }
}

#[test]
fn the_file_is_the_same_after_every_change() {
    let photo = Photo {
        turns: 3,
        straighten: 5.0,
        cutout: false,
        adjustments: Adjustments {
            exposure: 50.0,
            ..Adjustments::default()
        },
        ..Photo::default()
    };
    let scene = Scene::new(&colourful(W, H), photo, |node| node);
    let before = std::fs::read(scene.fx.media("photo.png")).unwrap();
    scene.frame(0);
    assert!(before == std::fs::read(scene.fx.media("photo.png")).unwrap());
}

/// Four quarters: red and green above, blue and white below.
fn quarters() -> Frame {
    let mut picture = Frame::new(W, H).unwrap();
    for y in 0..H {
        for x in 0..W {
            let color = match (x < W / 2, y < H / 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255; 4],
            };
            picture.set_pixel(x, y, color);
        }
    }
    picture
}

/// The colours near the corners: upper left, upper right, lower left, lower right.
fn corners(frame: &Frame, [x, y, w, h]: [u32; 4]) -> String {
    let near = [(3, 3), (w - 4, 3), (3, h - 4), (w - 4, h - 4)];
    let name = |(dx, dy)| match frame.pixel(x + dx, y + dy).unwrap() {
        [255, 0, 0, _] => 'r',
        [0, 255, 0, _] => 'g',
        [0, 0, 255, _] => 'b',
        [255, 255, 255, _] => 'w',
        _ => '?',
    };
    near.into_iter().map(name).collect()
}

#[test]
fn it_is_turned_mirrored_and_cropped() {
    let whole = [0, 0, W, H];
    // Turned it is as high as its box: 80 of 120, and 53 wide.
    let upright = [34, 0, 53, H];
    for (photo, seen, expected) in [
        (Photo::default(), whole, "rgbw"),
        (
            Photo {
                turns: 1,
                ..Photo::default()
            },
            upright,
            "brwg",
        ),
        (
            Photo {
                turns: 2,
                ..Photo::default()
            },
            whole,
            "wbgr",
        ),
        (
            Photo {
                flip_h: true,
                ..Photo::default()
            },
            whole,
            "grwb",
        ),
        (
            Photo {
                flip_v: true,
                turns: 3,
                ..Photo::default()
            },
            upright,
            "wgbr",
        ),
        (
            Photo {
                crop: CropRect {
                    left: 0.5,
                    top: 0.5,
                    ..CropRect::default()
                },
                ..Photo::default()
            },
            whole,
            "wwww",
        ),
    ] {
        let scene = Scene::new(&quarters(), photo.clone(), |node| node);
        assert_eq!(corners(&scene.frame(0), seen), expected, "{photo:?}");
    }
    // The left half fills a square box, or its right one.
    for (focus, expected) in [([0.0, 0.5], "rgbw"), ([1.0, 0.5], "rgbw")] {
        let photo = Photo {
            focus,
            ..Photo::default()
        };
        let scene = Scene::new(&quarters(), photo, |mut node| {
            node.kind = match node.kind {
                NodeKind::Image { asset, .. } => NodeKind::Image {
                    asset,
                    fit: ImageFit::Cover,
                    corner_radius: 0.0,
                },
                kind => kind,
            };
            node.at(0.0, 0.0, 80.0, 80.0)
        });
        let frame = scene.frame(0);
        assert_eq!(corners(&frame, [0, 0, 80, 80]), expected);
        // The middle of the picture is at 60 or at 20 of the box.
        let red = frame.pixel(40, 10).unwrap() == [255, 0, 0, 255];
        assert_eq!(red, focus[0] == 0.0);
    }
}

#[test]
fn straightened_no_corner_is_empty() {
    for straighten in [-20.0, 3.0, 45.0] {
        let photo = Photo {
            straighten,
            ..Photo::default()
        };
        let white = Frame::filled(W, H, [255; 4]).unwrap();
        let frame = Scene::new(&white, photo, |node| node).frame(0);
        assert_eq!(corners(&frame, [0, 0, W, H]), "wwww");
        assert_eq!(frame.pixel(0, 0), Some([255; 4]), "{straighten}");
    }
}

#[test]
fn a_part_is_changed_and_the_rest_is_not() {
    let grey = Frame::filled(W, H, [100, 100, 100, 255]).unwrap();
    let local = LocalChange {
        brush: None,
        mask: Mask {
            center_x: 0.25,
            width: 0.3,
            height: 0.5,
            ..Mask::new(MaskShape::Circle)
        },
        adjustments: Adjustments {
            exposure: 30.0,
            ..Adjustments::default()
        },
        hidden: false,
    };
    let photo = Photo {
        local: vec![local],
        ..Photo::default()
    };
    let mut scene = Scene::new(&grey, photo, |node| node);
    let frame = scene.frame(0);
    assert!(frame.pixel(30, 40).unwrap()[0] > 130);
    assert_eq!(frame.pixel(90, 40), Some([100, 100, 100, 255]));
    // The mask is on the picture: turned round, it is on the other side.
    scene.photo().turns = 2;
    let frame = scene.frame(0);
    assert_eq!(frame.pixel(30, 40), Some([100, 100, 100, 255]));
    assert!(frame.pixel(90, 40).unwrap()[0] > 130);
    scene.photo().local[0].hidden = true;
    assert_eq!(scene.frame(0).pixel(90, 40), Some([100, 100, 100, 255]));
}

#[test]
fn light_and_crop_can_be_animated() {
    let grey = Frame::filled(W, H, [100, 100, 100, 255]).unwrap();
    let mut scene = Scene::new(&grey, Photo::default(), |node| node);
    let property = NodeProperty::Adjust(AdjustmentParam::Brightness);
    let path = PropertyPath::Node {
        node: scene.node,
        property,
    };
    assert!(path.to_string().ends_with(".photo.brightness"));
    let key = |frame, value: f64| Keyframe {
        time: at(frame),
        value: value.into(),
        interpolation: Interpolation::Linear,
    };
    let track = KeyframeTrack::new(vec![key(0, 0.0), key(8, 60.0)]).unwrap();
    let clip = scene.clip;
    scene.fx.clip_mut(clip).keyframes.insert(path, track);
    let light = |frame| scene.frame(frame).pixel(60, 40).unwrap()[0];
    let (first, middle, last) = (light(0), light(4), light(8));
    assert!(
        first == 100 && middle > first && last > middle,
        "{first} {middle} {last}"
    );
}

#[cfg(feature = "neural")]
#[test]
fn only_the_subject_is_shown_and_without_a_model_it_is_said() {
    use reframe_neural::matte::Alpha;
    use reframe_render::{CutoutResolver, RenderError};
    use std::sync::Arc;

    struct LeftHalf;
    impl CutoutResolver for LeftHalf {
        fn matte(&self, _: u64, frame: &Frame) -> reframe_render::Result<Alpha> {
            let (w, h) = (frame.width(), frame.height());
            let alpha = (0..w * h).map(|i| if i % w < w / 2 { 255 } else { 0 });
            Ok(Alpha::new(w, h, alpha.collect()).unwrap())
        }
    }
    let photo = Photo {
        cutout: true,
        ..Photo::default()
    };
    let white = Frame::filled(W, H, [255; 4]).unwrap();
    let scene = Scene::new(&white, photo, |node| node);
    let options = RenderOptions::exact();
    let renderer =
        Renderer::with_cutout_resolver(scene.fx.root(), options, Arc::new(LeftHalf)).unwrap();
    let frame = renderer.render_frame(&scene.fx.project, at(0)).unwrap();
    assert_eq!(frame.pixel(20, 40), Some([255; 4]));
    assert_eq!(frame.pixel(100, 40), Some([0, 0, 0, 255]));
    let renderer = Renderer::new(scene.fx.root(), options).unwrap();
    let missing = renderer.render_frame(&scene.fx.project, at(0));
    assert!(matches!(missing, Err(RenderError::CutoutUnavailable(_))));
}

/// Run with `--release -- --ignored --nocapture`.
#[test]
#[ignore = "measures"]
fn how_long_a_step_of_a_slider_takes() {
    for (w, h) in [(4243, 2828), (6000, 4000), (8000, 6000)] {
        let mut scene = Scene::new(&colourful(w, h), Photo::default(), |node| node);
        // As a photo project shows it, in a window of 1500 pixels.
        let clip = scene
            .fx
            .project
            .timeline
            .overlay
            .pop()
            .unwrap()
            .clips
            .remove(0);
        scene.fx.project.timeline.main.clips.push(clip);
        let renderer = Renderer::new(scene.fx.root(), RenderOptions::default()).unwrap();
        let window = Window {
            x: 0.0,
            y: 0.0,
            scale: 1500.0 / f64::from(W),
            width: 1500,
            height: 1000,
        };
        let mut times = Vec::new();
        for step in 0..6 {
            let main = &mut scene.fx.project.timeline.main.clips[0];
            let ClipKind::Graphic(graphic) = &mut main.kind else {
                panic!("a graphic");
            };
            let photo = graphic.nodes[0].photo.as_mut().unwrap();
            photo.adjustments.exposure = f64::from(step);
            photo.adjustments.contrast = 10.0;
            let start = std::time::Instant::now();
            renderer.render_window(&scene.fx.project, &window).unwrap();
            times.push(start.elapsed());
        }
        println!("{} MP: {times:?}", w * h / 1_000_000);
    }
}

/// A photo of 24 megapixels with a brush over half of it, as a hand draws it: a point is added each time.
#[test]
#[ignore = "measures"]
fn how_long_a_step_of_a_brush_takes() {
    use reframe_core::graphic::brush::{Brush, Stroke, Track};
    let stroke = |from: usize, to: usize| Stroke {
        points: Track(
            (from..to)
                .map(|i| {
                    let t = i as f64 / 200.0;
                    [
                        0.5 + 0.4 * (t * 9.0).cos(),
                        0.5 + 0.4 * (t * 7.0).sin(),
                        1.0,
                    ]
                })
                .collect(),
        ),
        size: 0.15,
        softness: 0.5,
        strength: 0.8,
        erase: true,
        area: false,
        color: None,
    };
    for before in [0, 50, 500, 1_999] {
        let mut scene = Scene::new(&colourful(6000, 4000), Photo::default(), |node| node);
        let clip = scene
            .fx
            .project
            .timeline
            .overlay
            .pop()
            .unwrap()
            .clips
            .remove(0);
        scene.fx.project.timeline.main.clips.push(clip);
        let renderer = Renderer::new(scene.fx.root(), RenderOptions::default()).unwrap();
        let window = Window {
            x: 0.0,
            y: 0.0,
            scale: 1500.0 / f64::from(W),
            width: 1500,
            height: 1000,
        };
        let mut times = Vec::new();
        for step in 0..8 {
            let main = &mut scene.fx.project.timeline.main.clips[0];
            let ClipKind::Graphic(graphic) = &mut main.kind else {
                panic!("a graphic");
            };
            let mut strokes: Vec<Stroke> =
                (0..before).map(|i| stroke(i % 150, i % 150 + 25)).collect();
            strokes.push(stroke(0, 150 + step * 3));
            graphic.nodes[0].brush = Some(Box::new(Brush {
                full: true,
                strokes,
            }));
            let start = std::time::Instant::now();
            renderer.render_window(&scene.fx.project, &window).unwrap();
            times.push(start.elapsed());
        }
        println!("after {before} strokes: {times:?}");
    }
}

#[test]
fn what_is_painted_looks_the_same_on_the_screen_and_in_a_file() {
    use reframe_core::graphic::brush::{Brush, Stroke, Track};
    let mut scene = Scene::new(&colourful(W, H), Photo::default(), |node| Node {
        brush: Some(Box::new(Brush {
            full: true,
            strokes: vec![Stroke {
                points: Track(vec![[0.2, 0.3, 1.0], [0.8, 0.6, 0.5]]),
                size: 0.3,
                softness: 0.6,
                strength: 0.7,
                erase: true,
                area: false,
                color: None,
            }],
        })),
        ..node
    });
    let file = scene.frame(0);
    let clip = scene
        .fx
        .project
        .timeline
        .overlay
        .pop()
        .unwrap()
        .clips
        .remove(0);
    scene.fx.project.timeline.main.clips.push(clip);
    let renderer = Renderer::new(scene.fx.root(), RenderOptions::default()).unwrap();
    let window = Window {
        x: 0.0,
        y: 0.0,
        scale: 1.0,
        width: W,
        height: H,
    };
    let screen = renderer.render_window(&scene.fx.project, &window).unwrap();
    assert!(
        furthest(&file, &screen) <= 2,
        "{}",
        furthest(&file, &screen)
    );
    let [r, g, b, _] = file.pixel(60, 36).unwrap();
    let [r0, g0, b0, _] = colourful(W, H).pixel(60, 36).unwrap();
    let (now, then) = [(r, r0), (g, g0), (b, b0)]
        .map(|(a, b)| (u32::from(a), u32::from(b)))
        .iter()
        .fold((0, 0), |(x, y), (a, b)| (x + a, y + b));
    assert!((now * 10).abs_diff(then * 3) < then, "{now} {then}");
}
