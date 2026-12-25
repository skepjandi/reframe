//! Moments of the video that make a good picture: sharp, neither dark nor grey, and with a calm part
//! where a title can stand. With the model for faces, people in them have their eyes open.

use std::path::PathBuf;
use std::sync::Arc;

use reframe_ai::quality::QualityMeter;
use reframe_core::caption::Captions;
use reframe_core::{ClipKind, Project, TICKS_PER_SECOND, Ticks};
use reframe_frame::Frame;
use reframe_media::CancelToken;
use reframe_neural::faces::{Face, Faces, OPEN};
use reframe_render::{CutoutResolver, Quality, RenderOptions, Renderer};
use serde::Serialize;
use serde_json::{Value, json};

use crate::error::{AppError, Result};
use crate::events::{Event, EventSink};

/// Pictures that are looked at.
const LOOKS: i64 = 72;
/// So many are offered.
const OFFERED: usize = 6;
/// The longer side of the pictures that are judged. Smaller ones hide blur.
const SIDE: f64 = 256.0;
/// And of those in which faces are looked for: how well that works was measured at this size.
const FACE_SIDE: f64 = 854.0;
/// A blink is over after a third of a second, so the moments beside a good one are tried as well.
const BESIDE: [i64; 3] = [0, 2 * TICKS_PER_SECOND / 5, -2 * TICKS_PER_SECOND / 5];

/// Where a title has room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Room {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Moment {
    pub at: Ticks,
    pub room: Room,
    /// From 0 to 1. Only for the order.
    pub worth: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judged {
    pub room: Room,
    pub worth: f64,
}

/// The video without titles, stickers and captions: words in a thumbnail are its own.
pub fn without_words(project: &Project) -> Project {
    let mut shown = project.clone();
    shown.captions = Captions::default();
    for track in &mut shown.timeline.overlay {
        track.clips.retain(|clip| {
            !matches!(
                clip.kind,
                ClipKind::Text(_) | ClipKind::Graphic(_) | ClipKind::Sticker { .. }
            )
        });
    }
    shown
}

/// Every so many pixels of a picture, as many as judging needs.
pub fn small(frame: &Frame) -> Frame {
    let step = (f64::from(frame.width().max(frame.height())) / SIDE)
        .ceil()
        .max(1.0) as u32;
    let (width, height) = (frame.width() / step, frame.height() / step);
    let mut out = match Frame::filled(width.max(1), height.max(1), [0, 0, 0, 255]) {
        Ok(out) => out,
        Err(_) => return frame.clone(),
    };
    for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
        // The mean of the block, or blur and noise would look the same.
        let mut sum = [0_u32; 4];
        for (dx, dy) in (0..step).flat_map(|dy| (0..step).map(move |dx| (dx, dy))) {
            let pixel = frame
                .pixel(x * step + dx, y * step + dy)
                .unwrap_or_default();
            (0..4).for_each(|i| sum[i] += u32::from(pixel[i]));
        }
        out.set_pixel(x, y, sum.map(|v| (v / (step * step)) as u8));
    }
    out
}

/// How much is going on in a part of the picture, as the spread of its brightness, 0 to 1.
fn busy(frame: &Frame, [left, top, right, bottom]: [f64; 4]) -> f64 {
    let span = |from: f64, to: f64, whole: u32| {
        let at = |share: f64| (share * f64::from(whole)) as u32;
        at(from)..at(to).max(at(from) + 1).min(whole)
    };
    let (mut sum, mut squares, mut count) = (0.0, 0.0, 0.0);
    for y in span(top, bottom, frame.height()) {
        for x in span(left, right, frame.width()) {
            let [r, g, b, _] = frame.pixel(x, y).unwrap_or_default().map(f64::from);
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum += light;
            squares += light * light;
            count += 1.0;
        }
    }
    let mean = sum / count;
    ((squares / count - mean * mean).max(0.0).sqrt() / 128.0).min(1.0)
}

fn colourful(frame: &Frame) -> f64 {
    let pixels = frame.data().as_chunks::<4>().0;
    let one = |p: &[u8; 4]| {
        let (most, least) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        f64::from(most - least) / 255.0
    };
    pixels.iter().map(one).sum::<f64>() / pixels.len().max(1) as f64
}

