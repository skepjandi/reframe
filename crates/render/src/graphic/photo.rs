//! A picture with its light and colour, as a clip with the same values would show it.
//!
//! On the screen a large photo is made smaller first and then worked on, so that a slider follows the
//! hand; what is exported is worked on whole. A clip does the same.

use std::sync::Arc;

use reframe_core::graphic::Node;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::brush;
use reframe_core::graphic::photo::Photo;
use reframe_core::project::{Id, LutColors};
use reframe_engine::{Mask as EngineMask, ResizeFilter, resize};
use reframe_frame::Frame;
use reframe_fx::filters;
use tiny_skia::Pixmap;

use super::{Artist, to_pixmap};
use crate::convert;
use crate::error::Result;
use crate::renderer::mix_frames;
use crate::source::{self, lock};

/// What the colours of a picture depend on.
#[derive(Debug, Clone)]
pub struct Colored {
    of: Arc<Frame>,
    halvings: u32,
    /// Only what changes its colours.
    photo: Photo,
    lut: Option<(std::path::PathBuf, LutColors)>,
    /// Two pictures with the same values have different grain.
    node: Id,
}

impl PartialEq for Colored {
    fn eq(&self, other: &Colored) -> bool {
        Arc::ptr_eq(&self.of, &other.of)
            && self.halvings == other.halvings
            && self.node == other.node
            && self.lut == other.lut
            && self.photo == other.photo
    }
}

fn half(frame: &Frame, halvings: u32) -> Result<Frame> {
    let side = |v: u32| (v >> halvings).max(1);
    let (w, h) = (side(frame.width()), side(frame.height()));
    Ok(resize(frame, w, h, ResizeFilter::Area)?)
}

impl Artist<'_> {
    /// The picture with everything that `photo` does to its colours, halved so many times.
    pub(super) fn colored(
        &self,
        node: &Node,
        photo: &Photo,
        frame: &Arc<Frame>,
        halvings: u32,
    ) -> Result<Arc<Pixmap>> {
        let photo = photo.colors();
        if photo == Photo::default() {
            return self.halved(frame, halvings);
        }
        let state = &self.renderer.state;
        let lut = match photo.lut {
            Some(id) => {
                let file = self.lut_file(id)?;
                let asset = self.ctx.project.asset(id);
                let colors = asset.map(|asset| asset.lut_colors).unwrap_or_default();
                Some((source::lut(state, &file)?, colors, file.path))
            }
            None => None,
        };
        let key = Colored {
            of: Arc::clone(frame),
            halvings,
            photo,
            lut: lut
                .as_ref()
                .map(|(_, colors, path)| (path.clone(), *colors)),
            node: node.id,
        };
        if let Some(hit) = lock(state).graphics.colored.get(|known| *known == key) {
            return Ok(hit);
        }
        let photo = &key.photo;
        let early = match self.whole() {
            true => 0,
            false => halvings,
        };
        let mut picture = self.ground(node, false, frame, early)?;
        picture = self.repaired(picture, &photo.repairs);
        if photo.cutout {
            let cut = self.ground(node, true, frame, early)?;
            picture = Arc::new(self.cut(&picture, &cut, photo));
        }
        if let Some(filter) = &photo.filter
            && let Some(def) = filters::get(&filter.id)
            && filter.intensity > 0.0
        {
            picture = Arc::new(def.apply_with_strength(&picture, filter.intensity as f32)?);
        }
        let lut = lut.map(|(lut, colors, _)| (lut, colors));
        let look = convert::look(&photo.adjustments, lut, node.id.0);
        if !look.is_neutral() {
            picture = Arc::new(look.apply(&picture)?);
        }
        for local in photo.local.iter().filter(|local| !local.hidden) {
            let look = convert::look(&local.adjustments, None, node.id.0);
            if look.is_neutral() {
                continue;
            }
            let (w, h) = (picture.width(), picture.height());
            let mask = match &local.brush {
                Some(brush) => {
                    let mask = EngineMask::from_alpha(w, h, self.brush_mask(brush, [w, h]))?;
                    if local.mask.invert {
                        mask.inverted()
                    } else {
                        mask
                    }
                }
                None => convert::mask_spec(&local.mask, w, h).render(w, h)?,
            };
            picture = Arc::new(mix_frames(
                &picture,
                &look.apply(&picture)?,
                1.0,
                Some(&mask),
            )?);
        }
        let made = match early == halvings {
            true => to_pixmap(&picture)?,
            false => to_pixmap(&half(&picture, halvings)?)?,
        };
        let made = Arc::new(made);
        // The file's picture is held as well, so that its place in memory stays its own.
        let bytes = made.data().len() + frame.data().len();
        let mut state = lock(state);
        state.graphics.colored.put(key, Arc::clone(&made), bytes);
        Ok(made)
    }

    /// `picture` with the background taken away that `cut` lacks, put right by hand.
    fn cut(&self, picture: &Frame, cut: &Frame, photo: &Photo) -> Frame {
        let size = [picture.width(), picture.height()];
        let mut shown: Vec<u8> = cut.data().iter().skip(3).step_by(4).copied().collect();
        let room = size.map(f64::from);
        brush::paint(
            &mut shown,
            &photo.cutout_strokes,
            room,
            Affine::IDENTITY,
            size,
        );
        let mut out = picture.clone();
        for (pixel, shown) in out.data_mut().chunks_exact_mut(4).zip(shown) {
            pixel[3] = pixel[3].min(shown);
        }
        out
    }

    /// Whether it is drawn for a file, and not for the screen.
    fn whole(&self) -> bool {
        self.ctx.scale >= 1.0 && !self.close
    }

    /// The picture that the colours are changed on: smaller, and without its background if it is cut out.
    /// Kept, because neither changes while a slider moves.
    fn ground(
        &self,
        node: &Node,
        cutout: bool,
        frame: &Arc<Frame>,
        halvings: u32,
    ) -> Result<Arc<Frame>> {
        if halvings == 0 && !cutout {
            return Ok(Arc::clone(frame));
        }
        let state = &self.renderer.state;
        let hit = lock(state)
            .graphics
            .grounds
            .get(|(known, n, cut)| Arc::ptr_eq(known, frame) && (*n, *cut) == (halvings, cutout));
        if let Some(hit) = hit {
            return Ok(hit);
        }
        let mut made = match cutout {
            true => self.renderer.cut_out(self.clip.id.0, node.id.0, frame)?,
            false => frame.as_ref().clone(),
        };
        if halvings > 0 {
            made = half(&made, halvings)?;
        }
        let made = Arc::new(made);
        let bytes = made.data().len() + frame.data().len();
        let key = (Arc::clone(frame), halvings, cutout);
        lock(state)
            .graphics
            .grounds
            .put(key, Arc::clone(&made), bytes);
        Ok(made)
    }
}
