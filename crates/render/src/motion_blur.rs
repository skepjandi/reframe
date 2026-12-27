//! Motion blur: a moving clip is drawn at several moments while the shutter is open, and the
//! pictures are averaged. The pictures of a video stay what they are; only what the project moves
//! is blurred.

use std::sync::Arc;

use rayon::prelude::*;
use reframe_core::clip::{Clip, ClipKind};
use reframe_core::time::Ticks;
use reframe_engine::Transform;
use reframe_frame::{Light, Raster, Sample};
use reframe_gpu::Layer;

use crate::convert;
use crate::error::Result;
use crate::kind::Draw;
use crate::mix::Stack;
use crate::renderer::{Ctx, Renderer};

/// Moments per picture. The same for player and export, or they would not look the same.
const MOMENTS: i64 = 16;

impl Renderer {
    /// Draws a clip with motion blur; `false` when it does not move now and is drawn as usual.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_moving<S: Draw>(
        &self,
        ctx: &Ctx<'_>,
        clip: &Clip,
        rel_vis: Ticks,
        rel_src: Ticks,
        stack: &mut Stack<'_, S>,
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
        if !self.is_moving(ctx, clip, ends, neighbour) {
            return Ok(false);
        }
        let still = Clip {
            motion_blur: 0.0,
            ..clip.clone()
        };
        let mut sum = vec![0f32; ctx.w as usize * ctx.h as usize * 4];
        for moment in moments {
            let mut picture = stack.beside(Raster::new(ctx.w, ctx.h)?);
            // The time inside a graphic is part of its movement, the time inside a video is not.
            let source = match clip.kind {
                ClipKind::Graphic(_) | ClipKind::Page(_) => Ticks(rel_src.0 + moment - rel_vis.0),
                _ => rel_src,
            };
            let vis = Ticks(moment);
            self.draw_clip(ctx, &still, vis, source, &mut picture, depth, neighbour)?;
            let picture = picture.into_canvas()?;
            match ctx.light {
                Light::Encoded => add(&mut sum, &picture, S::level),
                Light::Linear => add(&mut sum, &picture, S::to_linear),
            }
        }
        let data = match ctx.light {
            Light::Encoded => average(&sum, S::from_level),
            Light::Linear => average(&sum, S::from_linear),
        };
        let blurred = Raster::from_rgba(ctx.w, ctx.h, data)?;
        stack.lay(Layer {
            picture: Arc::new(blurred),
            transform: Transform::default(),
            mode: convert::blend_mode(clip.blend),
            opacity: 1.0,
        });
        Ok(true)
    }

    /// Whether anything the project animates differs between these moments.
    fn is_moving(&self, ctx: &Ctx<'_>, clip: &Clip, moments: [Ticks; 3], neighbour: bool) -> bool {
        if matches!(clip.kind, ClipKind::Effect) {
            return false;
        }
        let [first, rest @ ..] = moments;
        for other in rest {
            let differs = clip
                .keyframes
                .values()
                .any(|track| track.sample(first) != track.sample(other));
            let motion = |time| self.motion(ctx, clip, time, neighbour);
            if differs || motion(first) != motion(other) {
                return true;
            }
        }
        false
    }
}

/// Adds a picture to `sum`, colours times alpha. `value` says what is averaged: the stored values,
/// or light where the project blends by it.
fn add<S: Sample>(sum: &mut [f32], picture: &Raster<S>, value: impl Fn(S) -> f32 + Sync) {
    let row = picture.width() as usize * 4;
    sum.par_chunks_mut(row)
        .zip(picture.data().par_chunks(row))
        .for_each(|(sum, row)| {
            let pixels = sum.as_chunks_mut::<4>().0.iter_mut();
            for (sum, px) in pixels.zip(row.as_chunks::<4>().0) {
                let alpha = px[3].level();
                for (sum, c) in sum[..3].iter_mut().zip(px) {
                    *sum += value(*c) * alpha;
                }
                sum[3] += alpha;
            }
        });
}

/// The samples of the average picture. `sample` is the way back from `value` in [`add`].
fn average<S: Sample>(sum: &[f32], sample: impl Fn(f32) -> S + Sync) -> Vec<S> {
    let mut data = vec![S::default(); sum.len()];
    data.par_chunks_mut(4)
        .zip(sum.par_chunks(4))
        .for_each(|(px, sum)| {
            if sum[3] > 0.0 {
                for (c, sum_c) in px.iter_mut().zip(&sum[..3]) {
                    *c = sample(sum_c / sum[3]);
                }
                px[3] = S::alpha_from_level(sum[3] / MOMENTS as f32);
            }
        });
    data
}
