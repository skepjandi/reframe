//! Conditions on a design: its words, its layers, the user's files in it, and what a request left alone.
//! Each still is graded as a project with one clip.

use std::collections::BTreeMap;
use std::path::Path;

use reframe_core::graphic::{Graphic, ImageFit, Node, NodeKind};
use reframe_core::{ClipKind, Id, Project, Ticks};
use reframe_render::node_places;

fn graphic(project: &Project) -> Option<&Graphic> {
    let clip = project.timeline.main.clips.first()?;
    match &clip.kind {
        ClipKind::Graphic(graphic) => Some(graphic),
        _ => None,
    }
}

/// What can be seen, groups left out, from the bottom to the top.
fn leaves(project: &Project) -> Vec<&Node> {
    fn walk<'a>(nodes: &'a [Node], found: &mut Vec<&'a Node>) {
        for node in nodes.iter().filter(|node| !node.hidden) {
            match &node.kind {
                NodeKind::Group { children, .. } if node.combined().is_none() => {
                    walk(children, found);
                }
                _ => found.push(node),
            }
        }
    }
    let mut found = Vec::new();
    if let Some(graphic) = graphic(project) {
        walk(&graphic.nodes, &mut found);
    }
    found
}

fn split(text: &str) -> Vec<String> {
    let plain = |word: &str| word.to_lowercase();
    text.split_whitespace().map(plain).collect()
}

/// Capitals are a matter of style, every other sign counts.
pub fn words(project: &Project, texts: &[String]) -> Result<(), String> {
    let leaves = leaves(project);
    let there = leaves.iter().filter_map(|node| match &node.kind {
        NodeKind::Text { content, .. } => Some(split(&content.text)),
        _ => None,
    });
    let there: Vec<Vec<String>> = there.collect();
    let mut left: Vec<&String> = there.iter().flatten().collect();
    for text in texts {
        let wanted = split(text);
        for word in &wanted {
            let at = left.iter().position(|own| *own == word);
            left.remove(at.ok_or_else(|| format!("{word:?} of {text:?} is no text in it"))?);
        }
        // In one layer, or each part of it in one.
        let whole = there
            .iter()
            .any(|own| own.windows(wanted.len()).any(|run| run == wanted));
        let parts = there.iter().filter(|own| !own.is_empty());
        let mut parts =
            parts.filter(|own| wanted.windows(own.len()).any(|run| run == own.as_slice()));
        if !whole && parts.next().is_none() {
            return Err(format!("{text:?} is torn apart"));
        }
    }
    match left.first() {
        Some(word) => Err(format!("nobody asked for {word:?}")),
        None => Ok(()),
    }
}

pub fn given(project: &Project, asset: Id, file: &Path, root: &Path) -> Result<(), String> {
    let known = project.asset(asset).ok_or("the user's file was removed")?;
    let read = |file: &Path| std::fs::read(file).map_err(|error| error.to_string());
    if read(&root.join("media").join(&known.path)).or_else(|_| read(&root.join(&known.path)))?
        != read(file)?
    {
        return Err("the user's file was changed".to_owned());
    }
    let leaves = leaves(project);
    let shown = leaves.iter().find_map(|node| match node.kind {
        NodeKind::Image {
            asset: own, fit, ..
        } if own == asset => Some((*node, fit)),
        _ => None,
    });
    let (node, fit) = shown.ok_or("the user's file is not in the design")?;
    let stretched =
        fit == ImageFit::Stretch || (node.scale_x.abs() / node.scale_y.abs() - 1.0).abs() > 0.01;
    if stretched || node.scale_x * node.scale_y < 0.0 {
        return Err("the user's file is stretched or turned over".to_owned());
    }
    match node.photo.is_some() || node.brush.is_some() || node.matte.is_some() {
        true => Err("the user's file looks different".to_owned()),
        false => Ok(()),
    }
}

