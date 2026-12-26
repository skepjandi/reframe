#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! SVG import and export. The reference is `resvg`: it draws the file, and what came out again after
//! reading and writing it, and both have to look the same.

use proptest::prelude::*;
use reframe_core::graphic::layout::Placed;
use reframe_core::graphic::{Graphic, ImageFit, Matte, MatteBy, Node, NodeKind, Paint};
use reframe_core::project::TrackKind;
use reframe_core::{ClipKind, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks, apply};
use resvg::tiny_skia::{Pixmap, Transform};

use crate::{Imported, MAX_BYTES, VectorError};

/// A 200 by 100 picture around `body`.
fn svg(body: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="200" height="100" viewBox="0 0 200 100">{body}</svg>"##
    )
}

fn read_text(text: &str) -> Result<Imported, VectorError> {
    super::read(text.as_bytes())
}

fn read_ok(text: &str) -> Imported {
    read_text(text).unwrap_or_else(|error| panic!("should import: {error}"))
}

fn read_err(text: &str) -> VectorError {
    match read_text(text) {
        Ok(_) => panic!("should be refused"),
        Err(error) => error,
    }
}

fn all(graphic: &Graphic) -> Vec<&Node> {
    let mut nodes = Vec::new();
    graphic.visit(&mut |node| nodes.push(node));
    nodes
}

fn drawn(text: &str) -> Pixmap {
    let tree = usvg::Tree::from_str(text, &usvg::Options::default(), &usvg::Resolvers::default());
    let mut picture = Pixmap::new(400, 200).unwrap();
    let tree = tree.unwrap_or_else(|error| panic!("{error}: {text}"));
    let size = tree.size();
    let scale = Transform::from_scale(400.0 / size.width(), 200.0 / size.height());
    resvg::render(&tree, scale, &mut picture.as_mut());
    picture
}

/// The share of pixels that differ visibly.
fn difference(a: &Pixmap, b: &Pixmap) -> f64 {
    let pairs = a
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data().as_chunks::<4>().0);
    let far = pairs.filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24));
    far.count() as f64 / 80_000.0
}

/// No text is combined with shapes in these.
fn write(graphic: &Graphic) -> (String, Vec<String>) {
    super::write(graphic, &|_, _, _, _, _| None)
}

