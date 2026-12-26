//! Charts: a node that keeps its data. What is drawn is worked out from it every time
//! ([`Chart::nodes`]), as shapes and texts like any other, so changing a number is all it takes.

mod build;
mod number;
mod table;

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::project::MAX_NAME_CHARS;
use crate::text::TextContent;
use crate::visual::{FieldResult, check, in_range, is_default};

pub use number::NumberFormat;
pub use table::{
    MAX_TABLE_BYTES, TableError, cells as read_cells, number as read_number, parse as parse_table,
    write as write_table,
};

pub const MAX_LABELS: usize = 200;
pub const MAX_SERIES: usize = 20;
pub const MAX_STATES: usize = 200;
/// All numbers of a chart together, in every state.
pub const MAX_VALUES: usize = 20_000;
pub const MAX_VALUE: f64 = 1e15;

/// Colours that people with any kind of colour vision can tell apart (Okabe and Ito), for series
/// without one of their own.
const COLORS: [Rgba; 7] = [
    Rgba::new(0, 114, 178, 255),
    Rgba::new(230, 159, 0, 255),
    Rgba::new(0, 158, 115, 255),
    Rgba::new(204, 121, 167, 255),
    Rgba::new(86, 180, 233, 255),
    Rgba::new(213, 94, 0, 255),
    Rgba::new(240, 228, 66, 255),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Bar,
    Line,
    Area,
    /// Parts of a whole, from the first series.
    Donut,
    /// The first number as a part of 100, or of the end of `range`.
    Progress,
    /// The last number of the first series, large, with how it changed from the one before.
    Number,
    Table,
    /// Points at `x` and the values of a series.
    Scatter,
    /// Bars in order of size, which overtake each other from state to state.
    Race,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Series {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgba>,
    /// One for every label; `null` is a missing one.
    pub values: Vec<Option<f64>>,
    /// For points only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub x: Vec<Option<f64>>,
}

impl Series {
    pub fn new(name: impl Into<String>) -> Series {
        Series {
            name: name.into(),
            color: None,
            values: Vec::new(),
            x: Vec::new(),
        }
    }
}

/// Other numbers for the same labels and series, to move on to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct State {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The values of every series.
    pub values: Vec<Vec<Option<f64>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Chart {
    pub kind: ChartKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    pub series: Vec<Series>,
    /// What comes after the numbers of the series.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    /// What the numbers of the series are called, when there are other states.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub first_state: String,
    /// Which state is shown: 0 for the series, 1 for the first of `states`, 0.5 half way there.
    #[serde(default, skip_serializing_if = "is_default")]
    pub state: f64,
    /// Bars from left to right.
    #[serde(default, skip_serializing_if = "is_default")]
    pub horizontal: bool,
    /// Bars and areas on top of each other.
    #[serde(default, skip_serializing_if = "is_default")]
    pub stacked: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    pub number: NumberFormat,
    /// The ends of the axis. Absent: round numbers around the values, and zero for bars and areas.
    /// Bars that do not begin at zero get a mark that says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
    /// The series that stands out, or the label when there is one series.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Where the numbers are from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Writes the values beside what they belong to.
    #[serde(default, skip_serializing_if = "is_default")]
    pub values: bool,
    /// The look of everything written in it. Its own text is not used.
    pub style: Box<TextContent>,
}

fn written(text: &str) -> bool {
    text.chars().count() <= MAX_NAME_CHARS && !text.contains('\0')
}

fn usable(values: &[Option<f64>]) -> bool {
    let mut there = values.iter().flatten();
    there.all(|v| in_range(*v, -MAX_VALUE, MAX_VALUE))
}

impl Chart {
    pub fn new(kind: ChartKind, labels: Vec<String>, series: Vec<Series>) -> Chart {
        Chart {
            kind,
            labels,
            series,
            states: Vec::new(),
            first_state: String::new(),
            state: 0.0,
            horizontal: false,
            stacked: false,
            number: NumberFormat::default(),
            range: None,
            highlight: None,
            title: String::new(),
            source: String::new(),
            values: false,
            style: Box::new(TextContent {
                size: 28.0,
                ..TextContent::new("")
            }),
        }
    }

    /// Other numbers. Series keep their colours by their order; states of a table of another shape go.
    pub fn set_table(&mut self, labels: Vec<String>, mut series: Vec<Series>) {
        for (new, old) in series.iter_mut().zip(&self.series) {
            new.color = old.color;
            if old.x.len() == new.values.len() {
                new.x.clone_from(&old.x);
            }
        }
        if labels.len() != self.labels.len() || series.len() != self.series.len() {
            self.states.clear();
            self.state = 0.0;
        }
        (self.labels, self.series) = (labels, series);
    }

    fn every_value(&self) -> impl Iterator<Item = &Vec<Option<f64>>> {
        let later = self.states.iter().flat_map(|state| &state.values);
        self.series.iter().map(|series| &series.values).chain(later)
    }

    pub(super) fn validate(&self) -> FieldResult {
        check(self.labels.len() <= MAX_LABELS, "chart.labels")?;
        check(
            self.labels.iter().all(|label| written(label)),
            "chart.labels",
        )?;
        check(
            (1..=MAX_SERIES).contains(&self.series.len()),
            "chart.series",
        )?;
        let count = self.labels.len().max(1);
        for series in &self.series {
            check(written(&series.name), "chart.series")?;
            check(series.x.len() <= count && usable(&series.x), "chart.x")?;
        }
        check(self.states.len() <= MAX_STATES, "chart.states")?;
        for state in &self.states {
            check(written(&state.name), "chart.states")?;
            check(state.values.len() == self.series.len(), "chart.states")?;
        }
        let mut total = 0;
        for values in self.every_value() {
            total += values.len();
            check(values.len() <= count && usable(values), "chart.values")?;
        }
        check(total <= MAX_VALUES, "chart.values")?;
        // Less than nothing is no part of a whole.
        let parts = matches!(self.kind, ChartKind::Donut | ChartKind::Progress);
        let below = self.every_value().flatten().flatten().any(|v| *v < 0.0);
        check(!parts || !below, "chart.values")?;
        check(in_range(self.state, 0.0, MAX_STATES as f64), "chart.state")?;
        check(written(&self.first_state), "chart.states")?;
        self.number.validate()?;
        if let Some([low, high]) = self.range {
            let ends = [low, high]
                .iter()
                .all(|v| in_range(*v, -MAX_VALUE, MAX_VALUE));
            check(ends && high > low, "chart.range")?;
            check(
                self.kind != ChartKind::Progress || high > 0.0,
                "chart.range",
            )?;
        }
        check(
            self.highlight.is_none_or(|i| i < MAX_LABELS),
            "chart.highlight",
        )?;
        check(written(&self.title) && written(&self.source), "chart.title")?;
        check(
            self.style.area.is_none() && self.style.path.is_none(),
            "chart.style",
        )?;
        self.style.validate()
    }

    pub(crate) fn color(&self, index: usize) -> Rgba {
        let own = self.series.get(index).and_then(|series| series.color);
        own.unwrap_or(COLORS[index % COLORS.len()])
    }

    /// The two states around `state` and how far it is between them.
    fn between(&self, state: f64) -> (usize, usize, f64) {
        let last = self.states.len();
        let state = state.clamp(0.0, last as f64);
        let from = state.floor() as usize;
        (from, (from + 1).min(last), state.fract())
    }

    fn in_state(&self, state: usize, series: usize) -> &[Option<f64>] {
        let values = match state.checked_sub(1) {
            None => self.series.get(series).map(|series| &series.values),
            Some(at) => self
                .states
                .get(at)
                .and_then(|state| state.values.get(series)),
        };
        values.map_or(&[], Vec::as_slice)
    }

    fn state_name(&self, state: usize) -> &str {
        match state.checked_sub(1) {
            None => &self.first_state,
            Some(at) => self.states.get(at).map_or("", |state| &state.name),
        }
    }
}
