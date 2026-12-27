//! The pictures that go to a model and those that come back: made to fit what it takes, shown to the user as
//! they are sent, and put back so that only what was asked for has changed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use reframe_agent::generate::{Canvas, ENLARGED, Order, Picture, Pictures, Task};
use reframe_core::{How, Ticks};
use reframe_frame::Frame;
use reframe_generate::picture;
use reframe_media::{ImageSource, encode_png, resized};
use reframe_neural::models::ModelStore;
use reframe_session::models::cutout_resolver;
use reframe_session::remake::{Landing, Material, Source, cut};
use tempfile::TempDir;

use super::works::{Pictured, Plan, Work, Works};
use super::{Outcome, now};

/// The longest side of a picture that only shows what something looks like.
const LIKE: u32 = 1_024;
/// Fainter than this is nothing: services leave such traces.
const FAINT: u8 = 16;
/// Proportions that count as the same.
const SAME: f64 = 0.03;
/// How different the proportions of an answer may be.
const BENT: f64 = 0.04;

/// Everything is there, and nothing has left the device.
pub(crate) struct Ready {
    pub plan: Plan,
    pub finish: Finish,
    /// The files of all pictures that leave, as they are sent. They are gone when this is.
    pub sent: Vec<PathBuf>,
    _folder: Option<TempDir>,
}

/// What is done with the answer.
pub(crate) struct Finish {
    task: Task,
    /// The exact size of a new picture.
    size: Option<[u32; 2]>,
    /// Whether what is around a thing still has to be cut away.
    closed: bool,
    /// It has to be looked at and may be changed, and is not just taken as it is.
    works: bool,
    material: Option<Material>,
    /// Where on the way the picture was: the size of all, and left, top, width and height in it.
    placed: Option<([u32; 2], [u32; 4])>,
    /// What the answers are made from, and the number they share.
    source: Option<Source>,
    group: u64,
    pub landing: Landing,
}

fn say(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn open(file: &Path) -> Outcome<Frame> {
    let source = ImageSource::open(file).map_err(say)?;
    Ok(Frame::clone(source.frame_at(Ticks::ZERO)))
}

fn size_of(frame: &Frame) -> [u32; 2] {
    [frame.width(), frame.height()]
}

fn scaled(side: u32, by: f64) -> u32 {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let side = (f64::from(side) * by).round() as u32;
    side.max(1)
}

/// Where a picture of `size` lies in the middle of `room`, as large as it can be.
fn middle(size: [u32; 2], room: [u32; 2]) -> [u32; 4] {
    let by = [0, 1].map(|i| f64::from(room[i]) / f64::from(size[i]));
    if (by[0] / by[1] - 1.0).abs() <= SAME {
        // Bent by less than anybody sees, and bent back afterwards.
        return [0, 0, room[0], room[1]];
    }
    let by = by[0].min(by[1]);
    let [w, h] = [0, 1].map(|i| scaled(size[i], by).min(room[i]));
    [(room[0] - w) / 2, (room[1] - h) / 2, w, h]
}

/// The picture in the middle of a larger one, whose edges go on what is at the edge.
fn laid(frame: &Frame, [w, h]: [u32; 2], [x, y, iw, ih]: [u32; 4]) -> Outcome<Frame> {
    let inner = resized(frame, iw, ih).map_err(say)?;
    let source = inner.data().as_chunks::<4>().0;
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for line in 0..h {
        let line = line.saturating_sub(y).min(ih - 1) as usize * iw as usize;
        let line = &source[line..][..iw as usize];
        for at in 0..w {
            data.extend(line[at.saturating_sub(x).min(iw - 1) as usize]);
        }
    }
    Frame::from_rgba(w, h, data).map_err(say)
}

/// The same for a mask. What is around it stays, and there is nothing between open and closed.
fn laid_mask(
    mask: &Frame,
    [w, h]: [u32; 2],
    [x, y, iw, ih]: [u32; 4],
    open: [u8; 4],
) -> Outcome<Frame> {
    let source = mask.data().as_chunks::<4>().0;
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    for line in 0..h {
        for at in 0..w {
            let inside = (x..x + iw).contains(&at) && (y..y + ih).contains(&line);
            let new = inside && {
                let from = |at: u32, side: u32, own: u32| {
                    let at = u64::from(at) * u64::from(own) / u64::from(side);
                    at as usize
                };
                let row = from(line - y, ih, mask.height()) * mask.width() as usize;
                source[row + from(at - x, iw, mask.width())][0] > 127
            };
            data.extend(if new { open } else { [0, 0, 0, 255] });
        }
    }
    Frame::from_rgba(w, h, data).map_err(say)
}

/// A picture that only shows what something looks like.
fn smaller(like: &Frame) -> Outcome<Frame> {
    let longest = like.width().max(like.height());
    let by = (f64::from(LIKE) / f64::from(longest)).min(1.0);
    resized(like, scaled(like.width(), by), scaled(like.height(), by)).map_err(say)
}

fn plain(frame: &Frame) -> Outcome<picture::Picture> {
    let [w, h] = size_of(frame).map(|side| side as usize);
    picture::Picture::from_rgba(w, h, frame.data()).map_err(say)
}

/// For the model on this device: the order with its pictures.
fn painted(
    mut order: picture::Order,
    source: Option<Source>,
    finish: &mut Finish,
) -> Outcome<picture::Order> {
    let Some(source) = source else {
        return Ok(order);
    };
    let material = source.read().map_err(say)?;
    if material.picture.is_some() {
        let side = |side: usize| u32::try_from(side).unwrap_or_default();
        let room = [side(order.width), side(order.height)];
        let (own, mask) = finish.lay(&material, room, [255; 4])?;
        match mask {
            Some(mask) => {
                let new = mask.data().as_chunks::<4>().0.iter().map(|px| px[0]);
                order.gap = Some(picture::Gap {
                    picture: plain(&own)?,
                    mask: new.collect(),
                });
            }
            None => order.references.push(plain(&own)?),
        }
    }
    for like in &material.references {
        order.references.push(plain(&smaller(like)?)?);
    }
    order.check().map_err(say)?;
    finish.material = Some(material);
    Ok(order)
}

/// Whether most of what is at the edge can be seen through. A file can say that it has holes and have none.
fn is_open(frame: &Frame) -> bool {
    let (w, h) = (frame.width(), frame.height());
    let across = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]);
    let down = (0..h).flat_map(|y| [(0, y), (w - 1, y)]);
    let faint = |at: &(u32, u32)| frame.pixel(at.0, at.1).is_some_and(|px| px[3] < FAINT);
    let open = across.chain(down).filter(faint).count();
    open * 2 > 2 * (w + h) as usize
}

