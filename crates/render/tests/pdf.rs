#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Stills as PDF pages: shapes and text stay what they are, and the rest is a picture in it.

mod common;

use common::Fixture;
use reframe_core::color::Rgba;
use reframe_core::graphic::combine::Combine;
use reframe_core::graphic::photo::Photo;
use reframe_core::graphic::{
    Coat, Graphic, ImageFit, LineAlign, Node, NodeKind, Outline, Paint, Stop,
};
use reframe_core::still::Still;
use reframe_core::text::{Shadow, Stroke, TextContent};
use reframe_core::visual::BlendMode;
use reframe_core::{Id, Project, Ticks};
use reframe_frame::Frame;
use reframe_render::{RenderOptions, Renderer, Sheet};

const W: u32 = 600;
const H: u32 = 400;

fn stops() -> Vec<Stop> {
    vec![
        Stop {
            at: 0.0,
            color: Rgba::new(255, 80, 0, 255),
        },
        Stop {
            at: 1.0,
            color: Rgba::new(0, 60, 255, 128),
        },
    ]
}

fn filled(kind: NodeKind, paint: Paint) -> Node {
    Node {
        fill: Some(paint),
        ..Node::new(kind)
    }
}

fn text(words: &str, size: f64) -> TextContent {
    let mut content = TextContent::new(words);
    content.size = size;
    content.color = Rgba::new(20, 20, 40, 255);
    content.shadow = None;
    content.stroke = None;
    content
}

/// Everything that a PDF has words for, and a photo.
fn sheet(asset: Id) -> Graphic {
    let ink = Paint::solid(Rgba::new(10, 120, 90, 255));
    let rectangle = || NodeKind::Rectangle {
        corner_radius: 12.0,
    };
    let linear = Paint::Linear {
        from: [0.0, 0.0],
        to: [1.0, 1.0],
        stops: stops(),
    };
    let radial = Paint::Radial {
        center: [0.5, 0.5],
        radius: 0.5,
        stops: stops(),
    };
    let angular = Paint::Angular {
        center: [0.5, 0.5],
        angle: 30.0,
        stops: stops(),
    };
    let side = |align| Outline {
        align,
        ..Outline::new(Rgba::new(200, 0, 60, 255), 8.0)
    };
    let holed = NodeKind::Group {
        stack: None,
        clip: false,
        combine: Some(Combine::Subtract),
        children: vec![
            filled(rectangle(), ink.clone()).at(0.0, 0.0, 80.0, 80.0),
            filled(NodeKind::Ellipse {}, ink.clone()).at(20.0, 20.0, 40.0, 40.0),
        ],
    };
    let mut lined = text("Sharp", 40.0);
    lined.stroke = Some(Stroke {
        color: Rgba::new(255, 200, 0, 255),
        width: 3.0,
    });
    let mut lean = text("Leaning words", 24.0);
    lean.italic = true;
    let mut graded = text("Graded", 40.0);
    graded.fill = Some(Paint::Linear {
        from: [0.0, 0.0],
        to: [1.0, 0.0],
        stops: stops(),
    });
    let photo = Node {
        photo: Some(Box::new(Photo {
            turns: 1,
            ..Photo::default()
        })),
        ..Node::new(NodeKind::Image {
            asset,
            fit: ImageFit::Cover,
            corner_radius: 10.0,
        })
    };
    Graphic {
        nodes: vec![
            filled(rectangle(), linear).at(20.0, 20.0, 100.0, 80.0),
            filled(NodeKind::Ellipse {}, radial).at(140.0, 20.0, 100.0, 80.0),
            Node {
                rotation: 20.0,
                ..filled(rectangle(), angular).at(260.0, 20.0, 80.0, 80.0)
            },
            Node {
                fill: Some(ink.clone()),
                fills: vec![Coat {
                    opacity: 0.5,
                    blend: BlendMode::Multiply,
                    look: Paint::solid(Rgba::new(255, 0, 0, 255)),
                    hidden: false,
                }],
                stroke: Some(side(LineAlign::Inside)),
                ..Node::new(rectangle()).at(360.0, 20.0, 80.0, 80.0)
            },
            Node {
                stroke: Some(side(LineAlign::Outside)),
                opacity: 0.6,
                ..filled(NodeKind::Ellipse {}, ink.clone()).at(470.0, 30.0, 80.0, 60.0)
            },
            filled(holed, ink).at(20.0, 130.0, 80.0, 80.0),
            photo.at(120.0, 130.0, 120.0, 80.0),
            Node::text(text("Hello Größe fi 123", 32.0)).at(260.0, 130.0, 320.0, 40.0),
            Node::text(lined).at(260.0, 180.0, 160.0, 50.0),
            Node::text(lean).at(20.0, 240.0, 220.0, 40.0),
            Node::text(graded).at(260.0, 240.0, 200.0, 60.0),
            Node {
                rotation: -10.0,
                blend: BlendMode::Multiply,
                ..Node::text(text("Two lines\nof text", 28.0)).at(20.0, 300.0, 200.0, 80.0)
            },
        ],
        ..Graphic::new(f64::from(W), f64::from(H))
    }
}

