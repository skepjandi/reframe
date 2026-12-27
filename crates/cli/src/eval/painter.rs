//! A stand-in for a model that makes pictures. It paints a box with the words of the request on it, so that
//! planning and layers can be graded without a cent. How well a real model paints it does not tell.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::Duration;

use reframe_agent::engine::{Note, ToolOutput, Tools, TurnTag};
use reframe_agent::model::{Cancel, ToolCall, ToolSpec, Usage};
use reframe_core::graphic::{Graphic, Node, NodeKind, Paint, Place, TextFit};
use reframe_core::project::Made;
use reframe_core::still::Still;
use reframe_core::text::{Align, TextContent};
use reframe_core::{Project, Rgba, Ticks};
use reframe_media::{CancelToken, encode_png};
use reframe_render::{RenderOptions, Renderer};
use reframe_tools::Part;
use reframe_tools::desk::{Caller, Turn};
use serde::Deserialize;
use serde_json::{Value, json};

use super::say;

/// The name and the fields of the tool in the app, so far as it makes pictures.
const TOOL: &str = "generate_media";
/// What one picture costs at the service the app uses.
pub const CENTS: u64 = 6;
const MAKER: &str = "Stand-in";
/// Words that ask for a thing without what is around it.
const FREE: [&str; 6] = [
    "transparent",
    "see-through",
    "cut out",
    "cutout",
    "clear background",
    "no background",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wish {
    #[serde(rename = "kind")]
    _kind: Kind,
    prompt: String,
    #[serde(default)]
    shape: Shape,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Picture,
}

#[derive(Default, Deserialize)]
enum Shape {
    #[serde(rename = "16:9")]
    Wide,
    #[serde(rename = "9:16")]
    Tall,
    #[default]
    #[serde(rename = "1:1")]
    Square,
}

/// A PNG with the label in the middle. The same label has the same colour.
pub fn draw([width, height]: [u32; 2], label: &str, free: bool) -> Result<Vec<u8>, String> {
    let mut hash = DefaultHasher::new();
    label.hash(&mut hash);
    let [r, g, b, ..] = hash.finish().to_le_bytes();
    // Dark enough for white letters.
    let color = Rgba::new(40 + r % 100, 40 + g % 100, 40 + b % 100, 255);
    let (w, h) = (f64::from(width), f64::from(height));
    let edge = if free { w.min(h) * 0.04 } else { 0.0 };
    let shape = NodeKind::Rectangle {
        corner_radius: edge * 3.0,
    };
    let ground = Node {
        fill: Some(Paint::solid(color)),
        ..Node::new(shape).at(edge, edge, w - 2.0 * edge, h - 2.0 * edge)
    };
    let words = TextContent {
        size: w.min(h) / 14.0,
        align: Align::Center,
        ..TextContent::new(&label.chars().take(120).collect::<String>())
    };
    let words = Node::new(NodeKind::Text {
        content: Box::new(words),
        fit: TextFit::Shrink,
        vertical: Place::Center,
    });
    let graphic = Graphic {
        nodes: vec![ground, words.at(w * 0.15, h * 0.2, w * 0.7, h * 0.6)],
        ..Graphic::new(w, h)
    };
    let mut still = Still::new("Painted", width, height, graphic);
    still.background = Rgba::new(0, 0, 0, 0);
    let picture = still.as_project(&Project::untitled(), None);
    let options = RenderOptions {
        no_background: true,
        ..RenderOptions::default()
    };
    let renderer = Renderer::new(std::env::temp_dir(), options).map_err(say)?;
    let picture = renderer.render_frame(&picture, Ticks::ZERO).map_err(say)?;
    encode_png(&picture).map_err(say)
}

/// Makes what the arguments of the tool ask for, in `folder`.
pub fn paint(arguments: &Value, folder: &Path) -> Result<(PathBuf, Made), String> {
    let wish = Wish::deserialize(arguments).map_err(say)?;
    if wish.prompt.trim().is_empty() {
        return Err("describe the picture in `prompt`".to_owned());
    }
    let size = match wish.shape {
        Shape::Wide => [1376, 768],
        Shape::Tall => [768, 1376],
        Shape::Square => [1024, 1024],
    };
    let asked = wish.prompt.to_lowercase();
    let picture = draw(
        size,
        &wish.prompt,
        FREE.iter().any(|word| asked.contains(word)),
    )?;
    std::fs::create_dir_all(folder).map_err(say)?;
    let number = std::fs::read_dir(folder).map_err(say)?.count() + 1;
    let file = folder.join(format!("picture-{number}.png"));
    std::fs::write(&file, picture).map_err(say)?;
    let made = Made {
        by: MAKER.to_owned(),
        model: "boxes".to_owned(),
        prompt: wish.prompt,
        at: 0,
        terms: String::new(),
        how: None,
    };
    Ok((file, made))
}

/// The tools of the project, and one that paints boxes.
pub struct Painter<T> {
    pub tools: T,
    /// `None`: no tool for pictures.
    pub caller: Option<Caller>,
}

impl<T> Painter<T> {
    fn run(
        &self,
        caller: &Caller,
        turn: &TurnTag,
        wish: &Value,
        token: &CancelToken,
    ) -> Result<String, String> {
        let folder = tempdir();
        let (file, made) = paint(wish, &folder)?;
        let turn = Turn {
            name: turn.name.clone(),
            label: turn.label.clone(),
        };
        let reply = caller.bring_in(&turn, file, Some(made), token);
        let _ = std::fs::remove_dir_all(&folder);
        let reply = reply.map_err(|error| error.message)?;
        match reply.parts.first() {
            Some(Part::Text(id)) => Ok(format!(
                "made media {id}, marked as generated; it cost about ${:.2}. Look at it before you use it.",
                CENTS as f64 / 100.0
            )),
            _ => Err("it was not taken in".to_owned()),
        }
    }
}

/// A folder that nobody else has.
fn tempdir() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("reframe-painted-{}-{number}", std::process::id()))
}