/// Without the empty room around a thing.
fn trimmed(frame: &Frame) -> Outcome<Frame> {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let (mut from, mut to) = ([w, h], [0, 0]);
    for (at, px) in frame.data().as_chunks::<4>().0.iter().enumerate() {
        if px[3] >= FAINT {
            let at = [at % w, at / w];
            for i in 0..2 {
                from[i] = from[i].min(at[i]);
                to[i] = to[i].max(at[i] + 1);
            }
        }
    }
    if to[0] <= from[0] || to[1] <= from[1] {
        return Err("there is nothing in the picture".to_owned());
    }
    let from = from.map(|v| v.saturating_sub(2));
    let to = [(to[0] + 2).min(w), (to[1] + 2).min(h)];
    let part = [from[0], from[1], to[0] - from[0], to[1] - from[1]];
    cut(frame, part.map(|v| v as u32)).map_err(say)
}

/// Exactly this size, without what does not fit.
fn covering(frame: &Frame, size: [u32; 2]) -> Outcome<Frame> {
    let [x, y, w, h] = middle(size, size_of(frame));
    let part = cut(frame, [x, y, w, h]).map_err(say)?;
    resized(&part, size[0], size[1]).map_err(say)
}

impl Works {
    /// A number that all answers to one wish share.
    fn group(&self) -> u64 {
        now() * 1_000 + self.tries.fetch_add(1, Ordering::Relaxed) % 1_000
    }

    /// Reads the pictures that go along and makes files of what is sent. It takes a moment.
    pub fn prepare(&self, work: Work) -> Outcome<Ready> {
        let Work { plan, size, source } = work;
        let task = plan.task();
        let mut finish = Finish {
            task,
            size,
            closed: task == Task::Cutout,
            works: size.is_some() || task != Task::New,
            material: None,
            placed: None,
            source: source.clone(),
            group: self.group(),
            landing: source
                .as_ref()
                .map_or(Landing::Media, |own| own.landing.clone()),
        };
        match plan {
            Plan::Order(order) => self.send(order, source, finish),
            Plan::Paint {
                order,
                outline,
                asked,
                task,
            } => {
                let order = painted(order, source, &mut finish)?;
                Ok(Ready {
                    plan: Plan::Paint {
                        order,
                        outline,
                        asked,
                        task,
                    },
                    finish,
                    sent: Vec::new(),
                    _folder: None,
                })
            }
            plan @ Plan::Speak { .. } => Ok(Ready {
                plan,
                finish,
                sent: Vec::new(),
                _folder: None,
            }),
        }
    }

