//! Where elements are, and how their words look.

use std::collections::HashMap;

use blitz_dom::{BaseDocument, CopyStyleGetters as _, Node, NodeId};
use kurbo::{Affine, Rect};
use style::color::ColorSpace;
use style::values::computed::Overflow;

use crate::Placed;

/// `scale` is pixels of the picture for one of the page.
pub fn boxes(document: &BaseDocument, scale: f64) -> Vec<Placed> {
    let order = painted(document);
    let mut found = Vec::new();
    let mut open = vec![(document.root_element().id, 1.0)];
    while let Some((id, around)) = open.pop() {
        let Some(node) = document.get_node(id) else {
            continue;
        };
        // Without a style it is inside of something that is not shown.
        let Some(style) = node.primary_styles() else {
            continue;
        };
        if style.clone_display().is_none() {
            continue;
        }
        let opacity = around * f64::from(style.clone_opacity());
        open.extend(node.children.iter().rev().map(|child| (*child, opacity)));
        let (id, control) = (attribute(node, "id"), attribute(node, "data-control"));
        let words = words(document, node);
        if id.is_none() && control.is_none() && words.is_empty() {
            continue;
        }
        let Some((block, rect, transform, cut)) = place(document, node, scale) else {
            continue;
        };
        let color = style.clone_color().to_color_space(ColorSpace::Srgb);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let color = color
            .raw_components()
            .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        let placed = Placed {
            id,
            control,
            words,
            rect,
            transform,
            cut,
            font_size: f64::from(style.clone_font().font_size.computed_size().px()),
            color,
            opacity,
        };
        found.push((order.get(&block).copied().unwrap_or(0), placed));
    }
    // Elements in one line keep the order of the page.
    found.sort_by_key(|(order, _)| *order);
    found.into_iter().map(|(_, placed)| placed).collect()
}

/// Which box is drawn when. The painter goes the same way.
fn painted(document: &BaseDocument) -> HashMap<NodeId, usize> {
    let mut order = HashMap::new();
    let mut open = vec![document.root_element().id];
    while let Some(id) = open.pop() {
        let known = order.len();
        let Some(node) = document.get_node(id) else {
            continue;
        };
        if order.insert(id, known).is_some() {
            continue;
        }
        let mut inside = Vec::new();
        if let Some(lifted) = &node.stacking_context {
            inside.extend(lifted.neg_z_hoisted_children().map(|child| child.node_id));
        }
        if let Some(children) = &*node.paint_children.borrow() {
            inside.extend(children.iter().copied());
        }
        if let Some(lifted) = &node.stacking_context {
            inside.extend(lifted.pos_z_hoisted_children().map(|child| child.node_id));
        }
        open.extend(inside.into_iter().rev());
    }
    order
}

fn attribute(node: &Node, name: &str) -> Option<String> {
    let mut all = node.attrs()?.iter();
    let one = all.find(|one| &*one.name.local == name)?;
    Some(one.value.to_string())
}

/// Those directly in it, not those of elements inside.
fn words(document: &BaseDocument, node: &Node) -> String {
    let children = node.children.iter().filter_map(|id| document.get_node(*id));
    let texts = children.filter_map(|child| child.text_data());
    let mut words = String::new();
    for word in texts.flat_map(|text| text.content.split_whitespace()) {
        if !words.is_empty() {
            words.push(' ');
        }
        words.push_str(word);
    }
    words
}

type Place = (NodeId, [f64; 4], [f64; 6], Option<[f64; 4]>);

fn place(document: &BaseDocument, node: &Node, scale: f64) -> Option<Place> {
    // Words in a line have no box of their own. They are moved with the block they are in.
    let is_in_line = document.inline_fragment_rects(node.id).is_some();
    let block = match is_in_line {
        true => node.inline_root_ancestor()?,
        false => node,
    };
    let seen = document.get_client_bounding_rect(node.id)?;
    let from = document.get_client_bounding_rect(block.id)?;
    if seen.width <= 0.0 || seen.height <= 0.0 {
        return None;
    }
    let mut chain = vec![block];
    while let Some(outer) = chain.last()?.containing_block() {
        chain.push(document.get_node(outer)?);
    }
    // Parts of an `<svg>` are not laid out, so there is no way from them to the page.
    let root = document.root_element().id;
    if !chain.iter().any(|node| node.id == root) {
        return None;
    }
    let mut whole = Affine::IDENTITY;
    let mut cut: Option<Rect> = None;
    // The way the painter goes, from the outside to the inside. All in pixels of the picture.
    for around in chain.iter().rev() {
        let layout = around.final_layout();
        let place = [layout.location.x, layout.location.y].map(|at| f64::from(at) * scale);
        let own = around.transform().as_deref().copied().unwrap_or_default();
        whole = whole * Affine::translate((place[0], place[1])) * own;
        let is_around = around.id != node.id && around.parent != Some(root) && around.id != root;
        let cuts = match around.primary_styles() {
            Some(style) if is_around => {
                let style = style.get_box();
                [style.overflow_x, style.overflow_y].map(|side| side != Overflow::Visible)
            }
            _ => [false, false],
        };
        if cuts != [false, false] {
            let far = 1e6;
            let border = layout.border;
            let x = match cuts[0] {
                true => (
                    border.left.into(),
                    f64::from(layout.size.width - border.right),
                ),
                false => (-far, far),
            };
            let y = match cuts[1] {
                true => (
                    border.top.into(),
                    f64::from(layout.size.height - border.bottom),
                ),
                false => (-far, far),
            };
            let left = Rect::new(x.0, y.0, x.1, y.1).scale_from_origin(scale);
            let left = whole.transform_rect_bbox(left);
            cut = Some(cut.map_or(left, |cut| cut.intersect(left)));
        }
    }
    // `rect` is where it would be without transforms, so that it can be compared with the layout.
    let to_page = Affine::scale(1.0 / scale) * whole * Affine::scale(scale);
    let transform = to_page * Affine::translate((-from.x, -from.y));
    let rect = [seen.x, seen.y, seen.width, seen.height];
    let cut = cut.map(|cut| {
        let [width, height] = [cut.width().max(0.0), cut.height().max(0.0)];
        [cut.x0, cut.y0, width, height].map(|side| side / scale)
    });
    Some((block.id, rect, transform.as_coeffs(), cut))
}
