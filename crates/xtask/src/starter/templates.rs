//! The template pack: plain `Template` files (core's own format — a validated project plus
//! named slots), text-only so applying one never needs media on disk. Each template is
//! validated here before it is written.

use reframe_core::template::{Slot, SlotKind, Template};
use reframe_core::text::{Align, TextContent};
use reframe_core::{Canvas, Clip, ClipKind, FrameRate, Id, Project, TICKS_PER_SECOND, Ticks};

use crate::error::XtaskError;

pub struct TemplateFile {
    pub key: &'static str,
    pub name: &'static str,
    pub template: Template,
}

fn secs(seconds: i64) -> Ticks {
    Ticks(seconds * TICKS_PER_SECOND)
}

/// A 1920x1080 30 fps project.
fn base(name: &str) -> Result<Project, XtaskError> {
    Project::new(name, Canvas::new(1920, 1080, FrameRate::FPS_30))
        .map_err(|e| XtaskError::Starter(format!("template project {name:?}: {e}")))
}

/// Text settings shared by the generated plain-data templates.
struct TextLayout {
    size: f64,
    align: Align,
    x: f64,
    y: f64,
    start: Ticks,
    duration: Ticks,
}

/// Adds an overlay track with one text clip; returns the clip id.
fn text_clip(project: &mut Project, words: &str, layout: TextLayout) -> Id {
    let mut content = TextContent::new(words);
    content.size = layout.size;
    content.align = layout.align;
    let id = project.alloc_id();
    let mut clip = Clip::new(
        id,
        ClipKind::Text(Box::new(content)),
        layout.start,
        layout.duration,
        Ticks::ZERO,
    );
    clip.transform.position_x = layout.x;
    clip.transform.position_y = layout.y;
    let mut track = reframe_core::Track::new(project.alloc_id());
    track.clips = vec![clip];
    project.timeline.overlay.push(track);
    id
}

fn slot(name: &str, clip: Id) -> Slot {
    Slot {
        name: name.to_owned(),
        clip,
        kind: SlotKind::Text,
    }
}

fn finish(name: &str, project: Project, slots: Vec<Slot>) -> Result<Template, XtaskError> {
    let template = Template {
        name: name.to_owned(),
        project,
        slots,
    };
    template
        .validate()
        .map_err(|e| XtaskError::Starter(format!("template {name:?}: {e}")))?;
    Ok(template)
}

/// A centred title over a subtitle, both replaceable.
fn title_centre() -> Result<Template, XtaskError> {
    let mut project = base("Title centre")?;
    let title = text_clip(
        &mut project,
        "YOUR TITLE",
        TextLayout {
            size: 110.0,
            align: Align::Center,
            x: 0.0,
            y: -60.0,
            start: secs(0),
            duration: secs(4),
        },
    );
    let subtitle = text_clip(
        &mut project,
        "A Reframe project",
        TextLayout {
            size: 44.0,
            align: Align::Center,
            x: 0.0,
            y: 90.0,
            start: secs(1),
            duration: secs(3),
        },
    );
    finish(
        "Title centre",
        project,
        vec![slot("title", title), slot("subtitle", subtitle)],
    )
}

/// A name and role in the lower left corner.
fn lower_third() -> Result<Template, XtaskError> {
    let mut project = base("Lower third")?;
    let name = text_clip(
        &mut project,
        "Presenter name",
        TextLayout {
            size: 64.0,
            align: Align::Left,
            x: -420.0,
            y: 330.0,
            start: secs(0),
            duration: secs(5),
        },
    );
    let role = text_clip(
        &mut project,
        "Their role or handle",
        TextLayout {
            size: 38.0,
            align: Align::Left,
            x: -420.0,
            y: 410.0,
            start: secs(0),
            duration: secs(5),
        },
    );
    finish(
        "Lower third",
        project,
        vec![slot("name", name), slot("role", role)],
    )
}

/// A closing card.
fn end_card() -> Result<Template, XtaskError> {
    let mut project = base("End card")?;
    let thanks = text_clip(
        &mut project,
        "Thanks for watching",
        TextLayout {
            size: 96.0,
            align: Align::Center,
            x: 0.0,
            y: 0.0,
            start: secs(0),
            duration: secs(3),
        },
    );
    let call = text_clip(
        &mut project,
        "Follow for more",
        TextLayout {
            size: 40.0,
            align: Align::Center,
            x: 0.0,
            y: 120.0,
            start: secs(0),
            duration: secs(3),
        },
    );
    finish(
        "End card",
        project,
        vec![slot("thanks", thanks), slot("call to action", call)],
    )
}

pub fn templates() -> Result<Vec<TemplateFile>, XtaskError> {
    Ok(vec![
        TemplateFile {
            key: "title-centre",
            name: "Title centre",
            template: title_centre()?,
        },
        TemplateFile {
            key: "lower-third",
            name: "Lower third",
            template: lower_third()?,
        },
        TemplateFile {
            key: "end-card",
            name: "End card",
            template: end_card()?,
        },
    ])
}

/// Pretty JSON for the file, only after the template validated.
pub fn json_bytes(file: &TemplateFile) -> Result<String, XtaskError> {
    file.template
        .validate()
        .map_err(|e| XtaskError::Starter(format!("template {}: {e}", file.key)))?;
    serde_json::to_string_pretty(&file.template)
        .map_err(|e| XtaskError::Starter(format!("template {}: {e}", file.key)))
}