    /// For a service: what is sent are files, which the user sees before.
    fn send(&self, order: Order, source: Option<Source>, mut finish: Finish) -> Outcome<Ready> {
        finish.closed &= !order.is_see_through();
        if order.sent() == 0 {
            return Ok(Ready {
                plan: Plan::Order(order),
                finish,
                sent: Vec::new(),
                _folder: None,
            });
        }
        let source = source.ok_or("there is no picture")?;
        let material = source.read().map_err(say)?;
        let folder = tempfile::Builder::new()
            .prefix("sent-")
            .tempdir_in(self.waiting_room()?);
        let folder = folder.map_err(say)?;
        let mut sent = Vec::new();
        let mut write = |frame: &Frame| -> Outcome<Picture> {
            let png = encode_png(frame).map_err(say)?;
            let file = folder.path().join(format!("{}.png", sent.len() + 1));
            fs::write(&file, &png).map_err(say)?;
            sent.push(file);
            Ok(Picture { png })
        };
        let mut pictures = Pictures::default();
        if material.picture.is_some() {
            let Canvas { width, height, .. } = order.canvas().ok_or("the size is not known")?;
            let open = match order.wants_open_mask() {
                true => [0; 4],
                false => [255; 4],
            };
            let (own, mask) = finish.lay(&material, [width, height], open)?;
            pictures.base = Some(write(&own)?);
            pictures.mask = mask.map(|mask| write(&mask)).transpose()?;
        }
        for like in &material.references {
            pictures.references.push(write(&smaller(like)?)?);
        }
        finish.material = Some(material);
        Ok(Ready {
            plan: Plan::Order(order.with(pictures)),
            finish,
            sent,
            _folder: Some(folder),
        })
    }

    /// Looks at what came back and makes of it what was asked for. When that fails, the files stay where
    /// they are.
    pub fn finish(
        &self,
        finish: &Finish,
        raw: &[PathBuf],
    ) -> Outcome<(Pictured, Option<&'static str>)> {
        if !finish.works {
            return Ok((
                raw.iter().map(|file| (file.clone(), [0; 2])).collect(),
                None,
            ));
        }
        let mut note = None;
        let mut done = Vec::new();
        for file in raw {
            let answer = open(file).and_then(|answer| finish.placed_back(answer));
            let made = answer.and_then(|answer| match finish.task {
                Task::Cutout => {
                    if finish.closed || !is_open(&answer) {
                        note = Some(match finish.closed {
                            true => "what was around it was cut away on this device",
                            false => "it did not come see-through, so what was around it was cut away on this device",
                        });
                        return trimmed(&self.cut_out(answer)?);
                    }
                    trimmed(&answer)
                }
                Task::New => match finish.size {
                    Some(size) => covering(&answer, size),
                    None => Ok(answer),
                },
                _ => Ok(answer),
            });
            let kept = made.and_then(|frame| {
                let png = encode_png(&frame).map_err(say)?;
                let file = self.keep(reframe_agent::generate::Kind::Picture, &png)?;
                Ok((file, size_of(&frame)))
            });
            match kept {
                Ok(kept) => done.push(kept),
                Err(error) => {
                    for (file, _) in done {
                        let _ = fs::remove_file(file);
                    }
                    return Err(format!("{error}. The file is {}", file.display()));
                }
            }
        }
        for file in raw {
            let _ = fs::remove_file(file);
        }
        Ok((done, note))
    }

    /// Only the thing, by the model on this device.
    fn cut_out(&self, mut frame: Frame) -> Outcome<Frame> {
        let store: &ModelStore = self.store.as_ref().ok_or(NOT_OPEN)?;
        if !self.has_cutout() {
            return Err(NOT_OPEN.to_owned());
        }
        let cutout = cutout_resolver(store, false).map_err(say)?;
        let alpha = cutout.matte(0, &frame).map_err(say)?;
        let pixels = frame.data_mut().as_chunks_mut::<4>().0.iter_mut();
        for (px, cover) in pixels.zip(alpha.data()) {
            px[3] = (u16::from(px[3]) * u16::from(*cover) / 255) as u8;
        }
        Ok(frame)
    }
}

const NOT_OPEN: &str =
    "it did not come see-through, and the model that cuts things out is not on this device";

