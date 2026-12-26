//! Charts from a table: adding one, and changing its numbers or its look.

use reframe_core::brand::TypeRole;
use reframe_core::clip::ClipKind;
use reframe_core::color::Role;
use reframe_core::graphic::chart::{Chart, ChartKind, MAX_VALUE, parse_table, write_table};
use reframe_core::graphic::{Graphic, Hold, Node, NodeKind, Pin};
use reframe_core::motion::{Animation, AnimationSlot};
use reframe_core::time::TICKS_PER_SECOND;
use reframe_core::{Id, Operation, Ticks};
use serde_json::{Map, Value, json};

use crate::actions::Outcome;
use crate::error::{AppError, Result};
use crate::state::EditorState;

const LENGTH: Ticks = Ticks(6 * TICKS_PER_SECOND);
/// How long a new chart takes to grow.
const GROWS: Ticks = Ticks(TICKS_PER_SECOND);
/// What can be set besides the numbers, as the project file names it.
const SETTINGS: [&str; 10] = [
    "kind",
    "title",
    "source",
    "horizontal",
    "stacked",
    "values",
    "highlight",
    "range",
    "number",
    "state",
];

fn table(text: &str) -> Result<Chart> {
    let (labels, series) = parse_table(text).map_err(|e| AppError::invalid(e.to_string()))?;
    Ok(Chart::new(ChartKind::Bar, labels, series))
}

fn settings(from: &Map<String, Value>) -> Result<Map<String, Value>> {
    let odd = from.keys().find(|key| !SETTINGS.contains(&key.as_str()));
    match odd {
        Some(odd) => Err(AppError::invalid(format!(
            "a chart has no setting {odd:?}; it has {}",
            SETTINGS.join(", ")
        ))),
        None => Ok(from.clone()),
    }
}

/// The core refuses numbers that no chart of this kind can show, and does not say why.
fn check_numbers(chart: &Chart) -> Result<()> {
    let later = chart.states.iter().flat_map(|state| &state.values);
    let all = chart.series.iter().map(|series| &series.values);
    let numbers = || {
        all.clone()
            .chain(later.clone())
            .flatten()
            .flatten()
            .copied()
    };
    let kind = match chart.kind {
        ChartKind::Donut => Some("donut"),
        ChartKind::Progress => Some("progress"),
        _ => None,
    };
    if let (Some(kind), Some(number)) = (kind, numbers().find(|number| *number < 0.0)) {
        return Err(AppError::invalid(format!(
            "a {kind} chart shows parts of a whole, so {number} cannot be in it; a bar chart takes numbers below zero"
        )));
    }
    match numbers().find(|number| number.abs() > MAX_VALUE) {
        Some(number) => Err(AppError::invalid(format!(
            "{number:e} is too large for a chart; the largest number is {MAX_VALUE:e}"
        ))),
        None => Ok(()),
    }
}

