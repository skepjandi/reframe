//! A phone, tablet, laptop or monitor in 3D, with a picture or a recording on its screen. The device is
//! data: which model, how it is turned and lit. `render` draws it from a generated model.
//!
//! No model is a manufacturer's design or carries a name: the proportions are typical of the kind,
//! and the outline is neutral.

use serde::{Deserialize, Serialize};

use super::{ImageFit, NodeProperty};
use crate::color::Rgba;
use crate::keyframe::KeyValue;
use crate::project::Id;
use crate::time::{TICKS_PER_SECOND, Ticks};
use crate::visual::{FieldResult, check, in_range, is_default, is_one, one};

/// Ten whole turns either way.
pub const MAX_TURN: f64 = 3_600.0;
pub const ZOOM: [f64; 2] = [0.05, 10.0];
/// Degrees of view: a small angle is nearly flat, a large one looks like a wide lens.
pub const LENS: [f64; 2] = [1.0, 100.0];
pub const MAX_LIGHT: f64 = 360.0;
pub const SPEED: [f64; 2] = [0.1, 10.0];
pub const MAX_TOUCHES: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeviceModel {
    /// Thin even bezel, a pill-shaped opening at the top.
    #[default]
    Phone,
    /// A phone with a round opening for the camera.
    PhonePunchHole,
    Tablet,
    /// Opened past upright, with a keyboard.
    Laptop,
    /// On a stand.
    Monitor,
}

impl DeviceModel {
    pub const ALL: [DeviceModel; 5] = [
        DeviceModel::Phone,
        DeviceModel::PhonePunchHole,
        DeviceModel::Tablet,
        DeviceModel::Laptop,
        DeviceModel::Monitor,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DeviceModel::Phone => "phone",
            DeviceModel::PhonePunchHole => "phone_punch_hole",
            DeviceModel::Tablet => "tablet",
            DeviceModel::Laptop => "laptop",
            DeviceModel::Monitor => "monitor",
        }
    }

    /// Width over height of the screen, so that a recording of the right shape fills it uncut.
    pub fn screen_aspect(self) -> f64 {
        match self {
            DeviceModel::Phone | DeviceModel::PhonePunchHole => 1206.0 / 2622.0,
            DeviceModel::Tablet => 3.0 / 4.0,
            DeviceModel::Laptop => 16.0 / 10.0,
            DeviceModel::Monitor => 16.0 / 9.0,
        }
    }
}

/// What the screen shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Screen {
    /// A picture or a video of the project. The sound of a video is not played.
    Media {
        /// `0` while it is still to be chosen: the screen is off.
        asset: Id,
        /// The moment of a video that is shown when the clip begins. Before its start, and after its
        /// end, its first and last picture stay.
        #[serde(default, skip_serializing_if = "is_default")]
        from: Ticks,
        #[serde(default = "one", skip_serializing_if = "is_one")]
        speed: f64,
        #[serde(default = "cover", skip_serializing_if = "is_cover")]
        fit: ImageFit,
    },
    /// The node beside the device with this id, which is not drawn itself.
    Node { node: Id },
}

/// A finger on the screen: a tap, or a swipe when it moves. Places are fractions of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Touch {
    /// After the start of the clip.
    pub at: Ticks,
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<[f64; 2]>,
    /// How long the finger is down.
    #[serde(default = "tap", skip_serializing_if = "is_tap")]
    pub duration: Ticks,
}

/// Angles are degrees. At all zeros the device faces the viewer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct Device {
    pub model: DeviceModel,
    /// Drawn as a plain outline without depth, for simple layouts. Turn, tilt, lens, light, shadow
    /// and glare mean nothing then.
    #[serde(skip_serializing_if = "is_default")]
    pub flat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub touches: Vec<Touch>,
    /// The colour of the body.
    #[serde(skip_serializing_if = "is_finish")]
    pub finish: Rgba,
    /// Positive turns the right edge away.
    #[serde(skip_serializing_if = "is_default")]
    pub turn: f64,
    /// Positive leans the top away.
    #[serde(skip_serializing_if = "is_default")]
    pub tilt: f64,
    /// In the plane of the picture, clockwise.
    #[serde(skip_serializing_if = "is_default")]
    pub roll: f64,
    /// 1 fits the device into its box however it is turned.
    #[serde(skip_serializing_if = "is_one")]
    pub zoom: f64,
    /// Degrees of view.
    #[serde(skip_serializing_if = "is_lens")]
    pub lens: f64,
    /// Where the light comes from: 0 is above, 90 from the right.
    #[serde(skip_serializing_if = "is_light")]
    pub light: f64,
    /// Strength of the soft shadow, 0 to 1.
    #[serde(skip_serializing_if = "is_shadow")]
    pub shadow: f64,
    /// Strength of the reflection on the glass, 0 to 1. At 0 the screen has the colours of the
    /// picture.
    #[serde(skip_serializing_if = "is_glare")]
    pub glare: f64,
    /// The part of a picture higher than the screen that is seen: 0 is its top, 1 its bottom.
    #[serde(skip_serializing_if = "is_default")]
    pub scroll: f64,
}

