//! Tests for the 3D devices: golden pictures of the five models and the properties a device
//! must keep whatever its pose (the screen stays square-on, the picture is the same however many
//! threads drew it, a spin never touches the edge of the viewport).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{
    Scene, render_device, render_device_with_threads, screen_box, screen_center_px,
    screen_texture_size,
};
use reframe_core::graphic::device::{Device, DeviceModel};

/// How far a golden pixel may differ from the rendered one, per channel.
const TOLERANCE: u8 = 2;

/// A picture with flat bands and a mark in the middle, so a wrong or shifted screen shows up.
fn screen_picture(w: u32, h: u32) -> tiny_skia::Pixmap {
    let mut pix = tiny_skia::Pixmap::new(w, h).expect("screen picture");
    let data = pix.data_mut();
    for y in 0..h as usize {
        for x in 0..w as usize {
            let i = (y * w as usize + x) * 4;
            let band = (y * 8 / h as usize).is_multiple_of(2);
            let centre = x.abs_diff(w as usize / 2) < w as usize / 12
                && y.abs_diff(h as usize / 2) < h as usize / 12;
            let (r, g, b) = if centre {
                (255, 255, 255)
            } else if band {
                (220, 40, 30)
            } else {
                (20, 60, 200)
            };
            data[i] = r;
            data[i + 1] = g;
            data[i + 2] = b;
            data[i + 3] = 255;
        }
    }
    pix
}

fn device(model: DeviceModel) -> Device {
    Device {
        model,
        tilt: 8.0,
        turn: -22.0,
        ..Device::default()
    }
}

fn render(d: &Device, w: u32, h: u32) -> tiny_skia::Pixmap {
    let (tw, th) = screen_texture_size(d, w, h);
    let screen = screen_picture(tw, th);
    let scene = Scene {
        device: d,
        screen: Some(&screen),
        width: w,
        height: h,
        window: None,
        draft: false,
    };
    render_device(&scene).expect("device")
}

fn alpha(pix: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
    let i = ((y * pix.width() + x) * 4 + 3) as usize;
    pix.data()[i]
}

fn rgb(pix: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * pix.width() + x) * 4) as usize;
    [pix.data()[i], pix.data()[i + 1], pix.data()[i + 2]]
}

/// The pictures were drawn by OpenDesigner's own code (commit ecfac94), so the port changed nothing
/// by accident.
fn check_golden(model: DeviceModel) {
    let got = render(&device(model), 256, 384);
    let path = format!(
        "{}/src/device/golden/{}.png",
        env!("CARGO_MANIFEST_DIR"),
        model.name()
    );
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut reader = png::Decoder::new(file).read_info().unwrap();
    let mut want = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut want).unwrap();
    assert_eq!((info.width, info.height), (got.width(), got.height()));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let pairs = got.data().iter().zip(&want);
    let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= TOLERANCE, "{} differs by {worst}", model.name());
}

#[test]
fn golden_pictures_match() {
    for m in DeviceModel::ALL {
        check_golden(m);
    }
}

#[test]
fn the_screen_centre_is_the_picture_centre_when_the_device_faces_the_viewer() {
    let d = Device {
        model: DeviceModel::Phone,
        lens: 3.0,
        ..Device::default()
    };
    let (w, h) = (256u32, 384u32);
    let (tw, th) = screen_texture_size(&d, w, h);
    let screen = screen_picture(tw, th);
    let scene = Scene {
        device: &d,
        screen: Some(&screen),
        width: w,
        height: h,
        window: None,
        draft: false,
    };
    let got = render_device(&scene).expect("device");
    let (cx, cy) = screen_center_px(&d, w, h).expect("screen centre");
    let x = cx.round().clamp(0.0, (w - 1) as f32) as u32;
    let y = cy.round().clamp(0.0, (h - 1) as f32) as u32;
    let pixel = rgb(&got, x, y);
    // The middle of the picture is a white mark: the screen shows it where it should.
    let middle = rgb(&screen, tw / 2, th / 2);
    for c in 0..3 {
        assert!(
            (i32::from(pixel[c]) - i32::from(middle[c])).abs() <= 12,
            "screen centre {x},{y} is {pixel:?}, not the picture's {middle:?}"
        );
    }
}