/// What a picture is worth in a still of this shape (its width as a share of its height), and where
/// there is room. `None` for one that is black, very dark or blurred.
pub fn judge(frame: &Frame, shape: f64) -> Option<Judged> {
    let quality = QualityMeter::new().measure(frame);
    if quality.is_black() || quality.is_dark() || quality.is_blurred() {
        return None;
    }
    // Beside something in a wide picture, above or below it in a high one.
    let sides: &[(Room, [f64; 4])] = if shape > 1.2 {
        &[
            (Room::Left, [0.0, 0.2, 0.45, 0.8]),
            (Room::Right, [0.55, 0.2, 1.0, 0.8]),
        ]
    } else {
        &[
            (Room::Top, [0.05, 0.05, 0.95, 0.35]),
            (Room::Bottom, [0.05, 0.65, 0.95, 0.95]),
        ]
    };
    let busy = sides.iter().map(|(room, part)| (*room, busy(frame, *part)));
    let (room, busy) = busy.min_by(|a, b| a.1.total_cmp(&b.1))?;
    let share = |value: f32, enough: f64| (f64::from(value) / enough).min(1.0);
    let worth = 0.35 * share(quality.detail, 0.3)
        + 0.2 * share(quality.contrast, 60.0)
        + 0.2 * (colourful(frame) / 0.3).min(1.0)
        + 0.25 * (1.0 - busy);
    Some(Judged { room, worth })
}

