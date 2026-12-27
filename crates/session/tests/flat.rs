#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A flat picture becomes text, shapes and what is left.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reframe_core::graphic::{Graphic, Node, NodeKind};
use reframe_core::still::Still;
use reframe_core::{ClipKind, Project, Ticks};
use reframe_frame::Frame;
use reframe_neural::read::Line;
use reframe_render::{RenderOptions, Renderer, node_places};
use reframe_session::audio_engine::silent_factory;
use reframe_session::error::Result;
use reframe_session::pick::Reader;
use reframe_session::schema::ActionResult;
use reframe_session::smart_job::SmartState;
use reframe_session::state::EditorState;
use serde_json::{Value, json};

const W: u32 = 800;
const H: u32 = 1000;

fn call(state: &mut EditorState, name: &str, args: Value) -> ActionResult {
    serde_json::from_str(&state.invoke_json(name, &args.to_string())).unwrap()
}

fn must(state: &mut EditorState, name: &str, args: Value) -> Value {
    let result = call(state, name, args.clone());
    assert!(result.ok, "{name} {args}: {:?}", result.error);
    result.data
}

fn finished(state: &mut EditorState) -> Value {
    let limit = Instant::now() + Duration::from_secs(120);
    while state.smart_status().state == SmartState::Running {
        assert!(Instant::now() < limit, "it never ends");
        state.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(state.smart_status().error, None);
    state.smart_status().data.clone()
}

fn text(x: f64, y: f64, size: f64, words: &str, look: &str) -> String {
    format!(r#"<text x="{x}" y="{y}" font-size="{size}" {look}>{words}</text>"#)
}

fn poster(inside: &str) -> Graphic {
    let svg =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}">{inside}</svg>"#);
    reframe_vector::svg::read(svg.as_bytes()).unwrap().graphic
}

fn draw(graphic: &Graphic, root: &Path) -> Frame {
    let still = Still::new("Poster", W, H, graphic.clone());
    let shown = still.as_project(&Project::untitled(), None);
    let renderer = Renderer::new(root, RenderOptions::default()).unwrap();
    renderer.render_frame(&shown, Ticks::ZERO).unwrap()
}

/// Knows the lines that were drawn, with a bit of room around them.
struct Knows(Mutex<Vec<Line>>);

impl Reader for Knows {
    fn read(&self, picture: &Frame, _: &dyn Fn() -> bool) -> Result<Vec<Line>> {
        assert_eq!((picture.width(), picture.height()), (W, H));
        Ok(self.0.lock().unwrap().clone())
    }
}

fn lines(graphic: &Graphic) -> Vec<Line> {
    let still = Still::new("Poster", W, H, graphic.clone());
    let places = node_places([f64::from(W), f64::from(H)], &still.clip, Ticks::ZERO);
    let mut found = Vec::new();
    graphic.visit(&mut |node| {
        let NodeKind::Text { content, .. } = &node.kind else {
            return;
        };
        let place = places.iter().find(|place| place.node == node.id).unwrap();
        let [l, t, r, b] = place.area;
        found.push(Line {
            text: content.text.clone(),
            sure: 0.99,
            corners: [[l - 6.0, t], [r + 6.0, t], [l - 6.0, b], [r + 6.0, b]],
        });
    });
    found
}

struct Desk {
    state: EditorState,
    dir: tempfile::TempDir,
}

fn desk(picture: &Frame, reader: Option<Arc<dyn Reader>>) -> Desk {
    let dir = tempfile::tempdir().unwrap();
    let file: PathBuf = dir.path().join("Old.png");
    std::fs::write(&file, reframe_media::encode_png(picture).unwrap()).unwrap();
    let mut state = EditorState::with_audio(silent_factory());
    state.set_config_dir(Some(dir.path().join("config")));
    if let Some(reader) = reader {
        state.set_reader(reader);
    }
    let args = json!({ "kind": "photo", "photo": file, "folder": dir.path().join("project") });
    must(&mut state, "new_project", args);
    must(&mut state, "open_graphic", json!({}));
    let id = nodes(&state)[0].id;
    must(&mut state, "select_nodes", json!({ "nodes": [id.0] }));
    Desk { state, dir }
}

fn nodes(state: &EditorState) -> Vec<Node> {
    let ClipKind::Graphic(graphic) = &state.project().stills[0].clip.kind else {
        panic!("no graphic");
    };
    graphic.nodes.clone()
}

fn drawn(state: &EditorState) -> Frame {
    let shown = state.project().stills[0].as_project(state.project(), None);
    let renderer = Renderer::new(state.root(), RenderOptions::default()).unwrap();
    renderer.render_frame(&shown, Ticks::ZERO).unwrap()
}

fn apart(one: &Frame, other: &Frame) -> f64 {
    let all = one.data().iter().zip(other.data());
    let sum: f64 = all.map(|(a, b)| f64::from(a.abs_diff(*b))).sum();
    sum / one.data().len() as f64
}

#[test]
fn a_plain_poster_comes_back_as_it_was_drawn() {
    let inside = [
        r##"<rect width="800" height="1000" fill="#14213d"/>"##.to_owned(),
        r##"<rect x="60" y="640" width="420" height="140" rx="30" fill="#fca311"/>"##.to_owned(),
        r##"<circle cx="620" cy="420" r="110" fill="#e63946"/>"##.to_owned(),
        text(
            60.0,
            200.0,
            120.0,
            "Jazz Night",
            r##"fill="#ffffff" font-family="Anton""##,
        ),
        text(
            60.0,
            320.0,
            48.0,
            "Friday, 8 pm",
            r##"fill="#fca311" font-family="Noto Sans""##,
        ),
        text(
            100.0,
            730.0,
            56.0,
            "Blue Room",
            r##"fill="#14213d" font-family="Playfair Display" font-weight="700""##,
        ),
    ];
    let graphic = poster(&inside.concat());
    let picture = draw(&graphic, Path::new("."));
    let reader = Arc::new(Knows(Mutex::new(lines(&graphic))));
    let mut desk = desk(&picture, Some(reader));
    let state = &mut desk.state;
    let before = state.project().clone();

    // Looking changes nothing and says what was read.
    must(
        state,
        "start_smart",
        json!({ "tool": "take_apart", "look": true }),
    );
    let told = finished(state);
    assert_eq!(told["lines"].as_array().unwrap().len(), 3);
    assert_eq!(state.project().stills, before.stills);

    must(state, "start_smart", json!({ "tool": "take_apart" }));
    let told = finished(state);
    assert_eq!((&told["texts"], &told["layers"]), (&json!(3), &json!(6)));
    let made = nodes(state);
    assert!(made[0].hidden, "the picture itself stays, hidden");
    let names: Vec<&str> = made[1..].iter().map(|node| node.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Background",
            "Rectangle 1",
            "Ellipse 2",
            "Jazz Night",
            "Friday, 8 pm",
            "Blue Room"
        ]
    );
    let fonts = made.iter().filter_map(|node| match &node.kind {
        NodeKind::Text { content, .. } => {
            Some((content.font_family.as_str(), content.size.round() as i64))
        }
        _ => None,
    });
    let fonts: Vec<_> = fonts.collect();
    assert_eq!(
        fonts.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        ["Anton", "Noto Sans", "Playfair Display"]
    );
    for ((_, size), wanted) in fonts.iter().zip([120, 48, 56]) {
        assert!((size - wanted).abs() <= 2, "{size} {wanted}");
    }
    let button = &made[2];
    let NodeKind::Rectangle { corner_radius } = button.kind else {
        panic!("{button:?}");
    };
    assert!((corner_radius - 30.0).abs() < 4.0, "{corner_radius}");
    let mean = apart(&picture, &drawn(state));
    assert!(mean < 1.2, "{mean}");

    must(state, "undo", json!({}));
    assert_eq!(state.project().stills, before.stills);
}