impl<T: Tools> Tools for Painter<T> {
    fn specs(&self) -> Vec<ToolSpec> {
        let mut specs = self.tools.specs();
        if self.caller.is_some() {
            specs.push(ToolSpec {
                name: TOOL.to_owned(),
                description: "Makes one picture with the user's paid account and adds it to the project's media. Ask for one thing in each picture. With `transparent background` in the prompt, what is around it is see-through.".to_owned(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "kind": { "type": "string", "enum": ["picture"] },
                        "prompt": { "type": "string", "maxLength": 2000 },
                        "shape": { "type": "string", "enum": ["16:9", "9:16", "1:1"] }
                    },
                    "required": ["kind", "prompt"],
                    "additionalProperties": false
                }),
            });
        }
        specs
    }

    fn only_reads(&self, call: &ToolCall) -> bool {
        call.name != TOOL && self.tools.only_reads(call)
    }

    fn call(&self, turn: &TurnTag, call: &ToolCall, cancel: &Cancel) -> ToolOutput {
        let caller = self.caller.as_ref().filter(|_| call.name == TOOL);
        let Some(caller) = caller else {
            return self.tools.call(turn, call, cancel);
        };
        let token = CancelToken::new();
        let theirs = token.clone();
        let _hook = cancel.on_cancel(move || theirs.cancel());
        match self.run(caller, turn, &call.arguments, &token) {
            Ok(text) => ToolOutput::text(text),
            Err(reason) => ToolOutput::error(reason),
        }
    }

    fn start_skill(&self, name: &str) -> Result<String, String> {
        self.tools.start_skill(name)
    }

    fn is_over(&self) -> bool {
        self.tools.is_over()
    }

    fn others_used(&self, turn: &TurnTag) -> (Usage, Option<u64>) {
        self.tools.others_used(turn)
    }

    fn news(&self, turn: &TurnTag, wait: Duration) -> Option<Vec<Note>> {
        self.tools.news(turn, wait)
    }

    fn end_turn(&self, turn: &TurnTag) {
        self.tools.end_turn(turn);
    }
}
