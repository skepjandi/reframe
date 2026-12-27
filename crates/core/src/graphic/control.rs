//! Controls: the few things of a graphic that are meant to be changed, by name.
//!
//! A control points at fields of nodes and has no value of its own. Using it changes those fields
//! and nothing else, so it can never undo what was changed by hand, and it always shows what is
//! really there.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::device::Screen;
use super::{Graphic, Node, NodeKind};
use crate::color::Rgba;
use crate::op::OpError;
use crate::project::{Id, MAX_NAME_CHARS};
use crate::visual::{FieldResult, check, is_default};

pub const MAX_CONTROLS: usize = 40;
pub const MAX_TARGETS: usize = 40;
pub const MAX_OPTIONS: usize = 40;
const MAX_POINTER: usize = 200;

/// A field of a node, as in the project file: `/kind/content/text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub node: Id,
    /// A JSON pointer (RFC 6901).
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Setting {
    #[serde(flatten)]
    pub target: Target,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub name: String,
    pub set: Vec<Setting>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ControlKind {
    Text {},
    /// Texts on lines of their own.
    List {},
    Number {
        min: f64,
        max: f64,
    },
    Color {},
    /// A picture of the project, or none.
    Image {},
    Toggle {},
    Choice {
        options: Vec<Choice>,
    },
    /// The numbers of a chart, as CSV.
    Table {},
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub name: String,
    pub kind: ControlKind,
    /// All get the same value. Choices name theirs with every option.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    /// A fact, such as a price or a person's name. Whoever fills it in has to know it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub fact: bool,
}

impl Control {
    pub fn new(name: impl Into<String>, kind: ControlKind, node: Id, field: &str) -> Control {
        Control {
            name: name.into(),
            kind,
            targets: vec![Target {
                node,
                field: field.to_owned(),
            }],
            fact: false,
        }
    }

    fn every_target(&mut self) -> impl Iterator<Item = &mut Target> {
        let options = match &mut self.kind {
            ControlKind::Choice { options } => options.as_mut_slice(),
            _ => &mut [],
        };
        let set = options.iter_mut().flat_map(|option| &mut option.set);
        self.targets.iter_mut().chain(set.map(|s| &mut s.target))
    }

    fn validate(&self) -> FieldResult {
        let named = |name: &str| {
            !name.trim().is_empty()
                && name.chars().count() <= MAX_NAME_CHARS
                && !name.contains('\0')
        };
        let pointer = |target: &Target| {
            // Ids and the shape of the tree are not for controls.
            let field = &target.field;
            field.len() <= MAX_POINTER
                && field.starts_with('/')
                && !field.starts_with("/id")
                && !field.starts_with("/matte")
                && !field.contains("/children")
        };
        check(named(&self.name), "control.name")?;
        check(self.targets.len() <= MAX_TARGETS, "control.targets")?;
        check(self.targets.iter().all(pointer), "control.field")?;
        match &self.kind {
            ControlKind::Number { min, max } => {
                let ends = min.is_finite() && max.is_finite() && min < max;
                check(ends, "control.range")
            }
            ControlKind::Choice { options } => {
                check(
                    !options.is_empty() && options.len() <= MAX_OPTIONS,
                    "control.options",
                )?;
                check(options.iter().all(|o| named(&o.name)), "control.options")?;
                let few = options.iter().all(|o| o.set.len() <= MAX_TARGETS);
                let good = options
                    .iter()
                    .flat_map(|o| &o.set)
                    .all(|s| pointer(&s.target));
                check(few && good, "control.options")
            }
            _ => Ok(()),
        }
    }
}

fn wrong(control: &Control, why: impl std::fmt::Display) -> OpError {
    OpError::BadControl {
        name: control.name.clone(),
        why: why.to_string(),
    }
}

/// The value at a field, or `null` for one that is at its default and not written.
fn read(node: &Node, field: &str) -> Value {
    let all = serde_json::to_value(node).unwrap_or_default();
    all.pointer(field).cloned().unwrap_or_default()
}

/// Puts a value at a field. A field that is not written because it is at its default is added; the
/// place it is in must be there.
fn write(node: &mut Node, field: &str, value: &Value) -> Result<(), String> {
    if let (NodeKind::Text { content, .. }, "/kind/content/text", Value::String(text)) =
        (&mut node.kind, field, value)
    {
        // The looks of single words stay on them.
        content.set_text(text);
        return Ok(());
    }
    let mut all = serde_json::to_value(&*node).map_err(|e| e.to_string())?;
    let (place, name) = field.rsplit_once('/').ok_or("no such field")?;
    let name = name.replace("~1", "/").replace("~0", "~");
    match all.pointer_mut(place) {
        Some(Value::Object(fields)) => {
            fields.insert(name, value.clone());
        }
        Some(Value::Array(items)) => {
            let at: usize = name.parse().map_err(|_| "no such field")?;
            *items.get_mut(at).ok_or("no such field")? = value.clone();
        }
        _ => return Err("no such field".to_owned()),
    }
    let mut changed: Node = serde_json::from_value(all).map_err(|e| e.to_string())?;
    if changed.id != node.id {
        return Err("a node keeps its id".to_owned());
    }
    std::mem::swap(node, &mut changed);
    Ok(())
}

impl Graphic {
    pub fn control(&self, name: &str) -> Option<&Control> {
        self.controls.iter().find(|control| control.name == name)
    }

    /// Every control with what it stands at.
    pub fn controls_now(&self) -> Vec<(Control, Value)> {
        let controls = self.controls.iter();
        controls
            .map(|control| (control.clone(), self.control_value(control)))
            .collect()
    }

    /// What a control stands at: a text, a list of texts, a number, a colour, an asset or `null`, on
    /// or off, the name of a choice or `null` when what is there is none of them, or a table.
    pub fn control_value(&self, control: &Control) -> Value {
        let at = |target: &Target| self.node(target.node).map(|node| read(node, &target.field));
        // Fields at their default are not written, so what is there is found by trying.
        let already = |target: &Target, value: &Value| {
            self.node(target.node).is_some_and(|node| {
                let mut same = node.clone();
                write(&mut same, &target.field, value).is_ok() && same == *node
            })
        };
        if let ControlKind::Choice { options } = &control.kind {
            let mut options = options.iter();
            let now = options.find(|o| o.set.iter().all(|s| already(&s.target, &s.value)));
            return now.map_or(Value::Null, |option| option.name.as_str().into());
        }
        let Some(first) = control.targets.first() else {
            return Value::Null;
        };
        let value = at(first).unwrap_or_default();
        match &control.kind {
            ControlKind::List {} => match value.as_str() {
                Some(text) if !text.is_empty() => text.split('\n').collect(),
                _ => json!([]),
            },
            ControlKind::Image {} => match value.as_u64() {
                Some(0) | None => Value::Null,
                Some(asset) => asset.into(),
            },
            ControlKind::Number { .. } if value.is_null() => {
                let mut usual = [json!(0.0), json!(1.0)].into_iter();
                usual
                    .find(|value| already(first, value))
                    .unwrap_or_default()
            }
            ControlKind::Toggle {} => value.as_bool().unwrap_or(false).into(),
            ControlKind::Table {} => match self.node(first.node).map(|node| &node.kind) {
                Some(NodeKind::Chart { chart }) => {
                    super::chart::write_table(&chart.labels, &chart.series).into()
                }
                _ => Value::Null,
            },
            _ => value,
        }
    }

    /// Changes the fields a control points at.
    pub fn set_control(&mut self, name: &str, value: &Value) -> Result<(), OpError> {
        let control = self.control(name).cloned();
        let control = control.ok_or_else(|| OpError::MissingControl(name.to_owned()))?;
        let mut settings: Vec<Setting> = Vec::new();
        let new = match &control.kind {
            ControlKind::Text {} => value.as_str().map(Value::from),
            ControlKind::List {} => value.as_array().and_then(|items| {
                let lines: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
                // A line that breaks would be two.
                let lines = lines?
                    .into_iter()
                    .map(|line| line.replace(['\n', '\r'], " "));
                Some(lines.collect::<Vec<_>>().join("\n").into())
            }),
            ControlKind::Number { min, max } => {
                let number = value.as_f64().filter(|v| v.is_finite());
                number.map(|v| v.clamp(*min, *max).into())
            }
            ControlKind::Color {} => {
                let color = value.as_str().and_then(|text| text.parse::<Rgba>().ok());
                color.map(|color| color.to_string().into())
            }
            ControlKind::Image {} => match value {
                Value::Null => Some(0.into()),
                other => other.as_u64().map(Value::from),
            },
            ControlKind::Toggle {} => value.as_bool().map(Value::from),
            ControlKind::Choice { options } => {
                let option = options.iter().find(|o| value.as_str() == Some(&o.name));
                if let Some(option) = option {
                    settings.clone_from(&option.set);
                }
                option.map(|_| Value::Null)
            }
            ControlKind::Table {} => {
                let Some(text) = value.as_str() else {
                    return Err(wrong(&control, "it takes a table as text"));
                };
                return self.set_table(&control, text);
            }
        };
        let Some(new) = new else {
            return Err(wrong(&control, format!("it does not take {value}")));
        };
        settings.extend(control.targets.iter().map(|target| Setting {
            target: target.clone(),
            value: new.clone(),
        }));
        for setting in &settings {
            let node = self.node_mut(setting.target.node);
            let node = node.ok_or(OpError::MissingNode(setting.target.node))?;
            write(node, &setting.target.field, &setting.value).map_err(|e| wrong(&control, e))?;
        }
        Ok(())
    }

    fn set_table(&mut self, control: &Control, text: &str) -> Result<(), OpError> {
        let (labels, series) = super::chart::parse_table(text).map_err(|e| wrong(control, e))?;
        for target in &control.targets {
            let node = self.node_mut(target.node);
            let node = node.ok_or(OpError::MissingNode(target.node))?;
            let NodeKind::Chart { chart } = &mut node.kind else {
                return Err(wrong(control, "it is not on a chart"));
            };
            chart.set_table(labels.clone(), series.clone());
        }
        Ok(())
    }

    fn node_mut(&mut self, id: Id) -> Option<&mut Node> {
        let mut found = None;
        fn find<'n>(nodes: &'n mut [Node], id: Id, found: &mut Option<&'n mut Node>) {
            for node in nodes {
                if found.is_some() {
                    return;
                }
                if node.id == id {
                    *found = Some(node);
                } else if let Some(children) = node.children_mut() {
                    find(children, id, found);
                }
            }
        }
        find(&mut self.nodes, id, &mut found);
        found
    }

    /// Controls for everything that is usually changed: words, pictures and numbers of charts.
    pub fn suggested_controls(&self) -> Vec<Control> {
        let mut controls: Vec<Control> = Vec::new();
        self.visit(&mut |node| {
            let (kind, field, about) = match &node.kind {
                NodeKind::Text { .. } => (ControlKind::Text {}, "/kind/content/text", "Text"),
                NodeKind::Image { .. } => (ControlKind::Image {}, "/kind/asset", "Picture"),
                NodeKind::Chart { .. } => (ControlKind::Table {}, "/kind/chart", "Numbers"),
                NodeKind::Device(device) if matches!(device.screen, Some(Screen::Media { .. })) => {
                    (ControlKind::Image {}, "/kind/screen/asset", "Screen")
                }
                _ => return,
            };
            let base = if node.name.is_empty() {
                about
            } else {
                &node.name
            };
            let used = |name: &str| controls.iter().any(|control| control.name == name);
            let mut name = base.to_owned();
            let mut next = 2;
            while used(&name) {
                name = format!("{base} {next}");
                next += 1;
            }
            if controls.len() < MAX_CONTROLS {
                controls.push(Control::new(name, kind, node.id, field));
            }
        });
        controls
    }

    pub(super) fn validate_controls(&self) -> FieldResult {
        check(self.controls.len() <= MAX_CONTROLS, "graphic.controls")?;
        let mut names: Vec<&str> = self.controls.iter().map(|c| c.name.as_str()).collect();
        names.sort_unstable();
        check(
            names.windows(2).all(|pair| pair[0] != pair[1]),
            "control.name",
        )?;
        self.controls.iter().try_for_each(Control::validate)
    }

    /// Points the controls at the nodes' new ids.
    pub(crate) fn rename_targets(&mut self, renames: &BTreeMap<Id, Id>) {
        for target in self.controls.iter_mut().flat_map(Control::every_target) {
            if let Some(fresh) = renames.get(&target.node) {
                target.node = *fresh;
            }
        }
    }

    /// Forgets targets that are gone, and controls that have none left.
    pub(crate) fn tidy_controls(&mut self) {
        let mut controls = std::mem::take(&mut self.controls);
        let there = |target: &Target| self.node(target.node).is_some();
        for control in &mut controls {
            control.targets.retain(there);
            if let ControlKind::Choice { options } = &mut control.kind {
                for option in options.iter_mut() {
                    option.set.retain(|setting| there(&setting.target));
                }
            }
        }
        controls.retain(|control| match &control.kind {
            ControlKind::Choice { options } => options.iter().any(|o| !o.set.is_empty()),
            _ => !control.targets.is_empty(),
        });
        self.controls = controls;
    }
}
