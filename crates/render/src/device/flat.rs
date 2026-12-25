//! The same devices as plain outlines, seen from the front.

use reframe_core::graphic::device::DeviceModel;

use super::models::{Cutout, model};

/// Everything in millimetres from the upper left corner of the device's box, y down.
pub struct Flat {
    pub size: [f32; 2],
    /// Left, top, width, height and the radius of the corners, from the back to the front.
    pub body: Vec<([f32; 4], f32)>,
    pub screen: ([f32; 4], f32),
    /// The opening for the camera, black.
    pub opening: Option<([f32; 4], f32)>,
}

pub fn outline(device: DeviceModel) -> Flat {
    let m = model(device);
    let s = m.screen;
    let (sw, sh) = (s.hw * 2.0, s.hh * 2.0);
    // The bezel: sides, top and bottom, and the radius of the body.
    let (side, top, bottom, radius) = match device {
        DeviceModel::Phone | DeviceModel::PhonePunchHole => (2.1, 2.1, 2.1, s.radius + 2.1),
        DeviceModel::Tablet => (6.0, 6.0, 6.0, s.radius + 6.0),
        DeviceModel::Laptop => (6.0, 6.0, 9.0, 8.0),
        DeviceModel::Monitor => (8.0, 8.0, 26.0, 7.0),
    };
    let (w, h) = (sw + 2.0 * side, sh + top + bottom);
    // What stands under the body.
    let (size, left, mut body) = match device {
        DeviceModel::Laptop => {
            let wide = w * 1.18;
            let base = ([0.0, h - 1.0, wide, 10.0], 5.0);
            ([wide, h + 9.0], (wide - w) / 2.0, vec![base])
        }
        DeviceModel::Monitor => {
            let neck = ([w / 2.0 - 35.0, h - 4.0, 70.0, 64.0], 0.0);
            let foot = ([w / 2.0 - 110.0, h + 58.0, 220.0, 10.0], 5.0);
            ([w, h + 68.0], 0.0, vec![neck, foot])
        }
        _ => ([w, h], 0.0, Vec::new()),
    };
    body.push(([left, 0.0, w, h], radius));
    let screen = [left + side, top, sw, sh];
    let middle = [screen[0] + s.hw, screen[1] + s.hh];
    let opening = |cx: f32, cy: f32, hw: f32, hh: f32| {
        let (x, y) = (middle[0] + cx - s.cx, middle[1] - (cy - s.cy));
        Some(([x - hw, y - hh, hw * 2.0, hh * 2.0], hw.min(hh)))
    };
    Flat {
        size,
        body,
        screen: (screen, s.radius),
        opening: match m.cutout {
            Cutout::None => None,
            Cutout::Pill { cx, cy, hw, hh } => opening(cx, cy, hw, hh),
            Cutout::Circle { cx, cy, r } => opening(cx, cy, r, r),
        },
    }
}
