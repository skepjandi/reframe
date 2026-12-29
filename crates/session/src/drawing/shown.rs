//! What the window shows of an open graphic.

use reframe_core::clip::ClipKind;
use reframe_core::graphic::affine::Affine;
use reframe_core::graphic::photo::Photo;
use reframe_core::graphic::{Node, NodeKind};
use reframe_core::keyframe::Interpolation;
use reframe_core::motion::AnimationSlot;
use reframe_core::{Clip, Id};
use serde::{Deserialize, Serialize};

use super::rows;
use crate::schema::SectionJson;
use crate::state::EditorState;

/// An open graphic: its layers, what is selected, and the rows of that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphicJson {
    /// The group whose nodes are being edited.
    pub group: Option<u64>,
    pub nodes: Vec<u64>,
    /// From the top to the bottom.
    pub layers: Vec<LayerJson>,
    /// Around each selected node, in canvas pixels.
    pub boxes: Vec<BoxJson>,
    /// Around the whole selection.
    pub around: Option<BoxJson>,
    /// Where a single node turns about.
    pub pivot: Option<[f64; 2]>,
    /// Canvas pixels per unit of the graphic.
    pub scale: f64,
    pub sections: Vec<SectionJson>,
    pub animations: Vec<MotionJson>,
    /// The selected text, to be typed in.
    pub words: Option<WordsJson>,
    /// While the points of a path are worked on.
    pub points: Option<super::PointsJson>,
    /// The selected node has points.
    pub can_open_points: bool,
    /// The selected node is a picture that can be cropped, and its width by its height.
    pub can_crop: bool,
    pub photo_ratio: Option<f64>,
    /// Something was done to the colours of a picture in it.
    pub has_photo_look: bool,
    /// Parts of the selected picture that are changed.
    pub parts: Vec<super::PartJson>,
    /// The picture that is being cropped.
    pub crop: Option<super::CropJson>,
    /// What is being painted on.
    pub brush: Option<super::BrushJson>,
    /// What is being chosen in the selected picture.
    pub pick: Option<crate::pick::PickJson>,
    /// What is marked to be filled, while the user marks.
    pub mark: Option<crate::remake::MarkJson>,
    /// Of the selected picture: how it was made, and what else could be there.
    pub remake: Option<crate::remake::RemakeJson>,
    /// Those of a single selected node, from the lowest.
    pub gradients: Vec<super::GradientJson>,
    /// Counts the edits of agents that changed something here, and the boxes around what the last one did.
    pub touches: u64,
    pub touched: Vec<BoxJson>,
    /// Pictures that are still to come, with the words of what they will show.
    pub awaited: Vec<AwaitedJson>,
    pub can_paste: bool,
    pub can_paste_style: bool,
}