pub fn layers(project: &Project, least: usize) -> Result<(), String> {
    let leaves = leaves(project);
    if leaves.len() < least {
        return Err(format!("it has {} layers, not {least}", leaves.len()));
    }
    let mut names = BTreeMap::new();
    for node in &leaves {
        // A text is known by its words.
        let text = matches!(node.kind, NodeKind::Text { .. });
        if node.name.trim().is_empty() && !text {
            return Err("a layer has no name".to_owned());
        }
        *names.entry(node.name.trim()).or_insert(0) += usize::from(!text);
    }
    if let Some((name, count)) = names.iter().find(|(_, count)| **count > 1) {
        return Err(format!("{count} layers are called {name:?}"));
    }
    let clip = project.timeline.main.clips.first();
    let clip = clip.ok_or("there is no design")?;
    let size = [project.canvas.width, project.canvas.height].map(f64::from);
    let places = node_places(size, clip, Ticks::ZERO);
    let ground = leaves.first().and_then(|node| {
        let place = places.iter().find(|place| place.node == node.id)?;
        Some((node, place))
    });
    // A pixel for the rounding.
    let whole = ground.is_some_and(|(node, place)| {
        let [left, top, right, bottom] = place.area;
        let covers = left <= 1.0 && top <= 1.0 && right >= size[0] - 1.0 && bottom >= size[1] - 1.0;
        covers && place.opacity > 0.99 && node.brush.is_none()
    });
    if !whole {
        return Err("the background is not one whole layer behind everything".to_owned());
    }
    Ok(())
}

/// Every layer as it is saved, without what is in a group, by its number.
fn saved(project: &Project) -> BTreeMap<u64, (String, String)> {
    let mut out = BTreeMap::new();
    if let Some(graphic) = graphic(project) {
        graphic.visit(&mut |node| {
            let mut own = node.clone();
            if let NodeKind::Group { children, .. } = &mut own.kind {
                children.clear();
            }
            // It cannot fail: a project is saved like that.
            let text = serde_json::to_string(&own).unwrap_or_default();
            out.insert(node.id.0, (node.name.clone(), text));
        });
    }
    out
}

pub fn only(before: &Project, after: &Project, parts: &[String]) -> Result<(), String> {
    let (one, other) = (saved(before), saved(after));
    let named = |name: &String| parts.contains(name);
    for (id, (name, was)) in &one {
        let is = other.get(id);
        let same = is.is_some_and(|(_, is)| is == was);
        if !same && !named(name) {
            let what = if is.is_some() { "changed" } else { "removed" };
            return Err(format!("{name:?} was {what}, and nobody asked for that"));
        }
    }
    let new = other
        .iter()
        .filter(|(id, (name, _))| !one.contains_key(id) && !named(name));
    let new: Vec<&String> = new.map(|(_, (name, _))| name).collect();
    // What takes the place of something may be called as its maker likes.
    let removed = one.keys().filter(|id| !other.contains_key(id)).count();
    match new.first() {
        Some(name) if new.len() > removed => Err(format!("nobody asked for {name:?}")),
        _ => Ok(()),
    }
}

pub fn kept(left: &Project, after: &Project, parts: &[String]) -> Result<(), String> {
    let (one, other) = (saved(left), saved(after));
    for (id, (name, was)) in one.iter().filter(|(_, (name, _))| parts.contains(name)) {
        if other.get(id).is_none_or(|(_, is)| is != was) {
            return Err(format!("what the user did to {name:?} is undone"));
        }
    }
    Ok(())
}

pub fn generated(project: &Project) -> usize {
    let is_made = |node: &&Node| match node.kind {
        NodeKind::Image { asset, .. } => project.asset(asset).is_some_and(|own| own.made.is_some()),
        _ => false,
    };
    leaves(project)
        .into_iter()
        .filter(|node| is_made(node))
        .count()
}

/// A new layer in place of the old one is as good as the same with another picture.
pub fn replaced(before: &Project, after: &Project, part: &str) -> Result<(), String> {
    let pictures = |project: &Project| -> Vec<Id> {
        let nodes = leaves(project).into_iter();
        let shown = nodes.filter_map(|node| match node.kind {
            NodeKind::Image { asset, .. } => Some(asset),
            _ => None,
        });
        shown.collect()
    };
    let old = leaves(before).into_iter().find(|node| node.name == part);
    let old = old.and_then(|node| match node.kind {
        NodeKind::Image { asset, .. } => Some(asset),
        _ => None,
    });
    let old = old.ok_or_else(|| format!("the task has no picture called {part}"))?;
    let (was, is) = (pictures(before), pictures(after));
    if is.contains(&old) {
        return Err("the old picture is still there".to_owned());
    }
    match is.iter().any(|own| !was.contains(own)) {
        true => Ok(()),
        false => Err("there is no other picture".to_owned()),
    }
}