impl EditorState {
    /// Adds a chart of the numbers in `data`, a table as CSV or copied from a spreadsheet. It grows
    /// when it appears.
    pub fn add_chart(
        &mut self,
        data: &str,
        set: &Map<String, Value>,
        track: Option<Id>,
        start: Option<Ticks>,
        duration: Option<Ticks>,
    ) -> Result<Outcome> {
        let canvas = &self.project().canvas;
        let (w, h) = (f64::from(canvas.width), f64::from(canvas.height));
        let mut chart = table(data)?;
        chart.style.size = (w.min(h) * 0.035).round().max(8.0);
        if let Some(brand) = &self.project().brand {
            let color = |role| brand.colors.get(role).with_role(role);
            chart.style.role = Some(TypeRole::Body);
            chart.style.color = color(Role::Text);
            if let Some(first) = chart.series.first_mut() {
                first.color = Some(color(Role::Accent));
            }
        }
        let mut fields =
            serde_json::to_value(&chart).map_err(|e| AppError::invalid(e.to_string()))?;
        if let Value::Object(fields) = &mut fields {
            fields.extend(settings(set)?);
        }
        let chart: Chart = serde_json::from_value(fields)
            .map_err(|e| AppError::invalid(format!("not a chart: {e}")))?;
        check_numbers(&chart)?;
        let node = Node {
            name: "Chart".into(),
            pin: Pin {
                x: Hold::Scale,
                y: Hold::Scale,
            },
            ..Node::new(NodeKind::Chart {
                chart: Box::new(chart),
            })
            .at(w * 0.12, h * 0.2, w * 0.76, h * 0.6)
        };
        let graphic = Graphic {
            nodes: vec![node],
            ..Graphic::new(w, h)
        };
        let start = start.unwrap_or(self.playhead);
        let duration = duration.unwrap_or(LENGTH);
        let (track, mut ops) = self.overlay_for(start, duration, track);
        ops.push(Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(graphic)),
            start,
            duration,
            trim_in: Ticks::ZERO,
        });
        // A new track before it takes the first id, and the chart is the node after the clip.
        let clip = Id(self.project().next_id() + ops.len() as u64 - 1);
        self.follow_new(&mut ops, start);
        let grows = Ticks(GROWS.0.min(duration.0 / 2));
        ops.push(Operation::AddAnimations {
            clip,
            animations: vec![Animation {
                node: Some(Id(clip.0 + 1)),
                ..Animation::new("draw", AnimationSlot::In, grows)
            }],
        });
        let made = self.batch(ops)?;
        Ok(self.selecting(made))
    }

    /// The first chart of a clip, if it has one.
    fn chart_in(&self, clip: Option<Id>) -> Result<Option<(Id, Id, &Chart)>> {
        let clip = self.primary_or(clip)?;
        let mut found = None;
        let clips = self.project().clip(clip);
        if let Some(ClipKind::Graphic(graphic)) = clips.map(|clip| &clip.kind) {
            graphic.visit(&mut |node| {
                if let NodeKind::Chart { chart } = &node.kind {
                    found.get_or_insert((clip, node.id, &**chart));
                }
            });
        }
        Ok(found)
    }

    fn chart_of(&self, clip: Option<Id>) -> Result<(Id, Id, &Chart)> {
        let found = self.chart_in(clip)?;
        found.ok_or_else(|| AppError::state("select a chart first"))
    }

    /// The chart of a clip: its settings, and its numbers as a table. Nothing for a
    /// clip without one.
    pub fn chart(&self, clip: Option<Id>) -> Result<Outcome> {
        let Some((clip, node, chart)) = self.chart_in(clip)? else {
            return Ok(Outcome::none());
        };
        let all = serde_json::to_value(chart).unwrap_or_default();
        let own = SETTINGS.map(|key| (key.to_owned(), all.get(key).cloned().unwrap_or_default()));
        Ok(Outcome::data(json!({
            "clip": clip.0,
            "node": node.0,
            "data": write_table(&chart.labels, &chart.series),
            "set": Map::from_iter(own),
        })))
    }

    /// Changes the numbers, the settings or both. Series keep their colours by their order.
    pub fn set_chart(
        &mut self,
        clip: Option<Id>,
        data: Option<&str>,
        set: &Map<String, Value>,
    ) -> Result<Outcome> {
        let mut changes = settings(set)?;
        let (clip, node, chart) = self.chart_of(clip)?;
        if let Some(data) = data {
            let new = table(data)?;
            let mut changed = chart.clone();
            changed.set_table(new.labels, new.series);
            if changed.states.is_empty() {
                changes.insert("states".into(), Value::Null);
            }
            changes.insert("labels".into(), json!(changed.labels));
            changes.insert("series".into(), json!(changed.series));
        }
        // What it will be, as far as that can be read; the operation refuses the rest.
        let mut fields = json!(chart);
        if let Value::Object(fields) = &mut fields {
            fields.extend(
                changes
                    .clone()
                    .into_iter()
                    .filter(|(_, new)| !new.is_null()),
            );
            if changes.get("states").is_some_and(Value::is_null) {
                fields.remove("states");
            }
        }
        if let Ok(chart) = serde_json::from_value(fields) {
            check_numbers(&chart)?;
        }
        let changes = json!({ "kind": { "chart": changes } });
        let Value::Object(changes) = changes else {
            return Ok(Outcome::none());
        };
        self.batch(vec![Operation::UpdateNode {
            clip,
            node,
            changes,
        }])
    }
}