#[test]
fn a_device_without_a_picture_has_a_dark_screen() {
    let mut d = Device {
        model: DeviceModel::Phone,
        ..Device::default()
    };
    d.turn = -22.0;
    let (w, h) = (192u32, 320u32);
    let scene = Scene {
        device: &d,
        screen: None,
        width: w,
        height: h,
        window: None,
        draft: false,
    };
    let got = render_device(&scene).expect("device");
    let (cx, cy) = screen_center_px(&d, w, h).expect("screen centre");
    let x = cx.round().clamp(0.0, (w - 1) as f32) as u32;
    let y = cy.round().clamp(0.0, (h - 1) as f32) as u32;
    let pixel = rgb(&got, x, y);
    assert!(
        pixel[0] < 120 && pixel[1] < 120 && pixel[2] < 130,
        "a switched-off screen is {pixel:?}, not dark"
    );
}

#[test]
fn a_device_facing_the_viewer_is_left_right_symmetric() {
    let d = Device {
        model: DeviceModel::Phone,
        shadow: 0.0,
        ..Device::default()
    };
    let (w, h) = (192u32, 320u32);
    let got = render(&d, w, h);
    // How much of the device each column holds: the same on the left and the right.
    let column = |x: u32| -> u64 { (0..h).map(|y| u64::from(alpha(&got, x, y))).sum() };
    let total: u64 = (0..w).map(column).sum();
    for x in 0..w / 2 {
        let (a, b) = (column(x), column(w - 1 - x));
        let diff = a.abs_diff(b);
        assert!(
            diff * 100 <= total.max(1),
            "the outline is not symmetric at column {x}: {a} vs {b}"
        );
    }
    // And the outline itself reaches as far on one side as on the other.
    let edge = |x: u32| (0..h).any(|y| alpha(&got, x, y) > 0);
    let left = (0..w).find(|&x| edge(x)).expect("a left edge");
    let right = (0..w).rev().find(|&x| edge(x)).expect("a right edge");
    assert!(
        left.abs_diff(w - 1 - right) <= 1,
        "the outline runs from {left} to {right}, not from one side to the other"
    );
}

#[test]
fn a_device_turned_around_shows_no_screen() {
    let d = Device {
        model: DeviceModel::Phone,
        turn: 180.0,
        ..Device::default()
    };
    let (w, h) = (192u32, 320u32);
    let got = render(&d, w, h);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = rgb(&got, x, y);
            let screenish = r > 180 && b > 180 && g < 110;
            assert!(!screenish, "a screen pixel at {x},{y}: {r},{g},{b}");
        }
    }
}

#[test]
fn the_corners_are_clear() {
    let d = device(DeviceModel::Phone);
    let (w, h) = (192u32, 320u32);
    let got = render(&d, w, h);
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(alpha(&got, x, y), 0, "corner {x},{y} is not clear");
    }
}

#[test]
fn the_shadow_only_falls_outside_the_device() {
    let mut d = device(DeviceModel::Phone);
    d.shadow = 0.0;
    let (w, h) = (192u32, 320u32);
    let plain = render(&d, w, h);
    d.shadow = 0.35;
    let shadowed = render(&d, w, h);
    let mut changed = 0;
    for y in 0..h {
        for x in 0..w {
            let same = rgb(&plain, x, y) == rgb(&shadowed, x, y)
                && alpha(&plain, x, y) == alpha(&shadowed, x, y);
            if same {
                continue;
            }
            changed += 1;
            assert!(
                alpha(&plain, x, y) < 255,
                "the shadow changed the device itself at {x},{y}"
            );
        }
    }
    assert!(
        changed > 100,
        "the shadow changed nothing ({changed} pixels)"
    );
}

