//! Scenes in HTML and CSS by chat. A model writes a page once; every later edit names an element, so
//! that a colour does not cost the whole page again and nothing else changes by accident.

use reframe_core::graphic::Fit;
use reframe_core::page::Page;
use reframe_core::{Clip, ClipKind, Id, Operation, Project};
use reframe_html::check;
use reframe_html::edit::{
    self, Spot, element, with_attribute, with_first_styles, with_inserted, with_rule, with_styles,
    with_words,
};
use reframe_session::state::EditorState;
use reframe_session::templates::shown_controls;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::edit::Ref;
use crate::error::{Result, ToolError};
use crate::graphic::Done;
use crate::read::id;
use crate::time::Time;

/// Mistakes that are told at once.
const MOST_PROBLEMS: usize = 12;
/// Elements that are told about after an edit.
const MOST_TOLD: usize = 80;

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPage {
    /// A few words for the user
    pub label: String,
    pub base_revision: u64,
    /// A page to change; else a new one from `html`
    pub clip: Option<Ref>,
    pub at: Option<Time>,
    /// Else as long as it moves
    pub duration: Option<Time>,
    /// The whole page, with `<meta name="size" content="1920x1080">`
    pub html: Option<String>,
    pub edits: Option<Vec<PageEdit>>,
    /// Makes a graphic of the page in `clip`, for `edit_graphic`. It no longer lays itself out
    pub to_graphic: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct PageEdit {
    /// `text`: other words. `style`, `attribute`: one `name` of the element. `rule`: `name` is a selector, `@keyframes x` or `:root`, `value` its lines. `replace`: HTML in its place. The others: HTML next to or in it
    #[serde(rename = "do")]
    pub what: Do,
    /// Its `id` or `data-control`; for all but `rule`
    pub element: Option<String>,
    pub name: Option<String>,
    /// Without it the thing goes
    pub value: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(inline)]
pub enum Do {
    Text,
    Style,
    Attribute,
    Rule,
    Replace,
    Before,
    After,
    First,
    Last,
}

/// The checked page, or everything that is wrong with it.
fn checked(html: &str) -> Result<reframe_html::Page> {
    check(html).map_err(|problems| {
        let first = problems.iter().take(MOST_PROBLEMS);
        let mut lines: Vec<String> = first.map(ToString::to_string).collect();
        if problems.len() > MOST_PROBLEMS {
            lines.push(format!("and {} more", problems.len() - MOST_PROBLEMS));
        }
        ToolError::invalid(lines.join("\n"))
    })
}

fn found(html: &str, name: &str) -> Result<std::ops::Range<usize>> {
    let page = checked(html)?;
    element(html, &page, name).ok_or_else(|| {
        let ids = page.elements.iter().map(|element| element.id.as_str());
        let names = page.texts.iter().map(|text| text.name.as_str());
        ToolError::unknown("element", name, ids.chain(names)).at("element")
    })
}

fn change(html: &str, edit: &PageEdit) -> Result<String> {
    let given = |field: &'static str, value: &Option<String>| {
        let missing = || ToolError::invalid(format!("this edit needs `{field}`")).at(field);
        value.clone().ok_or_else(missing)
    };
    let value = edit.value.as_deref();
    if edit.what == Do::Rule {
        let selector = given("name", &edit.name)?;
        return Ok(with_rule(html, &selector, value.unwrap_or_default()));
    }
    let element = given("element", &edit.element)?;
    let at = found(html, &element)?;
    let next_to = |spot| -> Result<Option<String>> {
        let new = given("value", &edit.value)?;
        Ok(with_inserted(html, &at, spot, &new))
    };
    let made = match edit.what {
        Do::Text => with_words(html, &at, value.unwrap_or_default()),
        Do::Style => {
            let line = (given("name", &edit.name)?, edit.value.clone());
            with_styles(html, &at, &[line])
        }
        Do::Attribute => with_attribute(html, &at, &given("name", &edit.name)?, value),
        Do::Replace | Do::Rule => Some(edit::replaced(html, at, value.unwrap_or_default())),
        Do::Before => next_to(Spot::Before)?,
        Do::After => next_to(Spot::After)?,
        Do::First => next_to(Spot::First)?,
        Do::Last => next_to(Spot::Last)?,
    };
    made.ok_or_else(|| {
        let reason = format!("{element:?} is an element that holds nothing");
        ToolError::invalid(reason).at("element")
    })
}

