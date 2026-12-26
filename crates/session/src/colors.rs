//! Taking a colour from the picture, and the colours that a project uses.

use std::collections::HashMap;
use std::time::Duration;

use reframe_core::Rgba;
use serde_json::{Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::preview::Published;
use crate::state::EditorState;

/// The most points on each side of the one in the middle.
const MAX_REACH: usize = 10;
/// The most colours that are offered.
const MAX_USED: usize = 24;

/// Counts every colour in a part of the project file. One of the brand kit is offered with the kit.
fn count(value: &Value, seen: &mut HashMap<Rgba, (usize, usize)>) {
    match value {
        Value::String(text) if text.len() == 9 && text.starts_with('#') => {
            if let Ok(color) = text.parse::<Rgba>() {
                let first = seen.len();
                seen.entry(color).or_insert((0, first)).0 += 1;
            }
        }
        Value::Array(all) => all.iter().for_each(|value| count(value, seen)),
        Value::Object(all) => all.values().for_each(|value| count(value, seen)),
        _ => {}
    }
}

impl EditorState {
    /// The picture in the player, the newest one if it comes soon.
    fn shown_picture(&self, wait: Duration) -> Result<Published> {
        let preview = self.preview();
        let newest = match wait.is_zero() {
            true => None,
            false => preview.wait_for(preview.latest_generation(), wait),
        };
        newest
            .or_else(|| preview.latest())
            .ok_or_else(|| AppError::state("there is no picture to pick a colour from"))
    }

    /// The colours around a place in a picture that may be a part of the canvas only. `None` is outside.
    fn colors_in(&self, picture: &Published, x: f64, y: f64, reach: usize) -> Vec<Option<Rgba>> {
        let Ok(frame) = &picture.frame else {
            return Vec::new();
        };
        let size = [frame.width(), frame.height()];
        let at = match &picture.window {
            Some(window) => {
                // Only a still is shown in part.
                let project = self.project();
                let still = self.clip_of_open_still();
                let [w, h] = still.map_or([0; 2], |clip| project.size_around(clip));
                [
                    (x * f64::from(w) - window.x) * window.scale,
                    (y * f64::from(h) - window.y) * window.scale,
                ]
            }
            None => [x * f64::from(size[0]), y * f64::from(size[1])],
        };
        // The right and lower edge belong to the last pixel.
        let at = [0, 1].map(|i| {
            let last = f64::from(size[i]) - 1.0;
            match picture.window {
                Some(_) => at[i].floor(),
                None => at[i].floor().clamp(0.0, last),
            }
        });
        let reach = reach as i64;
        let around = -reach..=reach;
        let places = around
            .clone()
            .flat_map(|down| around.clone().map(move |right| [right, down]));
        let color = |by: [i64; 2]| {
            let [x, y] = [0, 1].map(|i| u32::try_from(at[i] as i64 + by[i]).ok());
            let [r, g, b, _] = frame.pixel(x?, y?)?;
            Some(Rgba::new(r, g, b, 255))
        };
        places.map(color).collect()
    }

    /// The colour of the picture in the player at `x`, `y` (0..1 across and down). Ends the pick.
    pub fn pick_color(&mut self, x: f64, y: f64) -> Result<Outcome> {
        let picture = self.shown_picture(Duration::from_secs(2));
        self.show_unkeyed(None);
        let color = self.colors_in(&picture?, x, y, 0).into_iter().next();
        let color = color
            .flatten()
            .ok_or_else(|| AppError::state("there is no picture to pick a colour from"))?;
        Ok(Outcome::data(json!({ "color": color.to_string() })))
    }

    /// The colours around a place, row by row, for a magnifier. Changes nothing.
    pub fn colors_around(&self, x: f64, y: f64, reach: usize) -> Result<Outcome> {
        let picture = self.shown_picture(Duration::ZERO)?;
        let colors = self.colors_in(&picture, x, y, reach.min(MAX_REACH));
        let colors = colors
            .into_iter()
            .map(|color| color.map(|color| color.to_string()));
        Ok(Outcome::data(
            json!({ "colors": colors.collect::<Vec<_>>() }),
        ))
    }

    /// The colours that the project uses, the most used first, without those of its brand kit.
    pub fn used_colors(&self) -> Outcome {
        let project = self.project();
        let mut seen = HashMap::new();
        let parts = [
            serde_json::to_value(&project.timeline),
            serde_json::to_value(&project.stills),
            serde_json::to_value(&project.captions),
        ];
        for part in parts.iter().flatten() {
            count(part, &mut seen);
        }
        let mut colors: Vec<(Rgba, (usize, usize))> = seen.into_iter().collect();
        colors.sort_by_key(|(_, (times, first))| (std::cmp::Reverse(*times), *first));
        let colors = colors
            .iter()
            .take(MAX_USED)
            .map(|(color, _)| color.to_string());
        Outcome::data(json!({ "colors": colors.collect::<Vec<_>>() }))
    }
}
