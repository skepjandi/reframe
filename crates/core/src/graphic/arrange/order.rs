//! Lining up, spreading, and what is above what. After OpenDesigner's `arrange` (MPL-2.0, the same
//! owner).

use serde::{Deserialize, Serialize};

use super::{Area, Arranger};
use crate::graphic::Node;
use crate::op::Operation;
use crate::project::Id;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    Across,
    Down,
}

impl Arranger<'_> {
    /// Lines nodes up with each other, or a single one with the picture.
    pub fn align(&self, ids: &[Id], edge: Edge) -> Vec<Operation> {
        let spots = self.placed_spots(ids);
        let whole = Area {
            from: [0.0, 0.0],
            to: self.frame,
        };
        let all = spots.iter().map(|spot| spot.area());
        let to = match spots.len() {
            1 => Some(whole),
            _ => all.reduce(Area::union),
        };
        let Some(to) = to else {
            return Vec::new();
        };
        let aligned = spots.into_iter().flat_map(|spot| {
            let own = spot.area();
            let by = match edge {
                Edge::Left => [to.from[0] - own.from[0], 0.0],
                Edge::Center => [to.middle()[0] - own.middle()[0], 0.0],
                Edge::Right => [to.to[0] - own.to[0], 0.0],
                Edge::Top => [0.0, to.from[1] - own.from[1]],
                Edge::Middle => [0.0, to.middle()[1] - own.middle()[1]],
                Edge::Bottom => [0.0, to.to[1] - own.to[1]],
            };
            self.moved(spot, by)
        });
        aligned.collect()
    }

    /// Makes the gaps between three or more nodes equal. The outer two stay.
    pub fn distribute(&self, ids: &[Id], axis: Axis) -> Vec<Operation> {
        let i = match axis {
            Axis::Across => 0,
            Axis::Down => 1,
        };
        let mut spots: Vec<_> = self
            .placed_spots(ids)
            .into_iter()
            .map(|spot| (spot.area(), spot))
            .collect();
        if spots.len() < 3 {
            return Vec::new();
        }
        spots.sort_by(|a, b| a.0.middle()[i].total_cmp(&b.0.middle()[i]));
        let sizes: f64 = spots.iter().map(|(area, _)| area.size()[i]).sum();
        let first = spots[0].0.from[i];
        let last = spots[spots.len() - 1].0.to[i];
        let gap = (last - first - sizes) / (spots.len() - 1) as f64;
        let mut at = first;
        let mut ops = Vec::new();
        for (area, spot) in spots {
            let mut by = [0.0, 0.0];
            by[i] = at - area.from[i];
            ops.extend(self.moved(spot, by));
            at += area.size()[i] + gap;
        }
        ops
    }

    /// Puts nodes so many places higher among those beside them, or lower. They keep their order and
    /// do not pass each other.
    pub fn raise(&self, ids: &[Id], places: i32) -> Vec<Operation> {
        let mut ops = Vec::new();
        self.raise_in(None, &self.graphic.nodes, ids, places, &mut ops);
        ops
    }

    fn raise_in(
        &self,
        parent: Option<Id>,
        nodes: &[Node],
        ids: &[Id],
        places: i32,
        ops: &mut Vec<Operation>,
    ) {
        let mut now: Vec<Id> = nodes.iter().map(|node| node.id).collect();
        if now.iter().any(|id| ids.contains(id)) {
            let wanted = stepped(now.clone(), ids, places);
            for (index, id) in wanted.into_iter().enumerate() {
                if now[index] == id {
                    continue;
                }
                now.retain(|other| *other != id);
                now.insert(index, id);
                ops.push(Operation::MoveNode {
                    clip: self.clip.id,
                    node: id,
                    parent,
                    index: Some(index),
                });
            }
        }
        for node in nodes.iter().filter(|node| !ids.contains(&node.id)) {
            self.raise_in(Some(node.id), node.children(), ids, places, ops);
        }
    }
}

fn stepped(mut order: Vec<Id>, ids: &[Id], places: i32) -> Vec<Id> {
    let steps = (places.unsigned_abs() as usize).min(order.len());
    for _ in 0..steps {
        if places > 0 {
            for i in (0..order.len() - 1).rev() {
                if ids.contains(&order[i]) && !ids.contains(&order[i + 1]) {
                    order.swap(i, i + 1);
                }
            }
        } else {
            for i in 1..order.len() {
                if ids.contains(&order[i]) && !ids.contains(&order[i - 1]) {
                    order.swap(i, i - 1);
                }
            }
        }
    }
    order
}
