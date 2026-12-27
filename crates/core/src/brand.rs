//! A brand kit: colours, type and motion that a project holds on to.
//!
//! Colours and text name a role in the kit ([`Role`], [`TypeRole`]) and also say what they are now.
//! [`bind`] runs after every operation and brings what has a role in line with the kit. So a change
//! of the kit restyles the project in one step that can be undone, a template that is added later
//! takes the colours of the project, and drawing needs no kit.

use serde::{Deserialize, Serialize};

use crate::caption::{CaptionStyle, Cue};
use crate::clip::{Clip, ClipKind};
use crate::color::{Rgba, Role};
use crate::graphic::{Node, NodeKind, Outline, Paint};
use crate::project::{Id, MAX_NAME_CHARS, Project, Timeline};
use crate::text::{BOLD, TextContent, WEIGHTS};
use crate::visual::{FieldResult, check, in_range};

pub const MAX_LOGOS: usize = 10;
/// A kit file is a page of text; anything longer is something else.
pub const MAX_KIT_BYTES: usize = 64 * 1024;
/// What WCAG AA asks for text, and for large text and signs.
pub const READABLE: f64 = 4.5;
pub const VISIBLE: f64 = 3.0;

/// The kits that come with reframe, as files anyone can copy and change.
const KITS: [(&str, &str); 8] = [
    ("studio", include_str!("../../../assets/kits/studio.json")),
    (
        "broadsheet",
        include_str!("../../../assets/kits/broadsheet.json"),
    ),
    ("poster", include_str!("../../../assets/kits/poster.json")),
    ("night", include_str!("../../../assets/kits/night.json")),
    ("chalk", include_str!("../../../assets/kits/chalk.json")),
    (
        "terminal",
        include_str!("../../../assets/kits/terminal.json"),
    ),
    ("toybox", include_str!("../../../assets/kits/toybox.json")),
    ("gallery", include_str!("../../../assets/kits/gallery.json")),
];

/// The ids of the kits that come with reframe.
pub fn kit_ids() -> impl Iterator<Item = &'static str> {
    KITS.iter().map(|(id, _)| *id)
}

pub fn kit(id: &str) -> Option<Brand> {
    let (_, text) = KITS.iter().find(|(known, _)| *known == id)?;
    Brand::parse(text.as_bytes()).ok()
}

#[derive(Debug, thiserror::Error)]
pub enum KitError {
    #[error("a brand kit has at most {MAX_KIT_BYTES} bytes")]
    TooLarge,
    #[error("this is not a brand kit: {0}")]
    Malformed(#[from] serde_json::Error),
    #[error("the brand kit has a value that is not allowed: {0}")]
    Invalid(&'static str),
}

/// The colours by role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub background: Rgba,
    /// Cards and boxes on the background.
    pub surface: Rgba,
    pub text: Rgba,
    /// Text that matters less.
    pub muted: Rgba,
    pub accent: Rgba,
}

impl Palette {
    pub fn get(&self, role: Role) -> Rgba {
        match role {
            Role::Background => self.background,
            Role::Surface => self.surface,
            Role::Text => self.text,
            Role::Muted => self.muted,
            Role::Accent => self.accent,
        }
    }
}

/// What a text is for in a kit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TypeRole {
    Heading,
    Body,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Type {
    pub family: String,
    pub weight: u16,
}

/// How things move.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Feel {
    Calm,
    #[default]
    Crisp,
    Playful,
}

/// A version of the logo, for example one for dark backgrounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Logo {
    pub name: String,
    pub asset: Id,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Brand {
    pub name: String,
    pub colors: Palette,
    pub heading: Type,
    pub body: Type,
    /// The radius of corners, in pixels of a canvas that is 1080 high.
    #[serde(default)]
    pub corner_radius: f64,
    /// The width of lines, in the same pixels.
    #[serde(default)]
    pub stroke_width: f64,
    #[serde(default)]
    pub motion: Feel,
    /// The look of new captions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captions: Option<CaptionStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logos: Vec<Logo>,
}

