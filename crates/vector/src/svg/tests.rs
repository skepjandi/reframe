#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! SVG import: where shapes land, how paint maps, what is noted, what is refused, and that the
//! core accepts the result.

use reframe_core::graphic::{Cap, FillRule, Join, Node, NodeKind, Paint};
use reframe_core::project::TrackKind;
use reframe_core::{ClipKind, Id, Operation, Project, Rgba, TICKS_PER_SECOND, Ticks, apply};

use crate::{Imported, MAX_BYTES, VectorError};

/// A 200 by 100 picture around `body`.
fn svg(body: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100" viewBox="0 0 200 100">{body}</svg>"##
    )
}

fn read_text(text: &str) -> Result<Imported, VectorError> {
    super::read(text.as_bytes())
}

fn read_ok(text: &str) -> Imported {
    match read_text(text) {
        Ok(imported) => imported,
        Err(error) => panic!("should import: {error}"),
    }
}

fn read_err(text: &str) -> VectorError {
    match read_text(text) {
        Ok(_) => panic!("should be refused"),
        Err(error) => error,
    }
}

fn only_node(imported: &Imported) -> &Node {
    match imported.graphic.nodes.as_slice() {
        [node] => node,
        other => panic!("expected one node, got {}", other.len()),
    }
}

fn has_note(imported: &Imported, text: &str) -> bool {
    imported.notes.iter().any(|note| note == text)
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-4,
        "{actual} is not {expected}"
    );
}

fn solid_color(node: &Node) -> Rgba {
    match &node.fill {
        Some(Paint::Solid { color }) => *color,
        _ => panic!("the fill is not a solid colour"),
    }
}

fn path_data(node: &Node) -> &str {
    match &node.kind {
        NodeKind::Path { data, .. } => data,
        _ => panic!("not a path"),
    }
}

#[test]
fn rectangle_keeps_its_position_size_and_colour() {
    let imported = read_ok(&svg(
        r##"<rect x="10" y="20" width="50" height="30" fill="#f00"/>"##,
    ));
    assert_eq!(imported.graphic.width, 200.0);
    assert_eq!(imported.graphic.height, 100.0);
    let node = only_node(&imported);
    close(node.x, 10.0);
    close(node.y, 20.0);
    close(node.width.unwrap(), 50.0);
    close(node.height.unwrap(), 30.0);
    let color = solid_color(node);
    assert_eq!((color.r, color.g, color.b, color.a), (255, 0, 0, 255));
    assert!(node.stroke.is_none());
    // The path is relative to the box, so its first point is the origin.
    assert_eq!(path_data(node), "M0 0L50 0L50 30L0 30Z");
}

#[test]
fn view_box_scale_is_applied_to_the_shapes() {
    let imported = read_ok(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 200 100"><rect x="10" y="10" width="20" height="20" fill="#000"/></svg>"##,
    );
    assert_eq!(imported.graphic.width, 100.0);
    assert_eq!(imported.graphic.height, 50.0);
    let node = only_node(&imported);
    close(node.x, 5.0);
    close(node.y, 5.0);
    close(node.width.unwrap(), 10.0);
    close(node.height.unwrap(), 10.0);
}

#[test]
fn transforms_move_and_scale_the_shapes() {
    let moved = read_ok(&svg(
        r##"<g transform="translate(30 40)"><rect x="10" y="10" width="20" height="20" fill="#000"/></g>"##,
    ));
    let node = only_node(&moved);
    close(node.x, 40.0);
    close(node.y, 50.0);

    let scaled = read_ok(&svg(
        r##"<g transform="scale(2)"><rect x="5" y="5" width="10" height="10" fill="#000"/></g>"##,
    ));
    let node = only_node(&scaled);
    close(node.x, 10.0);
    close(node.y, 10.0);
    close(node.width.unwrap(), 20.0);
    close(node.height.unwrap(), 20.0);
}

#[test]
fn stroke_grows_the_box_by_half_its_width_on_each_side() {
    let imported = read_ok(&svg(
        r##"<rect x="10" y="10" width="20" height="20" fill="none" stroke="#000" stroke-width="4"/>"##,
    ));
    let node = only_node(&imported);
    close(node.x, 8.0);
    close(node.y, 8.0);
    close(node.width.unwrap(), 24.0);
    close(node.height.unwrap(), 24.0);
    assert!(node.fill.is_none());
    let stroke = node.stroke.as_ref().expect("a stroke");
    close(stroke.width, 4.0);
}