#[test]
fn the_picture_does_not_depend_on_the_thread_count() {
    let d = device(DeviceModel::Laptop);
    let (w, h) = (192u32, 320u32);
    let (tw, th) = screen_texture_size(&d, w, h);
    let screen = screen_picture(tw, th);
    let one = render_device_with_threads(
        &Scene {
            device: &d,
            screen: Some(&screen),
            width: w,
            height: h,
            window: None,
            draft: false,
        },
        1,
    )
    .expect("device");
    let many = render_device_with_threads(
        &Scene {
            device: &d,
            screen: Some(&screen),
            width: w,
            height: h,
            window: None,
            draft: false,
        },
        7,
    )
    .expect("device");
    assert_eq!(
        one.data(),
        many.data(),
        "the thread count changed the picture"
    );
    let again = render(&d, w, h);
    assert_eq!(one.data(), again.data(), "the picture is not reproducible");
}

/// The device fills its box: the silhouette reaches nearly the whole of the smaller side.
#[test]
fn the_device_fills_its_viewport() {
    let d = Device {
        model: DeviceModel::Phone,
        tilt: 8.0,
        turn: -18.0,
        ..Device::default()
    };
    let (w, h) = (420u32, 913u32);
    let got = render(&d, w, h);
    let (mut x0, mut x1, mut y0, mut y1) = (w, 0u32, h, 0u32);
    let mut area = 0u64;
    for y in 0..h {
        for x in 0..w {
            if alpha(&got, x, y) > 0 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
                area += 1;
            }
        }
    }
    let tall = (y1 - y0 + 1) as f64 / f64::from(h);
    let wide = (x1 - x0 + 1) as f64 / f64::from(w);
    println!(
        "the device covers {tall:.3} of the height and {wide:.3} of the width ({:.3} of the area)",
        area as f64 / f64::from(w * h)
    );
    assert!(tall > 0.85, "the device only fills {tall} of the viewport");
    assert!(wide > 0.85, "the device only fills {wide} of the viewport");
    assert!(
        x0 > 0 && y0 > 0 && x1 < w - 1 && y1 < h - 1,
        "the device touches the edge"
    );
}

/// A turn and a tilt together throw the silhouette wider than the device's own box; the camera
/// steps back for those, so the device still stays in its viewport.
#[test]
fn a_turned_and_tilted_device_stays_in_its_viewport() {
    let (w, h) = (160u32, 260u32);
    for turn in 0..12 {
        for tilt in 0..6 {
            let d = Device {
                model: DeviceModel::Phone,
                turn: f64::from(turn) * 30.0,
                tilt: f64::from(tilt) * 20.0,
                ..Device::default()
            };
            let got = render(&d, w, h);
            for x in 0..w {
                assert_eq!(alpha(&got, x, 0), 0, "top edge at {turn},{tilt}");
                assert_eq!(alpha(&got, x, h - 1), 0, "bottom edge at {turn},{tilt}");
            }
            for y in 0..h {
                assert_eq!(alpha(&got, 0, y), 0, "left edge at {turn},{tilt}");
                assert_eq!(alpha(&got, w - 1, y), 0, "right edge at {turn},{tilt}");
            }
        }
    }
}

#[test]
fn a_spin_never_touches_the_edge_of_the_viewport() {
    let d = Device {
        model: DeviceModel::Phone,
        ..Device::default()
    };
    let (w, h) = (160u32, 260u32);
    for step in 0..24 {
        let mut d = d.clone();
        d.turn = f64::from(step) * 15.0;
        let got = render(&d, w, h);
        for x in 0..w {
            assert_eq!(alpha(&got, x, 0), 0, "top edge at step {step}");
            assert_eq!(alpha(&got, x, h - 1), 0, "bottom edge at step {step}");
        }
        for y in 0..h {
            assert_eq!(alpha(&got, 0, y), 0, "left edge at step {step}");
            assert_eq!(alpha(&got, w - 1, y), 0, "right edge at step {step}");
        }
    }
}