/// A box about its middle, turned clockwise.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoxJson {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerJson {
    pub id: u64,
    pub name: String,
    /// `group`, `rectangle`, `ellipse`, `polygon`, `path`, `text`, `image`, `chart`, `device`, `mark`,
    /// `particles` or `painting`.
    pub kind: String,
    /// It can be made one shape with others.
    pub shape: bool,
    /// A picture of which only the subject is shown.
    pub cutout: bool,
    /// What a group makes of the shapes in it, or empty.
    pub combine: String,
    /// The layer beside it that cuts it to its shape.
    pub cut_by: Option<u64>,
    /// It is not drawn itself but cuts another one.
    pub cuts: bool,
    pub depth: usize,
    pub parent: Option<u64>,
    /// Its place in its group, from the bottom.
    pub index: usize,
    pub hidden: bool,
    pub locked: bool,
    pub selected: bool,
    /// An agent changed it last.
    pub touched: bool,
    /// Who made it: `hand`, `agent` or `generated`.
    pub maker: String,
    /// The words it was generated with.
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AwaitedJson {
    #[serde(flatten)]
    pub place: BoxJson,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionJson {
    pub id: u64,
    pub node: Option<u64>,
    /// Of what moves.
    pub name: String,
    pub preset: String,
    pub slot: String,
    /// When it happens, in ticks after the start of the clip.
    pub from: i64,
    pub to: i64,
    /// Of one part, or one round.
    pub duration: i64,
    pub delay: i64,
    pub strength: f64,
    /// The curve as `[x1, y1, x2, y2]`, when it is one that can be drawn like that.
    pub ease: Option<[f64; 4]>,
    /// `children`, `letters`, `words` or `lines`, one after the other.
    pub spread: Option<String>,
    pub spread_time: i64,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordsJson {
    pub node: u64,
    pub text: String,
    /// The height of the letters in canvas pixels.
    pub size: f64,
    pub align: String,
    pub weight: u16,
    pub font: String,
}

fn kind_name(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Group { .. } => "group",
        NodeKind::Rectangle { .. } => "rectangle",
        NodeKind::Ellipse {} => "ellipse",
        NodeKind::Polygon { .. } => "polygon",
        NodeKind::Path { .. } => "path",
        NodeKind::Text { .. } => "text",
        NodeKind::Image { .. } => "image",
        NodeKind::Chart { .. } => "chart",
        NodeKind::Mark(_) => "mark",
        NodeKind::Particles(_) => "particles",
        NodeKind::Painting { .. } => "painting",
        NodeKind::Device(_) => "device",
    }
}

fn name_of(node: &Node) -> String {
    if !node.name.trim().is_empty() {
        return node.name.clone();
    }
    match &node.kind {
        NodeKind::Text { content, .. } if !content.text.trim().is_empty() => content
            .text
            .split_whitespace()
            .take(5)
            .collect::<Vec<_>>()
            .join(" "),
        NodeKind::Image { .. } => "Picture".into(),
        kind => {
            let mut name = kind_name(kind).to_owned();
            name[..1].make_ascii_uppercase();
            name
        }
    }
}

pub(super) fn boxed(map: Affine, [w, h]: [f64; 2]) -> BoxJson {
    let [x, y] = map.apply([w / 2.0, h / 2.0]);
    let across = map.a.hypot(map.b);
    let area = (map.a * map.d - map.b * map.c).abs();
    BoxJson {
        x,
        y,
        width: w * across,
        height: h * if across > 1e-9 { area / across } else { 0.0 },
        rotation: map.b.atan2(map.a).to_degrees(),
    }
}

fn curve(ease: Interpolation) -> Option<[f64; 4]> {
    Some(match ease {
        Interpolation::Linear => [0.0, 0.0, 1.0, 1.0],
        Interpolation::EaseIn => [0.42, 0.0, 1.0, 1.0],
        Interpolation::EaseOut => [0.0, 0.0, 0.58, 1.0],
        Interpolation::EaseInOut => [0.42, 0.0, 0.58, 1.0],
        Interpolation::Cubic { x1, y1, x2, y2 } => [x1, y1, x2, y2],
        _ => return None,
    })
}

fn name_in_file(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or_default().to_owned()
}

impl EditorState {
    fn layers(&self, nodes: &[Node], parent: Option<Id>, depth: usize, out: &mut Vec<LayerJson>) {
        for (index, node) in nodes.iter().enumerate().rev() {
            let made = match node.kind {
                NodeKind::Image { asset, .. } => self.project().asset(asset),
                _ => None,
            };
            let made = made.and_then(|asset| asset.made.as_ref());
            let maker = match (made, node.by_agent) {
                (Some(_), _) => "generated",
                (None, true) => "agent",
                (None, false) => "hand",
            };
            out.push(LayerJson {
                id: node.id.0,
                name: name_of(node),
                kind: kind_name(&node.kind).to_owned(),
                shape: node.has_area(),
                cutout: node.photo.as_ref().is_some_and(|photo| photo.cutout),
                combine: node.combined().map_or("", |how| how.name()).to_owned(),
                cut_by: node.matte.map(|matte| matte.node.0),
                cuts: nodes
                    .iter()
                    .any(|other| other.matte.is_some_and(|matte| matte.node == node.id)),
                depth,
                parent: parent.map(|id| id.0),
                index,
                hidden: node.hidden,
                locked: node.locked,
                selected: self.drawing.nodes.contains(&node.id),
                touched: self.drawing.touched.contains(&node.id),
                maker: maker.to_owned(),
                words: made.map_or_else(String::new, |made| made.prompt.clone()),
            });
            self.layers(node.children(), Some(node.id), depth + 1, out);
        }
    }

    /// `None` when `clip` is not the open graphic.
    pub(crate) fn graphic_shown(&self, clip: &Clip) -> Option<GraphicJson> {
        let ClipKind::Graphic(graphic) = &clip.kind else {
            return None;
        };
        if self.drawing.clip != Some(clip.id) {
            return None;
        }
        let nodes = &self.drawing.nodes;
        let mut layers = Vec::new();
        self.layers(&graphic.nodes, None, 0, &mut layers);
        let project = self.project();
        let shown = self.with_arranger(project, clip.id, |arranger, map| {
            let spots = nodes.iter().filter_map(|id| arranger.spot(*id));
            let boxes = spots.map(|spot| boxed(map.after(spot.to_graphic), spot.size));
            let around = arranger.area(nodes).map(|area| {
                let place = Affine::translate(area.from[0], area.from[1]);
                boxed(map.after(place), area.size())
            });
            let one = match nodes.as_slice() {
                [one] => arranger.spot(*one),
                _ => None,
            };
            let gradients = one.map_or_else(Vec::new, |spot| {
                super::gradient::shown(spot.node, spot.size, map.after(spot.to_graphic))
            });
            let pivot = one.map(|spot| map.apply(spot.pivot()));
            let scale = super::scale_of(map);
            let words = one.and_then(|spot| match &spot.node.kind {
                NodeKind::Text { content, .. } => Some(WordsJson {
                    node: spot.node.id.0,
                    text: content.text.clone(),
                    size: content.size * super::scale_of(map.after(spot.to_graphic)),
                    align: name_in_file(&content.align),
                    weight: content.weight,
                    font: content.font_family.clone(),
                }),
                _ => None,
            });
            let touched = self.drawing.touched.iter();
            let touched = touched.filter_map(|id| arranger.spot(*id));
            let touched = touched.map(|spot| boxed(map.after(spot.to_graphic), spot.size));
            let awaited = arranger
                .spots
                .iter()
                .filter(|spot| matches!(spot.node.kind, NodeKind::Image { asset: Id(0), .. }));
            let awaited = awaited.map(|spot| AwaitedJson {
                place: boxed(map.after(spot.to_graphic), spot.size),
                name: spot.node.name.clone(),
            });
            let marks = (touched.collect(), awaited.collect(), gradients);
            (boxes.collect(), around, pivot, scale, words, marks)
        });
        let (boxes, around, pivot, scale, words, (touched, awaited, gradients)) = shown.ok()?;
        let last = nodes.last().and_then(|id| graphic.node(*id));
        let can_open_points = nodes.len() == 1
            && last.is_some_and(|node| {
                matches!(
                    node.kind,
                    NodeKind::Path { .. }
                        | NodeKind::Rectangle { .. }
                        | NodeKind::Ellipse {}
                        | NodeKind::Polygon { .. }
                )
            });
        let photo_ratio = last
            .filter(|node| nodes.len() == 1 && !node.locked)
            .and_then(|node| self.photo_ratio(node));
        let mut has_photo_look = false;
        graphic.visit(&mut |node| {
            let photo = node.photo.as_ref();
            has_photo_look |= photo.is_some_and(|photo| photo.colors() != Photo::default());
        });
        let sections = last.map(|node| {
            let within = rows::Within::of(graphic, node.id);
            rows::sections(project, clip, node, within, self.time_in(clip))
        });
        let times = clip.animation_times();
        let animations = clip.animations.iter().zip(times).map(|(own, (from, to))| {
            let node = own.node.and_then(|id| graphic.node(id));
            MotionJson {
                id: own.id.0,
                node: own.node.map(|id| id.0),
                name: match (node, own.slot) {
                    (Some(node), _) => name_of(node),
                    (None, AnimationSlot::Whole) => "Camera".to_owned(),
                    (None, _) => "All".to_owned(),
                },
                preset: own.preset.clone(),
                slot: match own.slot {
                    AnimationSlot::In => "in",
                    AnimationSlot::Out => "out",
                    AnimationSlot::Loop => "loop",
                    AnimationSlot::Once => "once",
                    AnimationSlot::Whole => "whole",
                }
                .to_owned(),
                from: from.0,
                to: to.0,
                duration: own.duration.0,
                delay: own.delay.0,
                strength: own.strength,
                ease: own.ease.and_then(curve),
                spread: own.spread.map(|spread| name_in_file(&spread.over)),
                spread_time: own.spread.map_or(0, |spread| spread.time.0),
                selected: own.node.is_some_and(|id| nodes.contains(&id)),
            }
        });
        Some(GraphicJson {
            group: self.drawing.group.map(|id| id.0),
            nodes: nodes.iter().map(|id| id.0).collect(),
            layers,
            boxes,
            around,
            pivot,
            scale,
            sections: sections.unwrap_or_default(),
            animations: animations.collect(),
            words,
            points: self.points_shown(),
            can_open_points,
            can_crop: photo_ratio.is_some(),
            photo_ratio,
            has_photo_look,
            parts: self.parts_shown(),
            crop: self.crop_shown(),
            brush: self.brush_shown(),
            pick: self.pick_shown(),
            mark: self.mark_shown(),
            remake: self.remake_shown(),
            gradients,
            touches: self.drawing.touches,
            touched,
            awaited,
            can_paste: self.drawing.copied.is_some(),
            can_paste_style: self.drawing.style.is_some(),
        })
    }
}