#[test]
fn drawings_look_as_in_the_reference() {
    let fades = r##"<defs>
        <linearGradient id="line"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f" stop-opacity=".3"/></linearGradient>
        <linearGradient id="slant" x1="0" y1="0" x2="1" y2="1"><stop offset=".2" stop-color="#ff0"/><stop offset=".8" stop-color="#008"/></linearGradient>
        <linearGradient id="user" gradientUnits="userSpaceOnUse" x1="20" y1="0" x2="120" y2="40" gradientTransform="rotate(20)"><stop offset="0" stop-color="#0f0"/><stop offset="1" stop-color="#f0f"/></linearGradient>
        <radialGradient id="round"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#c00"/></radialGradient>
        <radialGradient id="ball" gradientUnits="userSpaceOnUse" cx="150" cy="50" r="30"><stop offset="0" stop-color="#ff0"/><stop offset="1" stop-color="#060"/></radialGradient>
      </defs>"##;
    let cases = [
        ("turned about a point", r##"<g transform="translate(20 10) scale(1.2)"><g transform="rotate(30 60 40)"><rect x="40" y="25" width="60" height="30" fill="#283"/><path d="M40 25h60" stroke="#000" stroke-width="3"/></g></g>"##.to_owned()),
        ("slanted", r##"<rect x="30" y="20" width="60" height="40" transform="skewX(25)" fill="#a40"/>"##.to_owned()),
        ("rings", r##"<path fill-rule="evenodd" d="M20 20H120V80H20ZM40 35H100V65H40Z" fill="#05a"/><path d="M140 20H190V80H140ZM150 35H180V65H150Z"/>"##.to_owned()),
        ("dashes", r##"<path d="M20 50C60 0 140 100 180 50" fill="none" stroke="#06c" stroke-width="6" stroke-dasharray="14 8 2 8" stroke-dashoffset="5" stroke-linecap="round"/><path d="M20 90 L50 60 L80 90" fill="none" stroke="#c60" stroke-width="8" stroke-linejoin="round"/>"##.to_owned()),
        ("a stroke under the fill", r##"<circle cx="100" cy="50" r="30" fill="#fc0" stroke="#000" stroke-width="12" paint-order="stroke"/>"##.to_owned()),
        ("opacity of a group", r##"<g opacity=".5"><rect x="20" y="20" width="80" height="50" fill="#f00"/><rect x="60" y="40" width="80" height="50" fill="#00f"/></g>"##.to_owned()),
        ("blending", r##"<rect width="200" height="60" fill="#fa0"/><g style="mix-blend-mode:multiply"><circle cx="70" cy="50" r="40" fill="#0af"/></g>"##.to_owned()),
        ("a clip", r##"<clipPath id="c"><circle cx="70" cy="50" r="35"/></clipPath><g clip-path="url(#c)" transform="translate(20 0)"><rect width="200" height="50" fill="#d22"/><rect y="50" width="200" height="50" fill="#22d"/></g>"##.to_owned()),
        ("a clip on a clip", r##"<clipPath id="a"><rect x="60" y="0" width="60" height="100"/></clipPath><clipPath id="b" clip-path="url(#a)"><circle cx="70" cy="50" r="40"/></clipPath><rect width="200" height="100" fill="#393" clip-path="url(#b)"/>"##.to_owned()),
        ("a mask", format!(r##"{fades}<mask id="m"><rect width="200" height="100" fill="url(#round)"/></mask><g mask="url(#m)"><rect x="10" y="10" width="180" height="80" fill="#04c"/></g>"##)),
        ("copies", r##"<defs><g id="leaf"><path d="M0 0Q20 -20 40 0Q20 20 0 0" fill="#2a2"/></g></defs><use href="#leaf" x="20" y="30"/><use xlink:href="#leaf" transform="translate(100 50) rotate(90)"/>"##.to_owned()),
        ("fades", format!(r##"{fades}<rect x="10" y="10" width="80" height="35" fill="url(#line)"/><rect x="100" y="10" width="90" height="35" fill="url(#slant)"/><rect x="10" y="55" width="80" height="35" fill="url(#user)"/><path d="M110 60h70v30h-70z" fill="none" stroke="url(#line)" stroke-width="6"/>"##)),
        ("round fades", format!(r##"{fades}<rect x="10" y="20" width="90" height="50" fill="url(#round)"/><path d="M120 20h60v60h-60z" fill="url(#ball)"/>"##)),
        ("style sheets", r##"<style>.a{fill:#0a5;stroke:#000;stroke-width:2} rect{opacity:.7}</style><rect class="a" x="30" y="30" width="60" height="40"/>"##.to_owned()),
    ];
    for (name, body) in cases {
        let file = svg(&body);
        let made = read_ok(&file);
        assert_eq!(made.notes, Vec::<String>::new(), "{name}");
        let (again, missing) = write(&made.graphic);
        assert_eq!(missing, Vec::<String>::new(), "{name}");
        let reference = drawn(&file);
        let seen = reference.data().iter().filter(|byte| **byte > 0).count();
        assert!(seen > 8_000, "{name}: the reference is empty");
        let far = difference(&reference, &drawn(&again));
        assert!(far < 0.01, "{name}: {:.1}% differs\n{again}", far * 100.0);
        // Once more, so that an agent can change what was written.
        let twice = write(&read_ok(&again).graphic).0;
        let far = difference(&reference, &drawn(&twice));
        assert!(far < 0.015, "{name}, twice: {:.1}% differs", far * 100.0);
        accepted(made);
    }
}

#[test]
fn the_view_box_is_the_size_and_its_coordinates_stay() {
    let file = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10cm" height="3" viewBox="10 20 400 200" preserveAspectRatio="none"><rect id="box" x="110" y="70" width="100" height="50" fill="#123456"/></svg>"##;
    let made = read_ok(file);
    assert_eq!((made.graphic.width, made.graphic.height), (400.0, 200.0));
    let node = &made.graphic.nodes[0];
    assert_eq!(
        (node.x, node.y, node.width, node.height),
        (100.0, 50.0, Some(100.0), Some(50.0))
    );
    assert_eq!(node.name, "box");
    assert_eq!(
        node.fill,
        Some(Paint::solid(Rgba::new(0x12, 0x34, 0x56, 255)))
    );

    let tiny = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 .5 .25"><rect width=".25" height=".25"/></svg>"##;
    let made = read_ok(tiny);
    assert_eq!((made.graphic.width, made.graphic.height), (1_000.0, 500.0));
    assert_eq!(made.graphic.nodes[0].width, Some(500.0));
}

#[test]
fn names_and_groups_stay() {
    let made = read_ok(&svg(
        r##"<g id="car"><g><circle id="left-wheel" cx="50" cy="60" r="10"/></g><circle id="right-wheel" cx="90" cy="60" r="10"/></g><rect width="9" height="9"/>"##,
    ));
    let names: Vec<_> = all(&made.graphic)
        .iter()
        .map(|node| node.name.clone())
        .collect();
    assert_eq!(names, ["car", "left-wheel", "right-wheel", ""]);
    let ids: Vec<u64> = all(&made.graphic).iter().map(|node| node.id.0).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
    let car = &made.graphic.nodes[0];
    assert_eq!((car.x, car.y, car.width), (40.0, 50.0, Some(60.0)));
    assert_eq!((car.children()[1].x, car.children()[1].y), (40.0, 0.0));

    let written = write(&made.graphic).0;
    for part in [
        r#"id="left-wheel" data-node="2""#,
        r#"viewBox="0 0 200 100""#,
    ] {
        assert!(written.contains(part), "{written}");
    }
    let again = read_ok(&written);
    assert_eq!(again.notes, Vec::<String>::new());
    assert!(
        all(&again.graphic)
            .iter()
            .any(|node| node.name == "right-wheel")
    );
}

#[test]
fn text_stays_text() {
    let made = read_ok(&svg(
        r##"<style>.big{font-size:20px;font-weight:bold;fill:#f00}</style>
        <g transform="translate(10 0) scale(2)" font-family="'Open Sans', sans-serif"><text x="20" y="30" class="big" text-anchor="middle">Fish &amp; <tspan>chips</tspan></text></g>
        <text x="5" y="50" font-size="10"><tspan x="5" dy="0">one</tspan><tspan x="5" dy="12" font-style="italic" fill="#00f">two</tspan></text>
        <text transform="translate(100 50) rotate(90)" font-size="10">down</text>"##,
    ));
    let texts: Vec<_> = all(&made.graphic)
        .into_iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Text { content, .. } => Some((node, content)),
            _ => None,
        })
        .collect();
    let words: Vec<_> = texts
        .iter()
        .map(|(_, content)| content.text.as_str())
        .collect();
    assert_eq!(words, ["Fish & chips", "one", "two", "down"]);
    let (node, big) = &texts[0];
    assert_eq!(
        (big.font_family.as_str(), big.size, big.weight),
        ("Open Sans", 40.0, 700)
    );
    assert_eq!(big.color, Rgba::new(255, 0, 0, 255));
    assert_eq!((node.x, node.y + 0.95 * 40.0), (50.0, 60.0));
    assert!(texts[2].1.italic && texts[2].1.color.b == 255 && texts[1].1.color.b == 0);
    assert!((texts[2].0.y - texts[1].0.y - 12.0).abs() < 0.01);
    let around = made.graphic.nodes.last().unwrap();
    assert!((around.rotation - 90.0).abs() < 0.01 && (around.x, around.y) == (100.0, 50.0));
    assert!(
        made.notes.iter().any(|note| note.contains("Open Sans")),
        "{:?}",
        made.notes
    );
    let written = write(&made.graphic).0;
    assert!(written.contains("Fish &amp; chips"), "{written}");
    accepted(made);
}

#[test]
fn what_nodes_cannot_say_becomes_a_picture_in_its_place() {
    let made = read_ok(&svg(
        r##"<defs><filter id="f"><feGaussianBlur stdDeviation="2"/></filter><pattern id="p" width="10" height="10" patternUnits="userSpaceOnUse"><rect width="5" height="10" fill="#f00"/></pattern></defs>
        <g transform="translate(20 10) scale(2)"><rect id="soft" x="5" y="5" width="20" height="10" filter="url(#f)" fill="#0a0"/></g>
        <g transform="translate(100 0)"><rect id="stripes" x="20" y="20" width="60" height="40" fill="url(#p)"/></g>"##,
    ));
    assert_eq!(made.pictures.len(), 2);
    assert_eq!(made.notes.len(), 2, "{:?}", made.notes);
    let node = |name: &str| {
        all(&made.graphic)
            .into_iter()
            .find(|node| node.name == name)
            .unwrap()
    };
    let stripes = node("stripes");
    assert_eq!(
        (stripes.x, stripes.y, stripes.width, stripes.height),
        (120.0, 20.0, Some(60.0), Some(40.0))
    );
    let picture = Pixmap::decode_png(&made.pictures[1]).unwrap();
    assert_eq!((picture.width(), picture.height()), (120, 80));
    // Stripes of five with nothing between them, from the left edge on.
    let red = |x| picture.pixel(x, 40).unwrap().red() > 200;
    assert_eq!([5, 15, 25, 35].map(red), [true, false, true, false]);
    // The blurred one reaches beyond its edges, and is all there.
    let soft = node("soft");
    assert!(
        soft.x < 30.0 && soft.x + soft.width.unwrap() > 70.0,
        "{soft:?}"
    );
    let picture = Pixmap::decode_png(&made.pictures[0]).unwrap();
    let middle = picture
        .pixel(picture.width() / 2, picture.height() / 2)
        .unwrap();
    assert!(middle.green() > 100, "{middle:?}");
    accepted(made);
}

#[test]
fn pictures_are_kept_once_and_turned() {
    // One white pixel.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/5+hHgAHggJ/PchI7wAAAABJRU5ErkJggg==";
    let image = format!(r##"<image width="20" height="20" href="data:image/png;base64,{png}"/>"##);
    let made = read_ok(&svg(&format!(
        r##"{image}<g transform="translate(100 20) rotate(90)">{image}</g>"##
    )));
    assert_eq!(made.pictures.len(), 1);
    let images: Vec<_> = all(&made.graphic)
        .into_iter()
        .filter(|node| matches!(node.kind, NodeKind::Image { asset: Id(1), .. }))
        .collect();
    assert_eq!(images.len(), 2);
    assert!((images[1].rotation - 90.0).abs() < 0.01);
    assert!((images[1].width.unwrap() - 20.0).abs() < 0.01);
}

#[test]
fn a_graphic_of_the_app_can_be_written() {
    let mut star = Node::new(NodeKind::Polygon {
        points: 5,
        inner_ratio: Some(0.5),
    })
    .at(10.0, 10.0, 40.0, 40.0);
    star.fill = Some(Paint::solid(Rgba::BLACK));
    (star.id, star.rotation, star.name) = (Id(7), 15.0, "a <star>".to_owned());
    let mut shown = Node::new(NodeKind::Rectangle { corner_radius: 6.0 }).at(0.0, 0.0, 60.0, 60.0);
    shown.fill = Some(Paint::solid(Rgba::new(200, 0, 0, 255)));
    (shown.id, shown.matte) = (
        Id(8),
        Some(Matte {
            node: Id(7),
            by: MatteBy::Alpha,
            invert: false,
        }),
    );
    let mut graphic = Graphic::new(200.0, 100.0);
    graphic.nodes = vec![star, shown];
    let (file, notes) = write(&graphic);
    assert!(
        notes.is_empty() && file.contains(r#"id="a--star-" data-node="7""#),
        "{file}"
    );
    let picture = drawn(&file);
    // Red inside of the star, nothing beside it.
    let at = |x: u32, y: u32| picture.pixel(x * 2, y * 2).unwrap().red();
    assert_eq!((at(30, 30), at(4, 4), at(56, 56)), (200, 0, 0));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 600, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn a_damaged_file_does_no_harm(at in 0_usize..2_000, byte in 32_u8..127, cut in 0_usize..2_000) {
        let file = svg(r##"<defs><linearGradient id="l"><stop offset="0" stop-color="#f00"/><stop offset="1"/></linearGradient><clipPath id="c"><circle cx="70" cy="50" r="35"/></clipPath><filter id="f"><feOffset dx="2"/></filter></defs>
            <g clip-path="url(#c)" opacity=".5" transform="rotate(10)"><rect x="5" y="5" width="50" height="20" fill="url(#l)"/><text x="9" y="9" font-size="9">Hi</text></g><path d="M1 1L50 50C1 2 3 4 5 6Z" stroke="#000" filter="url(#f)"/>"##);
        let mut bytes = file.into_bytes();
        let length = bytes.len();
        bytes[at % length] = byte;
        if cut % 4 == 0 {
            bytes.truncate(cut % length);
        }
        if let Ok(made) = super::read(&bytes) {
            let _ = write(&made.graphic);
            accepted(made);
        }
    }
}

#[test]
fn script_is_refused() {
    assert!(matches!(
        read_err(&svg(r##"<script>alert(1)</script>"##)),
        VectorError::Refused(_)
    ));
    assert!(matches!(
        read_err(&svg(
            r##"<rect x="0" y="0" width="10" height="10" fill="#000" onclick="go()"/>"##
        )),
        VectorError::Refused(_)
    ));
}

#[test]
fn links_to_other_files_are_refused() {
    assert!(matches!(
        read_err(&svg(
            r##"<image x="0" y="0" width="10" height="10" href="https://example.com/a.png"/>"##
        )),
        VectorError::Refused(_)
    ));
    assert!(matches!(
        read_err(&svg(
            r##"<rect x="0" y="0" width="10" height="10" fill="url(https://example.com/x.svg#g)"/>"##
        )),
        VectorError::Refused(_)
    ));
}

#[test]
fn document_type_definitions_and_embedded_pages_are_refused() {
    assert!(matches!(
        read_err(r##"<!DOCTYPE svg [<!ENTITY a "b">]><svg xmlns="http://www.w3.org/2000/svg"/>"##),
        VectorError::Refused(_)
    ));
    assert!(matches!(
        read_err(&svg(r##"<foreignObject><div>hi</div></foreignObject>"##)),
        VectorError::Refused(_)
    ));
}

#[test]
fn a_use_that_copies_itself_is_refused() {
    assert!(matches!(
        read_err(&svg(r##"<g id="a"><use href="#a"/></g>"##)),
        VectorError::TooMuch(_)
    ));
}

#[test]
fn too_many_elements_are_refused() {
    let body = "<rect/>".repeat(20_001);
    assert!(matches!(read_err(&svg(&body)), VectorError::TooMuch(_)));
}

#[test]
fn deep_nesting_is_refused() {
    let body = format!("{}{}", "<g>".repeat(70), "</g>".repeat(70));
    assert!(matches!(read_err(&svg(&body)), VectorError::TooMuch(_)));
}

#[test]
fn oversized_or_unreadable_files_are_refused() {
    let big = vec![b' '; MAX_BYTES + 1];
    assert!(matches!(super::read(&big), Err(VectorError::TooLarge)));
    assert!(matches!(
        super::read(&[0xff, 0xfe, 0x00]),
        Err(VectorError::NotReadable(_))
    ));
    assert!(matches!(
        read_text("<svg"),
        Err(VectorError::NotReadable(_))
    ));
}

#[test]
fn drawing_without_shapes_is_empty() {
    assert!(matches!(read_text(&svg("")), Err(VectorError::Empty)));
}

#[test]
fn core_accepts_the_imported_graphic() {
    let imported = read_ok(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">
             <defs>
               <linearGradient id="g" gradientUnits="userSpaceOnUse" x1="10" y1="10" x2="60" y2="10">
                 <stop offset="0" stop-color="#f00"/>
                 <stop offset="1" stop-color="#00f" stop-opacity="0.5"/>
               </linearGradient>
               <radialGradient id="r"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/></radialGradient>
             </defs>
             <rect x="10" y="10" width="50" height="30" fill="url(#g)" stroke="#000" stroke-width="2" stroke-dasharray="4 2" stroke-linecap="round" stroke-linejoin="round"/>
             <circle cx="120" cy="50" r="20" fill="url(#r)"/>
             <path d="M150 10 L190 10 L170 40 Z" fill="#0f0" fill-rule="evenodd"/>
             <g opacity="0.5"><rect x="0" y="60" width="30" height="30" fill="#ff0"/><rect x="40" y="60" width="30" height="30" fill="#0ff"/></g>
             <text x="0" y="95">Hi</text>
           </svg>"##,
    );
    accepted(imported);
}

/// The core takes it, with its pictures as media.
fn accepted(mut imported: Imported) {
    fn give(nodes: &mut [Node], assets: &[Id]) {
        for node in nodes {
            match &mut node.kind {
                NodeKind::Image { asset, .. } => *asset = assets[asset.0 as usize - 1],
                NodeKind::Group { children, .. } => give(children, assets),
                _ => {}
            }
        }
    }
    let mut project = Project::untitled();
    let mut assets = Vec::new();
    for number in 0..imported.pictures.len() {
        let kind = reframe_core::AssetKind::Image;
        let path = format!("media/{number}.png");
        let added = apply(
            &mut project,
            Operation::ImportAsset {
                kind,
                path,
                made: None,
            },
        )
        .unwrap();
        assets.push(added.created[0]);
    }
    give(&mut imported.graphic.nodes, &assets);
    let track = match apply(
        &mut project,
        Operation::AddTrack {
            kind: TrackKind::Overlay,
            index: None,
        },
    ) {
        Ok(applied) => applied.created[0],
        Err(error) => panic!("adding a track failed: {error}"),
    };
    let added = apply(
        &mut project,
        Operation::AddClip {
            track,
            kind: ClipKind::Graphic(Box::new(imported.graphic)),
            start: Ticks::ZERO,
            duration: Ticks(5 * TICKS_PER_SECOND),
            trim_in: Ticks::ZERO,
        },
    );
    if let Err(error) = added {
        panic!("the core refused the graphic: {error}");
    }
    if let Err(error) = project.validate() {
        panic!("the project no longer validates: {error:?}");
    }
}

#[test]
fn pictures_of_the_project_are_read_and_written_by_their_number() {
    let media = super::Media::from([(12, [400.0, 200.0])]);
    let body = r#"<g transform="translate(10 5)"><image id="product" href="media:12" x="20" y="10" width="80" height="60" preserveAspectRatio="xMidYMid slice" rx="4"/></g>
        <image id="small" xlink:href="media:12" width="40" transform="rotate(90)" opacity="0.5" xmlns:xlink="http://www.w3.org/1999/xlink"/>"#;
    let file =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">{body}</svg>"#);
    assert!(
        super::read(file.as_bytes()).is_err(),
        "only when it is asked for"
    );
    let first = super::read_with_media(file.as_bytes(), &media).unwrap();
    let read = |graphic: &Graphic| {
        let mut found = Vec::new();
        graphic.visit(&mut |node| {
            if let NodeKind::Image {
                asset,
                fit,
                corner_radius,
            } = &node.kind
            {
                let size = [node.width.unwrap(), node.height.unwrap()].map(f64::round);
                found.push((
                    node.name.clone(),
                    asset.0,
                    *fit,
                    *corner_radius,
                    size,
                    node.rotation.round(),
                ));
            }
        });
        found
    };
    let shown = read(&first.graphic);
    assert_eq!(
        shown[0],
        (
            "product".into(),
            12,
            ImageFit::Cover,
            4.0,
            [80.0, 60.0],
            0.0
        )
    );
    // Without a height it keeps its shape.
    assert_eq!(
        shown[1],
        (
            "small".into(),
            12,
            ImageFit::Contain,
            0.0,
            [40.0, 20.0],
            90.0
        )
    );
    assert!(first.pictures.is_empty());

    let (text, notes) = super::write_with_media(&first.graphic, &|_, _, _, _, _| None);
    assert!(notes.is_empty(), "{notes:?}");
    let again = super::read_with_media(text.as_bytes(), &media).unwrap();
    assert_eq!(read(&again.graphic), shown, "{text}");
    // A file for other programs has no numbers of ours in it.
    let (text, notes) = write(&first.graphic);
    assert!(!text.contains("media:") && !notes.is_empty());
    for bad in [
        "file:///etc/passwd",
        "media:../x",
        "https://example.com/a.png",
    ] {
        let file = file.replace("media:12", bad);
        assert!(
            super::read_with_media(file.as_bytes(), &media).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn combined_shapes_are_written_as_what_they_come_to() {
    use reframe_core::graphic::combine::Combine;
    let shape = |kind, x: f64, w: f64| Node {
        fill: Some(Paint::solid(Rgba::new(10, 20, 30, 255))),
        ..Node::new(kind).at(x, 0.0, w, 100.0)
    };
    let kind = NodeKind::Group {
        stack: None,
        clip: false,
        combine: Some(Combine::Subtract),
        children: vec![
            shape(NodeKind::Ellipse {}, 0.0, 100.0),
            shape(NodeKind::Rectangle { corner_radius: 0.0 }, 50.0, 100.0),
        ],
    };
    let half = Node {
        name: "half".into(),
        fill: Some(Paint::solid(Rgba::new(200, 0, 0, 255))),
        ..Node::new(kind).at(20.0, 30.0, 150.0, 100.0)
    };
    let graphic = Graphic {
        nodes: vec![half],
        ..Graphic::new(200.0, 200.0)
    };
    let (file, notes) = write(&graphic);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(file.matches("<path").count(), 1, "{file}");
    assert!(!file.contains("<g") && file.contains("#c80000"), "{file}");
    let back = read_ok(&file).graphic;
    let node = &back.nodes[0];
    assert!((node.x - 20.0).abs() < 0.2 && (node.width.unwrap() - 50.0).abs() < 0.2);
}

#[test]
fn several_fills_and_lines_beside_the_edge_are_written() {
    use reframe_core::graphic::{Coat, LineAlign, Outline};
    use reframe_core::visual::BlendMode;
    let coat = |look, opacity, blend, hidden| Coat {
        look,
        opacity,
        blend,
        hidden,
    };
    let red = Rgba::new(200, 0, 0, 255);
    let line = |align| Outline {
        align,
        ..Outline::new(red, 10.0)
    };
    let square = |fills, stroke, x: f64| Node {
        fill: Some(Paint::solid(Rgba::new(0, 0, 200, 255))),
        fills,
        stroke,
        ..Node::new(NodeKind::Rectangle { corner_radius: 0.0 }).at(x, 20.0, 40.0, 40.0)
    };
    let half = coat(Paint::solid(red), 0.5, BlendMode::Normal, false);
    let unseen = coat(Paint::solid(Rgba::WHITE), 1.0, BlendMode::Normal, true);
    let mut round = square(vec![], None, 150.0);
    round.corners = Some([20.0, 0.0, 0.0, 0.0]);
    let graphic = Graphic {
        nodes: vec![
            square(vec![half, unseen], None, 0.0),
            square(vec![], Some(line(LineAlign::Inside)), 50.0),
            square(vec![], Some(line(LineAlign::Outside)), 100.0),
            round,
        ],
        ..Graphic::new(200.0, 100.0)
    };
    let (file, notes) = write(&graphic);
    assert!(notes.is_empty(), "{notes:?}");
    let seen = drawn(&file);
    let at = |x: u32, y: u32| {
        let by = seen.width() / 200;
        let color = seen.pixel(x * by + by / 2, y * by).unwrap().demultiply();
        [color.red(), color.green(), color.blue(), color.alpha()]
    };
    let (red, blue) = ([200, 0, 0, 255], [0, 0, 200, 255]);
    assert_eq!(at(20, 40), [100, 0, 100, 255]);
    assert_eq!([at(47, 40), at(55, 40), at(65, 40)], [[0; 4], red, blue]);
    assert_eq!([at(95, 40), at(103, 40)], [red, blue]);
    assert_eq!([at(152, 22), at(187, 22)], [[0; 4], blue]);
    // And again as a drawing that looks the same.
    let (again, _) = write(&read_ok(&file).graphic);
    assert!(difference(&seen, &drawn(&again)) < 0.01, "{again}");
}

#[test]
fn a_gradient_around_a_point_is_named_as_lost() {
    let stop = |at| reframe_core::graphic::Stop {
        at,
        color: Rgba::new(9, 9, 9, 255),
    };
    let paint = Paint::Angular {
        center: [0.5; 2],
        angle: 0.0,
        stops: vec![stop(0.0), stop(1.0)],
    };
    let node = Node {
        fill: Some(paint),
        ..Node::new(NodeKind::Ellipse {}).at(0.0, 0.0, 50.0, 50.0)
    };
    let graphic = Graphic {
        nodes: vec![node],
        ..Graphic::new(100.0, 100.0)
    };
    let (file, notes) = write(&graphic);
    assert_eq!(notes, ["Gradients around a point are one colour."]);
    assert!(file.contains("#090909"), "{file}");
}

#[test]
fn the_line_that_illustrator_writes_is_no_reason_to_refuse_a_file() {
    let named = r##"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"##;
    let body = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 9 9"><rect width="9" height="9"/></svg>"##;
    let made = read_ok(&format!("<?xml version=\"1.0\"?>\n{named}\n{body}"));
    assert_eq!(made.graphic.nodes.len(), 1);
    for bad in [
        format!("{named}{named}{body}"),
        format!(r##"<!DOCTYPE svg SYSTEM "a" [<!ENTITY x "y">]>{body}"##),
        format!(r##"<!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/hosts">]>{body}"##),
        format!("<!DOCTYPE html>{body}"),
        format!("<!DOCTYPE svg <!ENTITY x>{body}"),
    ] {
        assert_eq!(
            read_err(&bad),
            VectorError::Refused("document type definitions"),
            "{bad}"
        );
    }
}

/// Files made by other programs, in a folder that is not in this repository:
/// `REFRAME_SVG_FOLDER=… cargo test -p reframe-vector real_files -- --ignored --nocapture`.
#[test]
#[ignore = "needs a folder of files"]
fn real_files_look_as_in_the_reference() {
    let folder = std::env::var("REFRAME_SVG_FOLDER").unwrap();
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|file| file.path())
        .collect();
    files.retain(|file| file.extension().is_some_and(|ending| ending == "svg"));
    files.sort();
    let (mut read, mut alike) = (0, 0);
    for file in &files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(file).unwrap();
        let made = match super::read(&bytes) {
            Ok(made) => made,
            Err(error) => {
                println!("{name}: refused, {error}");
                continue;
            }
        };
        read += 1;
        let text = String::from_utf8_lossy(&bytes);
        let mut pictures = |placed: &Placed<'_>, _: &[Placed<'_>], _: bool| {
            let NodeKind::Image { asset, .. } = placed.node.kind else {
                return None;
            };
            let [x, y] = placed.local.apply([0.0, 0.0]);
            Some(super::Picture {
                area: [x, y, placed.size[0], placed.size[1]],
                file: made.pictures.get(asset.0 as usize - 1)?.clone(),
            })
        };
        let whole = super::Whole {
            canvas: [made.graphic.width, made.graphic.height],
            view: None,
            scale: 1.0,
            background: Rgba::new(0, 0, 0, 0),
            letters: &|_, _, _, _, _| None,
            measure: &|content, scale, _| [content.size * scale, content.size * scale],
            pictures: &mut pictures,
        };
        let (again, missing) = super::write_whole(&made.graphic, whole);
        let far = difference(&drawn(&text), &drawn(&again)) * 100.0;
        alike += usize::from(far < 2.0);
        let nodes = all(&made.graphic).len();
        println!(
            "{name}: {nodes} parts, {far:.1}% differs, {:?} {missing:?}",
            made.notes
        );
    }
    println!("{} files, {read} read, {alike} alike", files.len());
}