/// The faces in a picture. Those that are small in all of it are found in one of three squares: the
/// finder wants a face to be a tenth of what it is shown.
fn faces_in(faces: &Faces, picture: &Frame) -> Result<Vec<Face>> {
    let find = |picture: &Frame| {
        let found = faces.find(picture);
        found.map_err(|error| AppError::state(error.to_string()))
    };
    let whole = find(picture)?;
    if !whole.is_empty() {
        return Ok(whole);
    }
    let (width, height) = (picture.width(), picture.height());
    let side = width.min(height);
    let rest = width.max(height) - side;
    for along in [rest / 2, 0, rest] {
        let (x, y) = if width > height {
            (along, 0)
        } else {
            (0, along)
        };
        let found = find(&square(picture, x, y, side)?)?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

fn square(picture: &Frame, x: u32, y: u32, side: u32) -> Result<Frame> {
    let (side, x) = (side as usize * 4, x as usize * 4);
    let rows = picture.data().chunks_exact(picture.width() as usize * 4);
    let rows = rows.skip(y as usize).take(side / 4);
    let data = rows.flat_map(|row| &row[x..x + side]).copied().collect();
    let side = (side / 4) as u32;
    Frame::from_rgba(side, side, data).map_err(|error| AppError::state(error.to_string()))
}

/// Whether nobody who matters in the picture has their eyes closed. Faces less than half as wide as the
/// largest one are those of people in the background. Somebody who is turned away does not matter beside
/// somebody who is not. True when nobody is found.
fn awake(faces: &[Face]) -> bool {
    let largest = faces.iter().map(|face| face.width).fold(0.0, f32::max);
    let near = faces.iter().filter(|face| face.width * 2.0 >= largest);
    let mut read = near.filter_map(|face| face.open).peekable();
    faces.is_empty() || read.peek().is_some() && read.all(|open| open >= OPEN)
}

/// The best ones that are not next to each other, in the order of the video. `look` has the last word on
/// each, and may move it a little.
fn choose(
    mut all: Vec<Moment>,
    duration: Ticks,
    look: &mut dyn FnMut(Moment) -> Result<Option<Moment>>,
) -> Result<Vec<Moment>> {
    all.sort_by(|a, b| b.worth.total_cmp(&a.worth));
    let apart = (duration.0 / (2 * OFFERED as i64)).min(10 * TICKS_PER_SECOND);
    let mut chosen: Vec<Moment> = Vec::new();
    for moment in all {
        let far = |other: &Moment| (other.at.0 - moment.at.0).abs() >= apart;
        if chosen.len() < OFFERED && chosen.iter().all(far) {
            // Moved a little, it may be next to another one.
            let looked = look(moment)?;
            chosen.extend(looked.filter(|moment| {
                let far = |other: &Moment| (other.at.0 - moment.at.0).abs() >= apart;
                chosen.iter().all(far)
            }));
        }
    }
    chosen.sort_by_key(|moment| moment.at);
    Ok(chosen)
}

fn search(
    project: &Project,
    root: PathBuf,
    cutout: Option<Arc<dyn CutoutResolver>>,
    faces: Option<PathBuf>,
    cancel: &CancelToken,
) -> Result<Vec<Moment>> {
    let faces = faces.map(Faces::load).transpose();
    let faces = faces.map_err(|error| AppError::state(error.to_string()))?;
    let canvas = &project.canvas;
    let (width, height) = (f64::from(canvas.width), f64::from(canvas.height));
    let scale = |side: f64| {
        let least = reframe_render::options::MIN_PREVIEW_SCALE;
        (side / width.max(height)).clamp(least, 1.0)
    };
    let options = RenderOptions {
        preview_scale: scale(SIDE),
        use_proxies: true,
        ..RenderOptions::default()
    };
    let renderer = match cutout {
        Some(cutout) => Renderer::with_cutout_resolver(root, options, cutout),
        None => Renderer::new(root, options),
    }?;
    let (duration, frame) = (project.duration(), canvas.frame_rate.ticks_per_frame().0);
    let looks = LOOKS.min(duration.0 / frame).max(1);
    let mut found = Vec::new();
    for n in 0..looks {
        stop_if(cancel)?;
        let at = Ticks((duration.0 * (2 * n + 1) / (2 * looks)) / frame * frame);
        let picture = renderer.render_frame(project, at)?;
        if let Some(Judged { room, worth }) = judge(&picture, width / height) {
            found.push(Moment { at, room, worth });
        }
    }
    let Some(faces) = faces else {
        return choose(found, duration, &mut |moment| Ok(Some(moment)));
    };
    let large = Quality {
        scale: scale(FACE_SIDE),
        use_proxies: true,
    };
    choose(found, duration, &mut |moment| {
        for beside in BESIDE {
            stop_if(cancel)?;
            let at = Ticks((moment.at.0 + beside) / frame * frame);
            if at.0 < 0 || at >= duration {
                continue;
            }
            let picture = renderer.render_frame_with(project, at, large)?;
            if !awake(&faces_in(&faces, &picture)?) {
                continue;
            }
            if beside == 0 {
                return Ok(Some(moment));
            }
            if let Some(Judged { room, worth }) = judge(&small(&picture), width / height) {
                return Ok(Some(Moment { at, room, worth }));
            }
        }
        Ok(None)
    })
}

fn stop_if(cancel: &CancelToken) -> Result<()> {
    match cancel.is_cancelled() {
        true => Err(AppError::Media(reframe_media::MediaError::Cancelled)),
        false => Ok(()),
    }
}

#[derive(Default)]
pub struct MomentJob {
    running: Option<(u64, CancelToken)>,
    last: Option<std::result::Result<Vec<Moment>, String>>,
    /// Whether it looks for open eyes.
    eyes: bool,
}

impl Drop for MomentJob {
    fn drop(&mut self) {
        if let Some((_, cancel)) = &self.running {
            cancel.cancel();
        }
    }
}

impl MomentJob {
    pub fn start(
        id: u64,
        project: Project,
        root: PathBuf,
        cutout: Option<Arc<dyn CutoutResolver>>,
        faces: Option<PathBuf>,
        sink: EventSink,
    ) -> Result<MomentJob> {
        let eyes = faces.is_some();
        let cancel = CancelToken::new();
        let stop = cancel.clone();
        let run = move || {
            let found = search(&project, root, cutout, faces, &stop);
            let result = found.map_err(|error| match error.is_cancelled() {
                true => String::new(),
                false => error.to_string(),
            });
            sink.send(Event::MomentsFound { id, result });
        };
        let thread = std::thread::Builder::new().name("reframe-moments".into());
        thread
            .spawn(run)
            .map_err(|error| AppError::io("looking for moments", error))?;
        Ok(MomentJob {
            running: Some((id, cancel)),
            last: None,
            eyes,
        })
    }

    /// Whether this was the search that runs.
    pub fn finish(&mut self, id: u64, found: std::result::Result<Vec<Moment>, String>) -> bool {
        let known = self.running.as_ref().is_some_and(|(known, _)| *known == id);
        if known {
            self.running = None;
            self.last = Some(found);
        }
        known
    }

    pub fn json(&self) -> Value {
        match (&self.running, &self.last) {
            (Some(_), _) => json!({ "state": "running" }),
            (None, None) => json!({ "state": "idle" }),
            (None, Some(Err(error))) => json!({ "state": "failed", "error": error }),
            (None, Some(Ok(moments))) => {
                json!({ "state": "finished", "moments": moments, "eyes": self.eyes })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fine lines on one side, one colour on the other.
    fn half(busy_left: bool) -> Frame {
        let mut frame = Frame::filled(256, 144, [40, 90, 200, 255]).unwrap();
        for (x, y) in (0..144).flat_map(|y| (0..128).map(move |x| (x, y))) {
            if (x + y) % 2 == 0 {
                frame.set_pixel(if busy_left { x } else { 255 - x }, y, [240, 200, 60, 255]);
            }
        }
        frame
    }

    #[test]
    fn a_title_goes_where_nothing_is() {
        assert_eq!(judge(&half(true), 1.78).unwrap().room, Room::Right);
        assert_eq!(judge(&half(false), 1.78).unwrap().room, Room::Left);
    }

    #[test]
    fn black_and_blurred_pictures_are_not_offered() {
        let black = Frame::filled(256, 144, [3, 3, 3, 255]).unwrap();
        assert_eq!(judge(&black, 1.78), None);
        let mut soft = Frame::filled(256, 144, [0, 0, 0, 255]).unwrap();
        for (x, y) in (0..144).flat_map(|y| (0..256).map(move |x| (x, y))) {
            soft.set_pixel(x, y, [x as u8, x as u8, x as u8, 255]);
        }
        assert_eq!(judge(&soft, 1.78), None);
    }

    #[test]
    fn the_best_are_chosen_and_never_two_of_the_same_moment() {
        let second = TICKS_PER_SECOND;
        let moment = |at: i64, worth: f64| Moment {
            at: Ticks(at * second),
            room: Room::Left,
            worth,
        };
        let all: Vec<Moment> = (0..60)
            .map(|n| moment(n, f64::from(n as i32 % 7) / 7.0))
            .collect();
        let long = Ticks(60 * second);
        let chosen = choose(all.clone(), long, &mut |moment| Ok(Some(moment))).unwrap();
        assert_eq!(chosen.len(), OFFERED);
        let apart = |pair: &[Moment]| pair[1].at.0 - pair[0].at.0 >= 5 * second;
        assert!(chosen.windows(2).all(apart), "{chosen:?}");
        // The next best ones take the place of those that somebody blinks in.
        let blinks = |moment: &Moment| moment.at.0 / second % 7 == 6;
        let mut look = |moment: Moment| Ok((!blinks(&moment)).then_some(moment));
        let awake = choose(all, long, &mut look).unwrap();
        assert_eq!(awake.len(), OFFERED);
        assert!(!awake.iter().any(blinks), "{awake:?}");
        // Two that are moved to the same place are offered once.
        let near = vec![moment(1, 0.5), moment(2, 0.4)];
        let mut meet = |moment: Moment| {
            Ok(Some(Moment {
                at: Ticks(second),
                ..moment
            }))
        };
        assert_eq!(choose(near, Ticks(4 * second), &mut meet).unwrap().len(), 1);
    }

    #[test]
    fn a_square_is_cut_where_it_says() {
        let mut frame = Frame::filled(7, 4, [1, 2, 3, 255]).unwrap();
        frame.set_pixel(3, 0, [9, 9, 9, 255]);
        frame.set_pixel(6, 3, [7, 7, 7, 255]);
        let cut = square(&frame, 3, 0, 4).unwrap();
        assert_eq!((cut.width(), cut.height()), (4, 4));
        assert_eq!(cut.pixel(0, 0), Some([9, 9, 9, 255]));
        assert_eq!(cut.pixel(3, 3), Some([7, 7, 7, 255]));
        let high = Frame::filled(4, 7, [1, 2, 3, 255]).unwrap();
        assert_eq!(square(&high, 0, 3, 4).unwrap().data().len(), 64);
    }

    #[test]
    fn closed_eyes_count_when_they_are_of_somebody_near() {
        let face = |width: f32, open: Option<f32>| Face {
            x: 0.0,
            y: 0.0,
            width,
            height: width,
            sure: 0.9,
            open,
        };
        assert!(awake(&[]));
        assert!(awake(&[face(200.0, Some(0.3)), face(60.0, Some(0.02))]));
        assert!(!awake(&[face(200.0, Some(0.3)), face(150.0, Some(0.02))]));
        assert!(!awake(&[face(200.0, None)]));
        assert!(awake(&[face(200.0, Some(0.3)), face(190.0, None)]));
    }

    #[test]
    fn a_large_picture_is_judged_like_a_small_one() {
        let large = Frame::filled(1000, 500, [90, 10, 10, 255]).unwrap();
        let shown = small(&large);
        assert_eq!((shown.width(), shown.height()), (250, 125));
        assert_eq!(shown.pixel(249, 124), Some([90, 10, 10, 255]));
    }
}
