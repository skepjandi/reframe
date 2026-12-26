//! Checks made before an SVG is read: refuse what would load other files, run code or copy itself
//! without end, and count the parts so the reader stays within its limits.

use crate::VectorError;
use std::borrow::Cow;
use std::collections::HashMap;
use usvg::roxmltree::{Document, Node, ParsingOptions};

/// Elements in the whole file.
const MAX_ELEMENTS: usize = 20_000;
/// How deep elements may nest.
const MAX_DEPTH: usize = 64;
/// Elements a `use` may copy, all `use` elements together.
const MAX_COPIED: usize = 200_000;
/// Nodes of the XML tree, as roxmltree counts them.
const MAX_XML_NODES: u32 = 400_000;

/// What the reader needs to know before it starts.
#[derive(Debug, Default)]
pub struct Scan {
    /// There is animation, which is not kept.
    pub animated: bool,
}

/// Without a line such as `<!DOCTYPE svg PUBLIC "…" "…">`, which Illustrator and others write. It only names
/// the version of SVG, and nothing is loaded for it. One with definitions of its own (`[…]`) stays, and the
/// file is refused.
pub fn without_plain_doctype(text: &str) -> Cow<'_, str> {
    let Some((before, rest)) = text.split_once("<!DOCTYPE") else {
        return Cow::Borrowed(text);
    };
    let Some((named, after)) = rest.split_once('>') else {
        return Cow::Borrowed(text);
    };
    let of_svg = named.split_whitespace().next() == Some("svg");
    match of_svg && !named.contains(['[', '<']) {
        true => Cow::Owned([before, after].concat()),
        false => Cow::Borrowed(text),
    }
}

/// # Errors
/// [`VectorError::Refused`] for what would load or run something, [`VectorError::TooMuch`] for a
/// limit, [`VectorError::NotReadable`] for text that is not XML.
/// With `media`, pictures may name files of the project.
pub fn check(text: &str, media: bool) -> Result<Scan, VectorError> {
    // roxmltree refuses DTDs too; saying so first tells the user the real reason.
    if text.contains("<!DOCTYPE") {
        return Err(VectorError::Refused("document type definitions"));
    }
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, options)
        .map_err(|_| VectorError::NotReadable("the XML is broken or too large"))?;

    let mut scan = Scan::default();
    let mut elements = 0usize;
    for node in doc.descendants().filter(|n| n.is_element()) {
        elements += 1;
        if elements > MAX_ELEMENTS {
            return Err(VectorError::TooMuch("too many shapes and groups"));
        }
        // take() keeps this cheap even for a broken, very deep file.
        if node.ancestors().take(MAX_DEPTH + 2).count() > MAX_DEPTH + 1 {
            return Err(VectorError::TooMuch("nested too deeply"));
        }
        check_element(node, media, &mut scan)?;
    }
    check_copies(&doc)?;
    Ok(scan)
}

fn check_element(node: Node, media: bool, scan: &mut Scan) -> Result<(), VectorError> {
    let name = node.tag_name().name();
    match name {
        "script" => return Err(VectorError::Refused("scripts")),
        "foreignObject" => return Err(VectorError::Refused("embedded pages")),
        "animate" | "animateMotion" | "animateTransform" | "animateColor" | "set" => {
            scan.animated = true;
        }
        "style" => check_style(node)?,
        _ => {}
    }
    for attribute in node.attributes() {
        // Event handlers such as onload are the only attributes that start with "on".
        if attribute.name().starts_with("on") {
            return Err(VectorError::Refused("scripts"));
        }
        let known = media && name == "image" && super::prepare::media(attribute.value()).is_some();
        if attribute.name() == "href" && !known && matches!(name, "image" | "use" | "feImage") {
            check_href(attribute.value())?;
        }
        if external_url(attribute.value()) {
            return Err(VectorError::Refused("links to other files or sites"));
        }
    }
    Ok(())
}

/// Only references inside the file and embedded pictures are allowed. The reader decides which
/// pictures it can keep.
fn check_href(value: &str) -> Result<(), VectorError> {
    let value = value.trim();
    if value.starts_with('#') {
        return Ok(());
    }
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("data:image/") {
        return Ok(());
    }
    if lower.starts_with("data:") {
        return Err(VectorError::Refused("embedded pages"));
    }
    Err(VectorError::Refused("links to other files or sites"))
}

fn check_style(node: Node) -> Result<(), VectorError> {
    for text in node
        .children()
        .filter(|c| c.is_text())
        .filter_map(|c| c.text())
    {
        if text.contains("@import") || external_url(text) {
            return Err(VectorError::Refused("links to other files or sites"));
        }
    }
    Ok(())
}

/// True when a `url(...)` points anywhere but inside the file.
fn external_url(value: &str) -> bool {
    let mut rest = value;
    while let Some(at) = rest.find("url(") {
        let after = &rest[at + 4..];
        let inside = after.split(')').next().unwrap_or("");
        let target = inside.trim().trim_matches(|c| c == '\'' || c == '"').trim();
        if !target.starts_with('#') {
            return true;
        }
        rest = &after[inside.len()..];
    }
    false
}

/// Every `use` copies its target, which may copy more. A copy of itself, or copies that add up
/// past the budget, would never end, so both are refused.
fn check_copies(doc: &Document) -> Result<(), VectorError> {
    let mut by_id = HashMap::new();
    for node in doc.descendants().filter(|n| n.is_element()) {
        if let Some(id) = node.attribute("id") {
            by_id.entry(id).or_insert(node);
        }
    }
    let mut copied = 0usize;
    for user in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "use")
    {
        let Some(target) = use_target(user, &by_id) else {
            continue;
        };
        if user.ancestors().any(|a| a == target) {
            return Err(VectorError::TooMuch("shapes that copy themselves"));
        }
        let mut stack = vec![target];
        copied += 1;
        while let Some(node) = stack.pop() {
            if node.tag_name().name() == "use"
                && let Some(next) = use_target(node, &by_id)
            {
                copied += 1;
                stack.push(next);
            }
            // Counting pushes, not pops, keeps the stack bounded even for wide elements.
            let children: Vec<Node> = node.children().filter(|c| c.is_element()).collect();
            copied = copied.saturating_add(children.len());
            if copied > MAX_COPIED {
                return Err(VectorError::TooMuch("uses that copy too much"));
            }
            stack.extend(children);
        }
    }
    Ok(())
}

fn use_target<'a, 'input>(
    user: Node<'a, 'input>,
    by_id: &HashMap<&str, Node<'a, 'input>>,
) -> Option<Node<'a, 'input>> {
    let href = user.attributes().find(|a| a.name() == "href")?.value();
    let id = href.trim().strip_prefix('#')?;
    by_id.get(id).copied()
}