impl Brand {
    /// The kit as CSS variables. A page that has one of them on `:root` follows the kit.
    pub fn variables(&self) -> [(&'static str, String); 7] {
        let plain = |role| {
            let Rgba { r, g, b, .. } = self.colors.get(role);
            format!("#{r:02X}{g:02X}{b:02X}")
        };
        let font = |font: &Type| format!("\"{}\"", font.family.replace(['"', '\\'], ""));
        [
            ("--brand-background", plain(Role::Background)),
            ("--brand-surface", plain(Role::Surface)),
            ("--brand-text", plain(Role::Text)),
            ("--brand-muted", plain(Role::Muted)),
            ("--brand-accent", plain(Role::Accent)),
            ("--font-heading", font(&self.heading)),
            ("--font-body", font(&self.body)),
        ]
    }
}

fn named(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.contains('\0')
}

impl Brand {
    pub fn get(&self, role: TypeRole) -> &Type {
        match role {
            TypeRole::Heading => &self.heading,
            TypeRole::Body => &self.body,
        }
    }

    /// Reads a kit file, from anyone. Logos are pictures of a project, so a file has none.
    pub fn parse(data: &[u8]) -> Result<Brand, KitError> {
        if data.len() > MAX_KIT_BYTES {
            return Err(KitError::TooLarge);
        }
        let brand: Brand = serde_json::from_slice(data)?;
        brand.validate().map_err(KitError::Invalid)?;
        check(brand.logos.is_empty(), "brand.logos").map_err(KitError::Invalid)?;
        Ok(brand)
    }

    /// Colours of the kit that are hard to read on its background or surface, with how far apart
    /// they are.
    pub fn hard_to_read(&self) -> Vec<(Role, Role, f64)> {
        let on = [Role::Background, Role::Surface];
        let signs = [
            (Role::Text, READABLE),
            (Role::Muted, READABLE),
            (Role::Accent, VISIBLE),
        ];
        let pairs = signs.iter().flat_map(|sign| on.map(|on| (sign, on)));
        pairs
            .map(|((role, least), on)| {
                let contrast = self.colors.get(*role).contrast(self.colors.get(on));
                (*role, on, contrast, *least)
            })
            .filter(|(.., contrast, least)| contrast < least)
            .map(|(role, on, contrast, _)| (role, on, contrast))
            .collect()
    }