impl Finish {
    /// The picture and its mask as large as a model takes them. Remembers where they lie.
    fn lay(
        &mut self,
        material: &Material,
        room: [u32; 2],
        open: [u8; 4],
    ) -> Outcome<(Frame, Option<Frame>)> {
        let own = material.picture.as_ref().ok_or("there is no picture")?;
        let place = middle(size_of(own), room);
        self.placed = Some((room, place));
        let mask = material.mask.as_ref();
        let mask = mask.map(|mask| laid_mask(mask, room, place, open));
        Ok((laid(own, room, place)?, mask.transpose()?))
    }

    /// Out of the room it had on the way, and into the picture it belongs to.
    fn placed_back(&self, answer: Frame) -> Outcome<Frame> {
        let (Some(material), Some((room, place))) = (&self.material, self.placed) else {
            return Ok(answer);
        };
        let own = size_of(&answer).map(f64::from);
        let by = [0, 1].map(|i| own[i] / f64::from(room[i]));
        if (by[0] / by[1] - 1.0).abs() > BENT {
            return Err("what came back has another shape than the picture".to_owned());
        }
        let [x, y] = [0, 1].map(|i| (f64::from(place[i]) * by[i]).round() as u32);
        let [w, h] = [0, 1].map(|i| {
            let most = size_of(&answer)[i] - [x, y][i];
            scaled(place[i + 2], by[i]).min(most)
        });
        let inner = cut(&answer, [x, y, w, h]).map_err(say)?;
        let done = match (self.task, &material.picture) {
            (Task::Enlarge, _) => material.enlarged(&inner, ENLARGED),
            (Task::Split, Some(own)) => {
                return resized(&inner, own.width(), own.height()).map_err(say);
            }
            _ => material.put_back(&inner),
        };
        done.map_err(say)
    }

    /// What else is needed to ask for the same again. A picture that is only made from words in a shape needs
    /// nothing more, and older versions can read it.
    pub fn how(
        &self,
        task: Task,
        files: &[(PathBuf, [u32; 2])],
        seed: Option<u64>,
    ) -> Option<Box<How>> {
        let source = self.source.as_ref()?;
        let plain = self.landing == Landing::Media && source.from.is_empty() && !self.works;
        if plain {
            return None;
        }
        let size = files.first().map_or([0; 2], |(_, size)| *size);
        let mut how = source.how(task.id(), size, self.group);
        how.seed = seed;
        Some(Box::new(how))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_back_from_where_it_was_put() {
        let mut frame = Frame::filled(300, 100, [200, 10, 10, 255]).unwrap();
        for y in 0..100 {
            frame.set_pixel(0, y, [0, 0, 250, 255]);
        }
        let place = middle([300, 100], [600, 600]);
        assert_eq!(place, [0, 200, 600, 200]);
        let sent = laid(&frame, [600, 600], place).unwrap();
        assert_eq!((sent.width(), sent.height()), (600, 600));
        assert_eq!(sent.pixel(300, 0), Some([200, 10, 10, 255]), "no bars");

        let mut mask = Frame::filled(300, 100, [0, 0, 0, 255]).unwrap();
        mask.set_pixel(299, 99, [255; 4]);
        let mask = laid_mask(&mask, [600, 600], place, [0; 4]).unwrap();
        let open: Vec<_> = (0..360_000)
            .map(|at| (at % 600, at / 600))
            .filter(|(x, y)| mask.pixel(*x, *y) == Some([0; 4]))
            .collect();
        assert_eq!(open, [(598, 398), (599, 398), (598, 399), (599, 399)]);
    }

    #[test]
    fn a_thing_is_see_through_only_when_what_is_around_it_is() {
        let mut thing = Frame::filled(50, 40, [9, 9, 9, 0]).unwrap();
        for at in 0..100 {
            thing.set_pixel(20 + at % 10, 15 + at / 10, [200, 0, 0, 255]);
        }
        assert!(is_open(&thing));
        assert_eq!(size_of(&trimmed(&thing).unwrap()), [14, 14]);
        assert!(!is_open(&Frame::filled(50, 40, [9, 9, 9, 255]).unwrap()));
        assert!(trimmed(&Frame::filled(50, 40, [9, 9, 9, 3]).unwrap()).is_err());
    }

    #[test]
    fn a_new_picture_gets_exactly_its_size() {
        let frame = Frame::filled(1344, 756, [1, 2, 3, 255]).unwrap();
        assert_eq!(
            size_of(&covering(&frame, [1080, 1920]).unwrap()),
            [1080, 1920]
        );
    }
}