const DEFAULT_LENS: f64 = 30.0;
const DEFAULT_LIGHT: f64 = -35.0;
const DEFAULT_SHADOW: f64 = 0.35;
const DEFAULT_GLARE: f64 = 0.2;
const DEFAULT_FINISH: Rgba = Rgba::new(58, 61, 68, 255);
const TAP: Ticks = Ticks(TICKS_PER_SECOND / 4);

fn cover() -> ImageFit {
    ImageFit::Cover
}
fn is_cover(fit: &ImageFit) -> bool {
    *fit == ImageFit::Cover
}
fn tap() -> Ticks {
    TAP
}
fn is_tap(time: &Ticks) -> bool {
    *time == TAP
}
fn is_finish(color: &Rgba) -> bool {
    *color == DEFAULT_FINISH
}
fn is_lens(v: &f64) -> bool {
    *v == DEFAULT_LENS
}
fn is_light(v: &f64) -> bool {
    *v == DEFAULT_LIGHT
}
fn is_shadow(v: &f64) -> bool {
    *v == DEFAULT_SHADOW
}
fn is_glare(v: &f64) -> bool {
    *v == DEFAULT_GLARE
}

impl Default for Device {
    fn default() -> Device {
        Device {
            model: DeviceModel::default(),
            flat: false,
            screen: None,
            touches: Vec::new(),
            finish: DEFAULT_FINISH,
            turn: 0.0,
            tilt: 0.0,
            roll: 0.0,
            zoom: 1.0,
            lens: DEFAULT_LENS,
            light: DEFAULT_LIGHT,
            shadow: DEFAULT_SHADOW,
            glare: DEFAULT_GLARE,
            scroll: 0.0,
        }
    }
}

impl Device {
    /// The value that keyframes of `property` replace.
    pub(super) fn number(&self, property: NodeProperty) -> Option<f64> {
        Some(match property {
            NodeProperty::DeviceTurn => self.turn,
            NodeProperty::DeviceTilt => self.tilt,
            NodeProperty::DeviceRoll => self.roll,
            NodeProperty::DeviceZoom => self.zoom,
            NodeProperty::DeviceLens => self.lens,
            NodeProperty::DeviceLight => self.light,
            NodeProperty::DeviceShadow => self.shadow,
            NodeProperty::DeviceGlare => self.glare,
            NodeProperty::DeviceScroll => self.scroll,
            _ => return None,
        })
    }

    /// The device as `value` says it is at a moment.
    pub fn now(&self, value: impl Fn(NodeProperty) -> Option<KeyValue>) -> Device {
        let number = |property, own| value(property).and_then(KeyValue::number).unwrap_or(own);
        Device {
            finish: value(NodeProperty::DeviceFinish)
                .and_then(KeyValue::color)
                .unwrap_or(self.finish),
            turn: number(NodeProperty::DeviceTurn, self.turn),
            tilt: number(NodeProperty::DeviceTilt, self.tilt),
            roll: number(NodeProperty::DeviceRoll, self.roll),
            zoom: number(NodeProperty::DeviceZoom, self.zoom),
            lens: number(NodeProperty::DeviceLens, self.lens),
            light: number(NodeProperty::DeviceLight, self.light),
            shadow: number(NodeProperty::DeviceShadow, self.shadow),
            glare: number(NodeProperty::DeviceGlare, self.glare),
            scroll: number(NodeProperty::DeviceScroll, self.scroll),
            screen: self.screen.clone(),
            touches: self.touches.clone(),
            ..*self
        }
    }