    pub fn validate(&self) -> FieldResult {
        check(named(&self.name), "brand.name")?;
        for role in Role::ALL {
            let color = self.colors.get(role);
            check(color.role.is_none() && color.a == 255, "brand.colors")?;
        }
        for font in [&self.heading, &self.body] {
            check(named(&font.family), "brand.family")?;
            check(WEIGHTS.contains(&font.weight), "brand.weight")?;
        }
        check(
            in_range(self.corner_radius, 0.0, 500.0),
            "brand.corner_radius",
        )?;
        check(
            in_range(self.stroke_width, 0.0, 100.0),
            "brand.stroke_width",
        )?;
        if let Some(style) = &self.captions {
            style.validate()?;
        }
        check(self.logos.len() <= MAX_LOGOS, "brand.logos")?;
        check(
            self.logos.iter().all(|logo| named(&logo.name)),
            "brand.logos",
        )
    }
}

/// Brings everything with a role in line with the kit of the project.
pub(crate) fn bind(project: &mut Project) {
    let Some(mut brand) = project.brand.take() else {
        return;
    };
    if let Some(mut style) = brand.captions.take() {
        of_captions(&mut style, &brand);
        brand.captions = Some(style);
    }
    of_timeline(&mut project.timeline, &brand);
    for still in &mut project.stills {
        color(&mut still.background, &brand);
        of_clip(&mut still.clip, &brand);
    }
    let sets = project
        .captions
        .sets
        .iter_mut()
        .flat_map(|set| &mut set.cues);
    for cue in project.captions.cues.iter_mut().chain(sets) {
        of_cue(cue, &brand);
    }
    project.brand = Some(brand);
}

fn color(color: &mut Rgba, brand: &Brand) {
    if let Some(role) = color.role {
        let kit = brand.colors.get(role);
        (color.r, color.g, color.b) = (kit.r, kit.g, kit.b);
    }
}

fn paint(paint: &mut Paint, brand: &Brand) {
    if let Paint::Solid { color: solid } = paint {
        color(solid, brand);
    }
    for stop in paint.stops_mut().into_iter().flatten() {
        color(&mut stop.color, brand);
    }
}

fn outline(line: &mut Outline, brand: &Brand) {
    paint(&mut line.paint, brand);
}

fn of_text(text: &mut TextContent, brand: &Brand) {
    if let Some(role) = text.role {
        let font = brand.get(role);
        if text.font_family != font.family {
            text.font_family.clone_from(&font.family);
        }
        text.weight = font.weight;
    }
    let spans = text.spans.iter_mut();
    let spans = spans.flat_map(|s| {
        s.color
            .iter_mut()
            .chain(s.highlight.iter_mut().map(|b| &mut b.color))
    });
    let lines = text.stroke.iter_mut().chain(&mut text.outlines);
    std::iter::once(&mut text.color)
        .chain(spans)
        .chain(lines.map(|line| &mut line.color))
        .chain(text.shadow.iter_mut().map(|shadow| &mut shadow.color))
        .chain(text.background.iter_mut().map(|behind| &mut behind.color))
        .for_each(|own| color(own, brand));
    if let Some(fill) = &mut text.fill {
        paint(fill, brand);
    }
}

fn of_node(node: &mut Node, brand: &Brand) {
    match &mut node.kind {
        NodeKind::Text { content, .. } => of_text(content, brand),
        NodeKind::Chart { chart } => {
            of_text(&mut chart.style, brand);
            let own = chart.series.iter_mut().filter_map(|s| s.color.as_mut());
            own.for_each(|own| color(own, brand));
        }
        NodeKind::Particles(particles) => {
            let own = particles.colors.iter_mut();
            own.for_each(|own| color(own, brand));
        }
        NodeKind::Painting { strokes } => {
            let own = strokes
                .iter_mut()
                .filter_map(|stroke| stroke.color.as_mut());
            own.for_each(|own| color(own, brand));
        }
        _ => {}
    }
    if let Some(shadow) = &mut node.shadow {
        color(&mut shadow.color, brand);
    }
    if let Some(fill) = &mut node.fill {
        paint(fill, brand);
    }
    if let Some(stroke) = &mut node.stroke {
        outline(stroke, brand);
    }
    for coat in &mut node.fills {
        paint(&mut coat.look, brand);
    }
    for coat in &mut node.strokes {
        outline(&mut coat.look, brand);
    }
}

fn of_clip(clip: &mut Clip, brand: &Brand) {
    match &mut clip.kind {
        ClipKind::Text(content) => of_text(content, brand),
        ClipKind::Graphic(graphic) => graphic.visit_mut(&mut |node| of_node(node, brand)),
        ClipKind::Compound { timeline } => of_timeline(timeline, brand),
        ClipKind::Page(page) => {
            if let Some(branded) = page.branded(brand) {
                **page = branded;
            }
        }
        _ => {}
    }
    for track in clip.keyframes.values_mut() {
        track.colors_mut().for_each(|own| color(own, brand));
    }
}

fn of_timeline(timeline: &mut Timeline, brand: &Brand) {
    // Sound has no colours.
    let tracks = timeline.overlay.iter_mut().chain([&mut timeline.main]);
    for clip in tracks.flat_map(|track| &mut track.clips) {
        of_clip(clip, brand);
    }
}

fn of_captions(style: &mut CaptionStyle, brand: &Brand) {
    if let Some(role) = style.role {
        let font = brand.get(role);
        if style.font_family != font.family {
            style.font_family.clone_from(&font.family);
        }
        style.bold = font.weight >= BOLD;
    }
    let others = style
        .outline_color
        .iter_mut()
        .chain(&mut style.highlight_color);
    std::iter::once(&mut style.color)
        .chain(others)
        .for_each(|own| color(own, brand));
}

fn of_cue(cue: &mut Cue, brand: &Brand) {
    if let Some(style) = &mut cue.style {
        of_captions(style, brand);
    }
}
