//! Where the nodes of a graphic are on the canvas, without drawing them.

use reframe_core::Clip;
use reframe_core::clip::ClipKind;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::layout::{Moment, Placed};
use reframe_core::graphic::{Fit, NodeKind, NodeProperty as P};
use reframe_core::motion::DEAF;
use reframe_core::project::Id;
use reframe_core::time::Ticks;

use super::measured;
use crate::convert;

/// A node that is not a group, at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodePlace {
    pub node: Id,
    /// Around it on the canvas, in pixels: left, top, right, bottom.
    pub area: [f64; 4],
    /// Of everything it is in as well.
    pub opacity: f64,
    /// Pixels of the canvas for one unit of its letters.
    pub scale: f64,
    /// Around what the groups it is in leave of the canvas. `None` when none of them cuts.
    pub cut: Option<[f64; 4]>,
}

/// Every node of the graphic clip that is drawn at `rel` after its start, from the bottom to the
/// top. Movement that follows a sound is left out.
pub fn node_places(canvas: [f64; 2], clip: &Clip, rel: Ticks) -> Vec<NodePlace> {
    let ClipKind::Graphic(graphic) = &clip.kind else {
        return Vec::new();
    };
    let (units, scale) = graphic.frame(canvas);
    let size = match graphic.fit {
        Fit::Canvas => canvas,
        Fit::Own => units,
    };
    let shown = convert::resolve(clip, rel);
    let t = &shown.transform;
    let flip = |scale: f64, flipped: bool| if flipped { -scale } else { scale };
    let turned = Affine::rotate(t.rotation).after(Affine::scale(
        flip(t.scale_x, t.flip_h),
        flip(t.scale_y, t.flip_v),
    ));
    let center = [
        canvas[0] / 2.0 + t.position_x,
        canvas[1] / 2.0 + t.position_y,
    ];
    let to_canvas = Affine::translate(center[0], center[1])
        .after(turned)
        .after(Affine::translate(
            -t.anchor_x * size[0],
            -t.anchor_y * size[1],
        ))
        .after(Affine::scale(scale, scale));
    let motions = clip.motions(rel, DEAF);
    let moment = Moment {
        keyframes: &clip.keyframes,
        time: rel,
        motions: &motions,
    };
    let placed = graphic.layout(canvas, moment, &measured);
    let mut found = Vec::new();
    walk(
        &placed,
        moment,
        (to_canvas, None),
        shown.opacity,
        &mut found,
    );
    found
}

fn walk(
    placed: &[Placed<'_>],
    moment: Moment<'_>,
    (outer, cut): (Affine, Option<[f64; 4]>),
    alpha: f64,
    found: &mut Vec<NodePlace>,
) {
    // One that only cuts another is not seen itself.
    let cutters: Vec<Id> = placed
        .iter()
        .filter_map(|p| Some(p.node.matte?.node))
        .collect();
    for one in placed.iter().filter(|one| !cutters.contains(&one.node.id)) {
        let place = outer.after(one.local);
        let own = moment.number(one.node, P::Opacity).unwrap_or(1.0);
        let opacity = alpha * own * one.motion.opacity;
        let [width, height] = one.size;
        let corners = [[0.0, 0.0], [width, 0.0], [0.0, height], [width, height]];
        let corners = corners.map(|corner| place.apply(corner));
        let least = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::MAX, f64::min);
        let most = |axis: usize| corners.iter().map(|c| c[axis]).fold(f64::MIN, f64::max);
        let area = [least(0), least(1), most(0), most(1)];
        if let NodeKind::Group { clip, .. } = &one.node.kind {
            let cuts = *clip || one.node.matte.is_some();
            let cut = match cut {
                Some([left, top, right, bottom]) if cuts => Some([
                    area[0].max(left),
                    area[1].max(top),
                    area[2].min(right),
                    area[3].min(bottom),
                ]),
                None if cuts => Some(area),
                cut => cut,
            };
            walk(&one.children, moment, (place, cut), opacity, found);
            continue;
        }
        found.push(NodePlace {
            node: one.node.id,
            area,
            cut,
            opacity,
            scale: (place.a * place.d - place.b * place.c).abs().sqrt() * one.text_scale,
        });
    }
}
