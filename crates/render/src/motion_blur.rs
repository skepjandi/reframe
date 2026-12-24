//! Motion blur: a moving clip is drawn at several moments while the shutter is open, and the
//! pictures are averaged. The pictures of a video stay what they are; only what the project moves
//! is blurred.

use std::sync::Arc;

use rayon::prelude::*;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::time::Ticks;
use reframe_engine::composite;
use reframe_frame::Frame;

use crate::convert;
use crate::error::Result;
use crate::renderer::{Ctx, Renderer};

/// Moments per picture. The same for player and export, or they would not look the same.
const MOMENTS: i64 = 16;

impl Renderer {
    /// Draws a clip with motion blur; `false` when it does not move now and is drawn as usual.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_moving(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_vis: Ticks,
        rel_src: Ticks,
        canvas: &mut Frame,
        depth: usize,
        neighbour: bool,
    ) -> Result<bool> {
        let open = ctx.project.canvas.frame_rate.ticks_per_frame().0 as f64 * clip.motion_blur;
        let last = clip.duration.0 - 1;
        let offset = |i: i64| (open * ((i as f64 + 0.5) / MOMENTS as f64 - 0.5)) as i64;
        let moments: Vec<i64> = (0..MOMENTS)
            .map(|i| (rel_vis.0 + offset(i)).clamp(0, last))
            .collect();
        let ends = [0, MOMENTS as usize / 2, MOMENTS as usize - 1].map(|i| Ticks(moments[i]));
        if !self.is_moving(clip, ends, neighbour)? {
            return Ok(false);
        }
        let still = Clip {
            motion_blur: 0.0,
            ..clip.clone()
        };
        let mut sum = vec![0f32; canvas.data().len()];
        for moment in moments {
            let mut picture = Frame::new(ctx.w, ctx.h)?;
            // The time inside a graphic is part of its movement, the time inside a video is not.
            let source = match clip.kind {
                ClipKind::Graphic(_) => Ticks(rel_src.0 + moment - rel_vis.0),
                _ => rel_src,
            };
            let vis = Ticks(moment);
            self.draw_clip(ctx, &still, vis, source, &mut picture, depth, neighbour)?;
            let row = ctx.w as usize * 4;
            sum.par_chunks_mut(row)
                .zip(picture.data().par_chunks(row))
                .for_each(|(sum, row)| {
                    let pixels = sum.as_chunks_mut::<4>().0.iter_mut();
                    for (sum, px) in pixels.zip(row.as_chunks::<4>().0) {
                        let alpha = f32::from(px[3]);
                        for (sum, c) in sum[..3].iter_mut().zip(px) {
                            *sum += f32::from(*c) * alpha;
                        }
                        sum[3] += alpha;
                    }
                });
        }
        let mut data = vec![0u8; sum.len()];
        data.par_chunks_mut(4)
            .zip(sum.par_chunks(4))
            .for_each(|(px, sum)| {
                if sum[3] > 0.0 {
                    for (c, sum_c) in px.iter_mut().zip(&sum[..3]) {
                        *c = (sum_c / sum[3]).round() as u8;
                    }
                    px[3] = (sum[3] / MOMENTS as f32).round() as u8;
                }
            });
        let blurred = Arc::new(Frame::from_rgba(ctx.w, ctx.h, data)?);
        composite(canvas, &blurred, convert::blend_mode(clip.blend), 1.0, None)?;
        Ok(true)
    }

    /// Whether anything the project animates differs between these moments.
    fn is_moving(&self, clip: &Clip, moments: [Ticks; 3], neighbour: bool) -> Result<bool> {
        if matches!(clip.kind, ClipKind::Effect) {
            return Ok(false);
        }
        let [first, rest @ ..] = moments;
        for other in rest {
            let differs = clip
                .keyframes
                .values()
                .any(|track| track.sample(first) != track.sample(other));
            if differs
                || self.animation_delta(clip, first, neighbour)?
                    != self.animation_delta(clip, other, neighbour)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