/// Declares the variables of the brand kit that the page uses.
fn with_brand(project: &Project, html: String, notes: &mut Vec<String>) -> Result<String> {
    let page = checked(&html)?;
    let is_open = |name: &str| {
        let used = html.split("var(").skip(1);
        let mut used = used.map(|rest| rest.trim_start());
        used.any(|rest| rest.starts_with(name)) && page.values.iter().all(|one| one.name != name)
    };
    let kit = project.brand.as_ref().map(|brand| brand.variables());
    let Some(kit) = kit else {
        if ["--brand-", "--font-heading", "--font-body"]
            .into_iter()
            .any(is_open)
        {
            notes.push("the project has no brand kit; say on :root what --brand-… and --font-… are, or set a kit".to_owned());
        }
        return Ok(html);
    };
    let lines = kit.iter().filter(|(name, _)| is_open(name));
    let lines: Vec<String> = lines
        .map(|(name, value)| format!("{name}: {value};"))
        .collect();
    match lines.is_empty() {
        true => Ok(html),
        false => Ok(with_first_styles(
            &html,
            &format!(":root {{ {} }}", lines.join(" ")),
        )),
    }
}

fn page_of(state: &EditorState, clip: Id) -> Result<&Page> {
    match state.project().clip(clip).map(|clip| &clip.kind) {
        Some(ClipKind::Page(page)) => Ok(page),
        Some(_) => Err(ToolError::invalid("this clip is no HTML page").at("clip")),
        None => {
            let tracks = state.project().timeline.tracks();
            let pages = tracks.flat_map(|(track, _)| &track.clips);
            let pages = pages.filter(|clip| matches!(clip.kind, ClipKind::Page(_)));
            let pages = pages.map(|page| page.id.to_string());
            Err(ToolError::unknown("page", &clip.to_string(), pages).at("clip"))
        }
    }
}

pub fn run(state: &mut EditorState, args: &EditPage) -> Result<Done> {
    let mut notes = Vec::new();
    let known = args.clip.as_ref().map(|clip| id(clip, "clip"));
    let known = known.transpose()?;
    let mut html = match (known, &args.html) {
        (_, Some(html)) => html.clone(),
        (Some(clip), None) => page_of(state, clip)?.html().to_owned(),
        (None, None) => {
            let reason = "give the `clip` to change, or `html` for a new page";
            return Err(ToolError::invalid(reason).at("html"));
        }
    };
    checked(&html).map_err(|error| error.at("html"))?;
    for (index, edit) in args.edits.iter().flatten().enumerate() {
        let done = change(&html, edit);
        // A change may be the first of two that belong together, but no page is wrong in between.
        html = done
            .and_then(|html| checked(&html).map(|_| html))
            .map_err(|error| ToolError {
                edit: Some(index + 1),
                ..error
            })?;
    }
    let html = with_brand(state.project(), html, &mut notes)?;
    let clip = match known {
        Some(clip) => {
            page_of(state, clip)?;
            let fit = None;
            state.apply(Operation::SetPage { clip, html, fit })?;
            if args.duration.is_some() || args.at.is_some() {
                let reason =
                    "`at` and `duration` are for a new page; use `move` and `trim` of apply_edits";
                return Err(ToolError::invalid(reason).at("at"));
            }
            clip
        }
        None => new(state, args, &html)?,
    };
    if args.to_graphic == Some(true) {
        let done = state.page_to_layers(Some(clip))?;
        let told = done.data["notes"].as_array();
        let told = told.into_iter().flatten().filter_map(Value::as_str);
        notes.extend(told.map(str::to_owned));
    }
    Ok(Done { clip, notes })
}

fn new(state: &mut EditorState, args: &EditPage, html: &str) -> Result<Id> {
    let page = checked(html)?;
    let canvas = &state.project().canvas;
    let rate = canvas.frame_rate;
    let shape = f64::from(canvas.width) / f64::from(canvas.height);
    let covers = (f64::from(page.width) / f64::from(page.height) / shape - 1.0).abs() < 0.02;
    let time = |time: &Option<Time>, field: &str| {
        let time = time.as_ref().map(|time| time.ticks(rate));
        time.transpose().map_err(|error| error.at(field))
    };
    let at = time(&args.at, "at")?;
    let at = at.ok_or_else(|| ToolError::invalid("say when it begins").at("at"))?;
    let duration = time(&args.duration, "duration")?;
    let made = state.add_page(html, None, !covers, Some(at), duration)?;
    let mut made = made.created.into_iter().map(Id);
    let clip = made.find(|id| state.project().clip(*id).is_some());
    clip.ok_or_else(|| ToolError::not_now("the page could not be placed"))
}

/// What a page is made of, for an answer.
pub fn parts(clip: &Clip) -> Value {
    let ClipKind::Page(page) = &clip.kind else {
        return Value::Null;
    };
    let mut told = json!({ "own_shape": page.fit == Fit::Own });
    match page.checked() {
        Ok(read) => {
            let ids = read.elements.iter().take(MOST_TOLD);
            told["size"] = json!([read.width, read.height]);
            told["moves_for"] = json!(read.seconds);
            told["elements"] = ids.map(|element| element.id.as_str()).collect();
            told["controls"] = shown_controls(&clip.kind.controls());
        }
        Err(_) => told["not_shown"] = page.problem().into(),
    }
    told
}