/// A part of the picture is what the whole picture has there, shadow and all.
#[test]
fn a_part_is_cut_from_the_same_picture() {
    let d = device(DeviceModel::Phone);
    let (w, h) = (400u32, 600u32);
    let (tw, th) = screen_texture_size(&d, w, h);
    let screen = screen_picture(tw, th);
    let draw = |window| {
        let scene = Scene {
            device: &d,
            screen: Some(&screen),
            width: w,
            height: h,
            window,
            draft: false,
        };
        render_device(&scene).unwrap()
    };
    let whole = draw(None);
    for window in [[0, 0, 400, 300], [90, 210, 220, 390], [130, 10, 270, 333]] {
        let part = draw(Some(window));
        let [left, top, pw, ph] = window;
        assert_eq!((part.width(), part.height()), (pw, ph));
        let mut worst = 0;
        for y in 0..ph {
            for x in 0..pw {
                let i = ((y * pw + x) * 4) as usize;
                let j = (((y + top) * w + x + left) * 4) as usize;
                for c in 0..4 {
                    worst = worst.max(part.data()[i + c].abs_diff(whole.data()[j + c]));
                }
            }
        }
        // The outline that the shadow comes from is sampled once more, not measured.
        assert!(worst <= 3, "{window:?} differs by {worst}");
    }
}

/// The box says where the screen of a device that faces the viewer is drawn.
#[test]
fn the_screen_box_is_where_the_screen_is_drawn() {
    for model in DeviceModel::ALL {
        let d = Device {
            model,
            glare: 0.0,
            shadow: 0.0,
            ..Device::default()
        };
        let (w, h) = (600u32, 500u32);
        let mut white = tiny_skia::Pixmap::new(64, 64).unwrap();
        white.fill(tiny_skia::Color::WHITE);
        let scene = Scene {
            device: &d,
            screen: Some(&white),
            width: w,
            height: h,
            window: None,
            draft: false,
        };
        let drawn = render_device(&scene).unwrap();
        let bright = |x: u32, y: u32| rgb(&drawn, x, y).iter().all(|v| *v > 240);
        let found = screen_box(&d, f64::from(w), f64::from(h));
        let row = found.middle[1].round() as u32;
        let first = (0..w).find(|x| bright(*x, row)).unwrap();
        let last = (0..w).rfind(|x| bright(*x, row)).unwrap();
        let [left, right] = [-0.5, 0.5].map(|side| found.middle[0] + side * found.size[0]);
        assert!(
            (f64::from(first) - left).abs() < 2.0,
            "{model:?}: {first} {left}"
        );
        assert!(
            (f64::from(last) - right).abs() < 2.5,
            "{model:?}: {last} {right}"
        );
    }
}

/// Without reflection the glass does nothing, wherever on the screen and from whatever side.
#[test]
fn a_screen_without_reflection_has_the_colours_of_its_picture_everywhere() {
    let color = tiny_skia::Color::from_rgba8(215, 85, 95, 255);
    for model in DeviceModel::ALL {
        for turn in [0.0, 40.0] {
            let d = Device {
                model,
                turn,
                glare: 0.0,
                shadow: 0.0,
                ..Device::default()
            };
            let (w, h) = (300u32, 260u32);
            let mut picture = tiny_skia::Pixmap::new(64, 64).unwrap();
            picture.fill(color);
            let scene = Scene {
                device: &d,
                screen: Some(&picture),
                width: w,
                height: h,
                window: None,
                draft: false,
            };
            let drawn = render_device(&scene).unwrap();
            let like = |x: u32, y: u32| {
                let off = rgb(&drawn, x, y).into_iter().zip([215u8, 85, 95]);
                off.map(|(a, b)| a.abs_diff(b)).max().unwrap()
            };
            // Whatever is red like the picture must be the picture, except where it meets the frame.
            let (mut exact, mut near) = (0u32, 0u32);
            for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
                match like(x, y) {
                    0..=1 => exact += 1,
                    2..=12 => near += 1,
                    _ => {}
                }
            }
            assert!(exact > 2_000, "{model:?} {turn}: {exact}");
            assert!(
                near * 50 < exact,
                "{model:?} {turn}: {near} of {exact} are off"
            );
        }
    }
}