#[test]
fn stroke_width_follows_the_scale_of_its_group() {
    let imported = read_ok(&svg(
        r##"<g transform="scale(2)"><rect x="5" y="5" width="10" height="10" fill="none" stroke="#000" stroke-width="1"/></g>"##,
    ));
    let node = only_node(&imported);
    // The stroke is 1 unit wide, so 2 on the canvas, and adds 1 on each side.
    close(node.x, 9.0);
    close(node.width.unwrap(), 22.0);
    close(node.stroke.as_ref().unwrap().width, 2.0);
}

#[test]
fn dashes_and_caps_of_a_stroke_are_kept() {
    let imported = read_ok(&svg(
        r##"<rect x="10" y="10" width="20" height="20" fill="none" stroke="#000" stroke-width="2" stroke-dasharray="4 2" stroke-linecap="round" stroke-linejoin="bevel"/>"##,
    ));
    let stroke = only_node(&imported).stroke.as_ref().unwrap();
    assert_eq!(stroke.dash, vec![4.0, 2.0]);
    assert!(matches!(stroke.cap, Cap::Round));
    assert!(matches!(stroke.join, Join::Bevel));
}

#[test]
fn path_points_are_stored_relative_to_the_box() {
    let imported = read_ok(&svg(r##"<path d="M10 10 L30 10 L20 40 Z" fill="#000"/>"##));
    let node = only_node(&imported);
    close(node.x, 10.0);
    close(node.y, 10.0);
    close(node.width.unwrap(), 20.0);
    close(node.height.unwrap(), 30.0);
    assert_eq!(path_data(node), "M0 0L20 0L10 30Z");
}

#[test]
fn even_odd_fill_rule_is_kept() {
    let imported = read_ok(&svg(
        r##"<path fill-rule="evenodd" d="M0 0 L10 0 L10 10 L0 10 Z M2 2 L8 2 L8 8 L2 8 Z" fill="#000"/>"##,
    ));
    assert!(matches!(
        only_node(&imported).kind,
        NodeKind::Path {
            rule: FillRule::EvenOdd,
            ..
        }
    ));
}

#[test]
fn stroke_painted_first_becomes_a_node_below_the_fill() {
    let imported = read_ok(&svg(
        r##"<rect x="10" y="10" width="20" height="20" fill="#f00" stroke="#00f" stroke-width="2" paint-order="stroke"/>"##,
    ));
    let [below, above] = imported.graphic.nodes.as_slice() else {
        panic!("expected two nodes, one for the stroke and one for the fill");
    };
    assert!(below.fill.is_none() && below.stroke.is_some());
    assert!(above.fill.is_some() && above.stroke.is_none());
}

#[test]
fn group_opacity_is_multiplied_into_the_colours() {
    let imported = read_ok(&svg(
        r##"<g opacity="0.5"><rect x="0" y="0" width="10" height="10" fill="#fff" fill-opacity="0.5"/></g>"##,
    ));
    // Half of half is a quarter, and 0.25 of 255 rounds to 64.
    assert_eq!(solid_color(only_node(&imported)).a, 64);
}

#[test]
fn group_opacity_on_several_shapes_is_noted() {
    let imported = read_ok(&svg(
        r##"<g opacity="0.5"><rect x="0" y="0" width="10" height="10" fill="#000"/><rect x="5" y="5" width="10" height="10" fill="#000"/></g>"##,
    ));
    assert_eq!(imported.graphic.nodes.len(), 2);
    assert!(has_note(
        &imported,
        "Group opacity is applied to each shape, so overlaps can look different."
    ));
}

#[test]
fn linear_gradient_maps_to_fractions_of_the_box() {
    let imported = read_ok(&svg(
        r##"<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="10" y1="10" x2="60" y2="10"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f"/></linearGradient></defs><rect x="10" y="10" width="100" height="50" fill="url(#g)"/>"##,
    ));
    let node = only_node(&imported);
    match &node.fill {
        Some(Paint::Linear { from, to, stops }) => {
            // The box starts at x 10 and is 100 wide, so the gradient runs over the left half.
            close(from[0], 0.0);
            close(from[1], 0.0);
            close(to[0], 0.5);
            close(to[1], 0.0);
            assert_eq!(stops.len(), 2);
            close(stops[1].at, 1.0);
        }
        _ => panic!("expected a linear gradient"),
    }
}

#[test]
fn radial_gradient_on_a_circle_covers_its_box() {
    let imported = read_ok(&svg(
        r##"<defs><radialGradient id="r"><stop offset="0" stop-color="#fff"/><stop offset="1" stop-color="#000"/></radialGradient></defs><circle cx="50" cy="50" r="10" fill="url(#r)"/>"##,
    ));
    match &only_node(&imported).fill {
        Some(Paint::Radial { center, radius, .. }) => {
            close(center[0], 0.5);
            close(center[1], 0.5);
            // The radius is 10 in a box 20 wide, so it is half the box.
            close(*radius, 0.5);
        }
        _ => panic!("expected a radial gradient"),
    }
}

#[test]
fn embedded_png_is_kept_as_a_picture() {
    // A one pixel PNG, base64 encoded.
    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let imported = read_ok(&svg(&format!(
        r##"<image x="10" y="10" width="40" height="30" href="data:image/png;base64,{PNG}"/>"##
    )));
    let node = only_node(&imported);
    assert!(matches!(node.kind, NodeKind::Image { asset: Id(1), .. }));
    assert_eq!(imported.pictures.len(), 1);
    assert!(imported.pictures[0].starts_with(b"\x89PNG"));
    // The default aspect rule fits the 1 by 1 picture into the 40 by 30 box: 30 by 30, centred.
    close(node.x, 15.0);
    close(node.width.unwrap(), 30.0);
}

#[test]
fn gif_picture_is_left_out_with_a_note() {
    const GIF: &str = "R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==";
    let imported = read_ok(&svg(&format!(
        r##"<image x="0" y="0" width="10" height="10" href="data:image/gif;base64,{GIF}"/><rect x="20" y="0" width="10" height="10" fill="#000"/>"##
    )));
    assert!(imported.pictures.is_empty());
    assert_eq!(imported.graphic.nodes.len(), 1);
    assert!(has_note(
        &imported,
        "Some pictures are not PNG or JPEG and are left out."
    ));
}

#[test]
fn text_is_left_out_with_a_note() {
    let imported = read_ok(&svg(
        r##"<text x="0" y="50">Hi</text><rect x="0" y="0" width="10" height="10" fill="#000"/>"##,
    ));
    assert_eq!(imported.graphic.nodes.len(), 1);
    assert!(has_note(&imported, "Text is not kept."));
}

#[test]
fn clipping_masks_filters_and_animation_are_noted() {
    let imported = read_ok(&svg(r##"<defs>
             <clipPath id="c"><rect width="10" height="10"/></clipPath>
             <filter id="f"><feOffset dx="2"/></filter>
           </defs>
           <rect x="0" y="0" width="20" height="20" fill="#000" clip-path="url(#c)"/>
           <rect x="30" y="0" width="20" height="20" fill="#000" filter="url(#f)"/>
           <rect x="60" y="0" width="20" height="20" fill="#000"><animate attributeName="x" from="0" to="10" dur="1s"/></rect>"##));
    assert_eq!(imported.graphic.nodes.len(), 3);
    assert!(has_note(
        &imported,
        "Clipping is not kept; the shapes show whole."
    ));
    assert!(has_note(&imported, "Filters are not kept."));
    assert!(has_note(
        &imported,
        "Animation is not kept; the still picture is imported."
    ));
}

#[test]
fn repeated_notes_are_listed_once() {
    let imported = read_ok(&svg(
        r##"<defs><filter id="f"><feOffset dx="2"/></filter></defs><rect x="0" y="0" width="10" height="10" fill="#000" filter="url(#f)"/><rect x="20" y="0" width="10" height="10" fill="#000" filter="url(#f)"/>"##,
    ));
    let count = imported
        .notes
        .iter()
        .filter(|note| *note == "Filters are not kept.")
        .count();
    assert_eq!(count, 1);
}

#[test]
fn pattern_fill_is_left_out_with_a_note() {
    let imported = read_ok(&svg(
        r##"<defs><pattern id="p" width="5" height="5" patternUnits="userSpaceOnUse"><rect width="2" height="2" fill="#000"/></pattern></defs><rect x="0" y="0" width="10" height="10" fill="url(#p)"/><rect x="20" y="0" width="10" height="10" fill="#fff"/>"##,
    ));
    assert_eq!(imported.graphic.nodes.len(), 1);
    assert!(has_note(&imported, "Patterns are not kept."));
}

#[test]
fn shape_far_outside_the_picture_is_left_out_with_a_note() {
    let imported = read_ok(&svg(
        r##"<rect x="1e30" y="0" width="10" height="10" fill="#000"/><rect x="0" y="0" width="10" height="10" fill="#000"/>"##,
    ));
    assert_eq!(imported.graphic.nodes.len(), 1);
    assert!(has_note(
        &imported,
        "A shape lies too far from the picture and is left out."
    ));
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
    let mut project = Project::untitled();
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