#[test]
fn what_was_not_read_surely_stays_unless_it_is_confirmed() {
    let ground: String = (0..40)
        .map(|i| {
            format!(
                r##"<rect x="0" y="{}" width="800" height="25" fill="hsl({}, 40%, 30%)"/>"##,
                i * 25,
                i * 9
            )
        })
        .collect();
    let line = text(
        100.0,
        480.0,
        90.0,
        "Summer",
        r##"fill="#ffffff" font-family="Inter" font-weight="800""##,
    );
    let graphic = poster(&format!("{ground}{line}"));
    let picture = draw(&graphic, Path::new("."));
    let mut known = lines(&graphic);
    known[0].sure = 0.5;
    known[0].text = "Sumner".to_owned();
    let mut desk = desk(&picture, Some(Arc::new(Knows(Mutex::new(known)))));
    let state = &mut desk.state;
    must(
        state,
        "start_smart",
        json!({ "tool": "take_apart", "look": true }),
    );
    let mut lines = finished(state)["lines"].clone();
    lines[0]["text"] = "Summer".into();
    must(
        state,
        "start_smart",
        json!({ "tool": "take_apart", "lines": lines, "shapes": false }),
    );
    finished(state);
    let made = nodes(state);
    assert_eq!(made.len(), 2);
    assert!(!made[0].hidden, "what is left is still a picture");
    let NodeKind::Text { content, .. } = &made[1].kind else {
        panic!("{:?}", made[1]);
    };
    assert_eq!(
        (content.text.as_str(), content.font_family.as_str()),
        ("Summer", "Inter")
    );
    // Without the words nothing white is left.
    must(
        state,
        "set_layer",
        json!({ "node": made[1].id.0, "set": { "hidden": true } }),
    );
    let left = drawn(state);
    let white = left
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[..3].iter().all(|v| *v > 200));
    assert_eq!(white.count(), 0);
    let wrong = json!({ "tool": "take_apart", "lines": [{ "text": "x" }] });
    must(state, "select_nodes", json!({ "nodes": [made[0].id.0] }));
    assert!(!call(state, "start_smart", wrong).ok);
}