    pub fn asset(&self) -> Option<Id> {
        match self.screen {
            Some(Screen::Media { asset, .. }) if asset.0 != 0 => Some(asset),
            _ => None,
        }
    }

    /// The node beside it that is on its screen.
    pub fn shown(&self) -> Option<Id> {
        match self.screen {
            Some(Screen::Node { node }) => Some(node),
            _ => None,
        }
    }

    /// Keeps what is seen at each moment when the clip begins `by` later.
    pub(crate) fn begin_later(&mut self, by: Ticks) {
        if let Some(Screen::Media { from, speed, .. }) = &mut self.screen {
            let skipped = (by.0 as f64 * *speed).round() as i64;
            *from = Ticks(from.0.saturating_add(skipped));
        }
        for touch in &mut self.touches {
            touch.at = Ticks(touch.at.0.saturating_sub(by.0));
        }
    }

    pub(super) fn validate(&self) -> FieldResult {
        use NodeProperty as P;
        P::DeviceTurn.accepts(self.turn, "device.turn")?;
        P::DeviceTilt.accepts(self.tilt, "device.tilt")?;
        P::DeviceRoll.accepts(self.roll, "device.roll")?;
        P::DeviceZoom.accepts(self.zoom, "device.zoom")?;
        P::DeviceLens.accepts(self.lens, "device.lens")?;
        P::DeviceLight.accepts(self.light, "device.light")?;
        P::DeviceShadow.accepts(self.shadow, "device.shadow")?;
        P::DeviceGlare.accepts(self.glare, "device.glare")?;
        P::DeviceScroll.accepts(self.scroll, "device.scroll")?;
        if let Some(Screen::Media { speed, .. }) = &self.screen {
            check(in_range(*speed, SPEED[0], SPEED[1]), "device.speed")?;
        }
        check(self.touches.len() <= MAX_TOUCHES, "device.touches")?;
        let place = |v: f64| in_range(v, -1.0, 2.0);
        let fits = |touch: &Touch| {
            let to = touch.to.is_none_or(|to| to.into_iter().all(place));
            place(touch.x) && place(touch.y) && to && touch.duration > Ticks::ZERO
        };
        check(self.touches.iter().all(fits), "device.touches")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_device_is_saved_as_its_model_only() {
        let json = serde_json::to_string(&Device::default()).unwrap();
        assert_eq!(json, r#"{"model":"phone"}"#);
        let plain: Device = serde_json::from_str("{}").unwrap();
        assert_eq!(plain, Device::default());
        assert!(serde_json::from_str::<Device>(r#"{"brand":"x"}"#).is_err());
    }

    #[test]
    fn every_number_has_a_range() {
        let wrong = |change: fn(&mut Device)| {
            let mut device = Device::default();
            change(&mut device);
            device.validate().err()
        };
        assert_eq!(wrong(|_| ()), None);
        assert_eq!(wrong(|d| d.turn = 3_601.0), Some("device.turn"));
        assert_eq!(wrong(|d| d.lens = 0.0), Some("device.lens"));
        assert_eq!(wrong(|d| d.glare = f64::NAN), Some("device.glare"));
        assert_eq!(wrong(|d| d.scroll = -0.1), Some("device.scroll"));
        let fast = |d: &mut Device| {
            let media = r#"{"type":"media","asset":1,"speed":0}"#;
            d.screen = serde_json::from_str(media).ok();
        };
        assert_eq!(wrong(fast), Some("device.speed"));
    }

    #[test]
    fn a_later_beginning_shows_the_same_moments() {
        let mut device = Device {
            screen: Some(Screen::Media {
                asset: Id(1),
                from: Ticks(100),
                speed: 2.0,
                fit: ImageFit::Cover,
            }),
            ..Device::default()
        };
        device.touches = vec![Touch {
            at: Ticks(500),
            x: 0.5,
            y: 0.5,
            to: None,
            duration: Ticks(10),
        }];
        let before = device.clone();
        device.begin_later(Ticks(300));
        let Some(Screen::Media { from, .. }) = device.screen else {
            unreachable!("a video");
        };
        assert_eq!((from, device.touches[0].at), (Ticks(700), Ticks(200)));
        device.begin_later(Ticks(-300));
        assert_eq!(device, before);
    }
}