fn striped() -> Frame {
    let mut picture = Frame::new(300, 300).unwrap();
    for y in 0..300 {
        for x in 0..300 {
            picture.set_pixel(
                x,
                y,
                [(x * 255 / 300) as u8, (y * 255 / 300) as u8, 90, 255],
            );
        }
    }
    picture
}

fn page(fx: &Fixture, graphic: Graphic) -> Project {
    let mut still = Still::new("Page", W, H, graphic);
    still.background = Rgba::new(250, 250, 245, 255);
    let mut project = fx.project.clone();
    reframe_core::apply(
        &mut project,
        reframe_core::Operation::AddStill {
            still: Box::new(still),
        },
    )
    .unwrap();
    project.stills[0].as_project(&project, None)
}

fn sheet_of(project: &Project) -> Sheet {
    Sheet {
        project: project.clone(),
        view: None,
        scale: 1.0,
    }
}

fn has(file: &[u8], words: &str) -> bool {
    file.windows(words.len())
        .any(|part| part == words.as_bytes())
}

#[test]
fn a_still_is_a_page_with_fonts_in_it() {
    let mut fx = Fixture::sized(W, H);
    let asset = fx.image("photo.png", &striped());
    let project = page(&fx, sheet(asset));
    let renderer = Renderer::new(fx.root(), RenderOptions::exact()).unwrap();
    let (file, notes) = renderer
        .pdf(&[sheet_of(&project), sheet_of(&project)], "Two pages")
        .unwrap();
    assert!(file.starts_with(b"%PDF-"));
    assert!(has(&file, "/Count 2") && has(&file, "/ToUnicode"));
    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn what_becomes_a_picture_is_said() {
    let fx = Fixture::sized(W, H);
    let mut boxed = text("In a shadow", 30.0);
    boxed.shadow = Some(Shadow {
        color: Rgba::BLACK,
        dx: 2.0,
        dy: 2.0,
        blur: 3.0,
    });
    let blurred = Node {
        blur: 4.0,
        ..filled(
            NodeKind::Ellipse {},
            Paint::solid(Rgba::new(255, 0, 0, 255)),
        )
        .at(10.0, 10.0, 50.0, 50.0)
    };
    let graphic = Graphic {
        nodes: vec![blurred, Node::text(boxed).at(100.0, 100.0, 300.0, 50.0)],
        ..Graphic::new(f64::from(W), f64::from(H))
    };
    let renderer = Renderer::new(fx.root(), RenderOptions::exact()).unwrap();
    let (file, notes) = renderer.pdf(&[sheet_of(&page(&fx, graphic))], "").unwrap();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].starts_with("Blurred") && notes[1].contains("In a shadow"));
    assert!(!has(&file, "/ToUnicode"));
}

/// As another program shows it: needs `pdftoppm` and `pdftotext` (Poppler).
#[test]
#[ignore = "needs Poppler"]
fn poppler_shows_what_is_exported_as_a_picture() {
    let mut fx = Fixture::sized(W, H);
    let asset = fx.image("photo.png", &striped());
    let project = page(&fx, sheet(asset));
    let renderer = Renderer::new(fx.root(), RenderOptions::exact()).unwrap();
    let (file, _) = renderer.pdf(&[sheet_of(&project)], "Page").unwrap();
    let dir = std::env::temp_dir().join("reframe-pdf");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("page.pdf");
    std::fs::write(&path, file).unwrap();
    let run = |program: &str, args: &[&str]| {
        let done = std::process::Command::new(program)
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{program}: {done:?}");
        String::from_utf8_lossy(&done.stdout).into_owned()
    };
    let words = run("pdftotext", &["-raw", path.to_str().unwrap(), "-"]);
    for said in [
        "Hello Größe fi 123",
        "Sharp",
        "Leaning words",
        "Graded",
        "Two lines",
    ] {
        assert!(words.contains(said), "{said}: {words}");
    }
    let out = dir.join("page");
    run(
        "pdftoppm",
        &[
            "-r",
            "72",
            "-png",
            path.to_str().unwrap(),
            out.to_str().unwrap(),
        ],
    );
    let shown = reframe_media::ImageSource::open(dir.join("page-1.png")).unwrap();
    let shown = shown.frame_at(Ticks::ZERO);
    let own = renderer.render_frame(&project, Ticks::ZERO).unwrap();
    std::fs::write(
        dir.join("own.png"),
        reframe_media::encode_png(&own).unwrap(),
    )
    .unwrap();
    assert_eq!((shown.width(), shown.height()), (W, H));
    // Edges and hinted letters differ by a part of a pixel; larger areas do not.
    let far = own
        .data()
        .iter()
        .zip(shown.data())
        .filter(|(a, b)| a.abs_diff(**b) > 40)
        .count();
    let share = far as f64 / own.data().len() as f64;
    assert!(share < 0.02, "{share}");
}