#[test]
fn without_the_model_it_says_which_one() {
    let mut desk = desk(&Frame::filled(W, H, [9, 9, 9, 255]).unwrap(), None);
    desk.state.set_models_dir(desk.dir.path().join("models"));
    let error = call(
        &mut desk.state,
        "start_smart",
        json!({ "tool": "take_apart" }),
    );
    assert!(error.error.unwrap().contains("ppocrv6"));
    let models = reframe_session::downloads::together("ppocr6-small-words");
    let offer = desk.state.model_offer(&models).unwrap().unwrap();
    assert_eq!(offer.models.len(), 3);
}

/// Twenty posters with words, fonts, colours and grounds that people use.
fn twenty() -> Vec<(Vec<&'static str>, String)> {
    let solid = |color: &str| format!(r#"<rect width="800" height="1000" fill="{color}"/>"#);
    let slope = |a: &str, b: &str| {
        format!(
            r##"<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient></defs><rect width="800" height="1000" fill="url(#g)"/>"##
        )
    };
    let dots = |ground: &str, color: &str| {
        let dots = (0..30).map(|i| {
            format!(
                r#"<circle cx="{}" cy="{}" r="{}" fill="{color}"/>"#,
                i * 137 % 800,
                480 + i * 53 % 330,
                14 + i % 5 * 9
            )
        });
        format!("{}{}", solid(ground), dots.collect::<String>())
    };
    let all: [(String, &str, &str, [&str; 4]); 20] = [
        (
            solid("#14213d"),
            "#ffffff",
            "Anton",
            ["Jazz Night", "Friday, 8 pm", "Blue Room", "Doors open at 7"],
        ),
        (
            solid("#f4ecdf"),
            "#3a2618",
            "Playfair Display",
            [
                "Fresh Bread",
                "Baked every morning",
                "Since 1987",
                "Harbour Street 12",
            ],
        ),
        (
            slope("#7f2d0f", "#f2a541"),
            "#ffffff",
            "Oswald",
            [
                "AUTUMN SALE",
                "20% off everything",
                "Until 31 October",
                "In all shops",
            ],
        ),
        (
            solid("#ffffff"),
            "#111111",
            "Inter",
            [
                "Annual Report",
                "Facts and figures",
                "2026",
                "www.example.org",
            ],
        ),
        (
            dots("#0b3954", "#1d5c7f"),
            "#ffd166",
            "Fredoka",
            [
                "Kids Festival",
                "Games and music",
                "5 July, 10-18 h",
                "Free entry",
            ],
        ),
        (
            solid("#1b4332"),
            "#d8f3dc",
            "DM Serif Display",
            [
                "Garden Market",
                "Herbs & flowers",
                "Every Saturday",
                "Old Mill Yard",
            ],
        ),
        (
            slope("#10002b", "#5a189a"),
            "#e0aaff",
            "Space Grotesk",
            [
                "Night Coding",
                "24 hours of ideas",
                "12-13 March",
                "Bring your laptop",
            ],
        ),
        (
            solid("#ffba08"),
            "#370617",
            "Bangers",
            [
                "Comic Fair",
                "Meet the artists",
                "Hall 3",
                "Tickets: 9 euros",
            ],
        ),
        (
            solid("#e9f1f7"),
            "#12344d",
            "Noto Sans",
            [
                "Blutspende",
                "Montag, 14 bis 19 Uhr",
                "Gemeindehaus",
                "Bitte Ausweis mitbringen",
            ],
        ),
        (
            dots("#fdf6e3", "#f1e3bd"),
            "#8a2b1d",
            "Playfair Display",
            [
                "Menu du jour",
                "Soupe à l'oignon",
                "Crème brûlée",
                "Café compris",
            ],
        ),
        (
            solid("#22223b"),
            "#f2e9e4",
            "Bebas Neue",
            [
                "CITY RUN",
                "10 KM THROUGH THE OLD TOWN",
                "START 9:30",
                "REGISTER NOW",
            ],
        ),
        (
            slope("#006d77", "#83c5be"),
            "#ffffff",
            "Noto Sans",
            [
                "Yoga am See",
                "Für Anfänger",
                "Mittwochs um 18 Uhr",
                "Matte mitbringen",
            ],
        ),
        (
            solid("#000000"),
            "#00ff9c",
            "JetBrains Mono",
            [
                "hello, world",
                "Rust for beginners",
                "Room B204",
                "Bring coffee",
            ],
        ),
        (
            solid("#fff1e6"),
            "#d62828",
            "Oswald",
            [
                "¡Fiesta!",
                "Sábado 14 de junio",
                "Plaza Mayor",
                "Entrada libre",
            ],
        ),
        (
            dots("#2b2d42", "#3d405b"),
            "#edf2f4",
            "Inter",
            [
                "Rooftop Cinema",
                "Under open sky",
                "August 21-23",
                "Row A, seat 14",
            ],
        ),
        (
            solid("#ccd5ae"),
            "#283618",
            "Caveat",
            [
                "Farm Shop",
                "Eggs, milk and honey",
                "Open daily",
                "Ring the bell",
            ],
        ),
        (
            solid("#03045e"),
            "#caf0f8",
            "Space Grotesk",
            [
                "Swim School",
                "Courses from age 5",
                "Pool West",
                "Call 555 0199",
            ],
        ),
        (
            slope("#ffcdb2", "#e5989b"),
            "#6d3b47",
            "DM Serif Display",
            [
                "Spring Concert",
                "Choir and strings",
                "Sunday, 5 pm",
                "St Mary's Church",
            ],
        ),
        (
            solid("#fefae0"),
            "#bc6c25",
            "Pacifico",
            ["Ice Cream", "Twelve flavours", "By the lake", "Two for one"],
        ),
        (
            solid("#d00000"),
            "#ffffff",
            "Anton",
            [
                "LAST DAYS",
                "Everything must go",
                "Up to 70% off",
                "Closing 30 June",
            ],
        ),
    ];
    let one = |(ground, color, font, words): (String, &str, &str, [&'static str; 4])| {
        let look = format!(r#"fill="{color}" font-family="{font}""#);
        let places = [(180.0, 110.0), (290.0, 46.0), (420.0, 60.0), (930.0, 34.0)];
        let lines = words.iter().zip(places).map(|(words, (y, size))| {
            // As wide as there is room.
            let most = 1050.0 / words.chars().count() as f64;
            text(
                60.0,
                y,
                f64::min(size, most),
                &words.replace('&', "&amp;"),
                &look,
            )
        });
        (
            words.to_vec(),
            format!("{ground}{}", lines.collect::<String>()),
        )
    };
    all.into_iter().map(one).collect()
}

/// `REFRAME_READ=<folder>` with the three files of the model: which share of the words comes out right, how long
/// it takes, and how near the result is to the picture.
#[test]
#[ignore = "needs the model, 31 MB"]
fn twenty_flat_posters_with_known_text() {
    let models = PathBuf::from(std::env::var("REFRAME_READ").unwrap());
    let (mut right, mut all, mut fonts, mut texts) = (0, 0, 0, 0);
    let mut apart_in_all = 0.0;
    for (index, (words, inside)) in twenty().into_iter().enumerate() {
        let graphic = poster(&inside);
        let picture = draw(&graphic, Path::new("."));
        let mut desk = desk(&picture, None);
        let state = &mut desk.state;
        state.set_models_dir(models.clone());
        let start = Instant::now();
        must(state, "start_smart", json!({ "tool": "take_apart" }));
        let told = finished(state);
        let took = start.elapsed();
        let mut wanted_font = None;
        graphic.visit(&mut |node| {
            if let NodeKind::Text { content, .. } = &node.kind {
                wanted_font = Some(content.font_family.clone());
            }
        });
        let mut read: Vec<String> = Vec::new();
        for node in nodes(state) {
            if let NodeKind::Text { content, .. } = &node.kind {
                read.extend(content.text.split_whitespace().map(str::to_owned));
                texts += 1;
                fonts += usize::from(Some(&content.font_family) == wanted_font.as_ref());
            }
        }
        let wanted: Vec<&str> = words
            .iter()
            .flat_map(|line| line.split_whitespace())
            .collect();
        let mut left = read.clone();
        let found = wanted.iter().filter(|word| {
            let at = left.iter().position(|own| own == *word);
            at.map(|at| left.remove(at)).is_some()
        });
        let found = found.count();
        (right, all) = (right + found, all + wanted.len());
        let after = drawn(state);
        let mean = apart(&picture, &after);
        apart_in_all += mean;
        println!(
            "{index:>2} {found}/{} {took:?} {mean:.2} {} {:?}",
            wanted.len(),
            told["layers"],
            (left, &told["still_in_the_picture"])
        );
        if let Ok(folder) = std::env::var("REFRAME_OUT") {
            let save = |name: &str, frame: &Frame| {
                let file = Path::new(&folder).join(format!("{index:02}-{name}.png"));
                std::fs::write(file, reframe_media::encode_png(frame).unwrap()).unwrap();
            };
            save("a", &picture);
            save("b", &after);
        }
    }
    println!(
        "words {right}/{all}, fonts {fonts}/{texts}, difference {:.2}",
        apart_in_all / 20.0
    );
    assert!(right * 100 >= all * 90);
}
