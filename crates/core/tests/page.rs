//! Pages: scenes in HTML and CSS as clips of a project.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use proptest::prelude::*;
use reframe_core::graphic::Fit;
use reframe_core::graphic::control::ControlKind;
use reframe_core::op::Edge;
use reframe_core::page::{MAX_PAGE_BYTES, Page};
use reframe_core::project::{AssetKind, Id, TrackKind};
use reframe_core::{ClipKind, OpError, Operation, Project, Ticks};
use serde_json::{Value, json};

fn html(picture: Id) -> String {
    format!(
        r#"<!doctype html>
<html>
<head>
<meta name="size" content="1920x1080">
<style>
:root {{ --title-color: #ffcc00; --turns: 3; --gap: 24px; }}
@keyframes rise {{ from {{ opacity: 0; }} to {{ opacity: 1; }} }}
#title {{ color: var(--title-color); animation: rise 2s both; }}
</style>
</head>
<body>
<h1 id="title" data-control="Headline">Fish &amp; chips</h1>
<img id="photo" src="media:{picture}" alt="">
</body>
</html>
"#
    )
}

struct Scene {
    project: Project,
    clip: Id,
    picture: Id,
    other: Id,
    video: Id,
}

fn scene() -> Scene {
    let mut f = fixture();
    let project = &mut f.project;
    let other = import(project, AssetKind::Image, "media/other.png");
    let track = add_track(project, TrackKind::Overlay);
    let kind = ClipKind::Page(Box::new(Page::new(html(f.image))));
    let add = Operation::AddClip {
        track,
        kind,
        start: secs(1),
        duration: secs(4),
        trim_in: Ticks::ZERO,
    };
    let clip = ok(project, add).created[0];
    Scene {
        project: f.project,
        clip,
        picture: f.image,
        other,
        video: f.video,
    }
}

impl Scene {
    fn page(&self) -> &Page {
        match &self.project.timeline.clip(self.clip).unwrap().kind {
            ClipKind::Page(page) => page,
            _ => panic!("a page"),
        }
    }

    fn set(&mut self, name: &str, value: Value) -> Result<(), OpError> {
        let (clip, name) = (self.clip, name.to_owned());
        let set = Operation::SetControl { clip, name, value };
        reframe_core::apply(&mut self.project, set).map(drop)
    }

    fn value(&self, name: &str) -> Value {
        let controls = self.page().controls();
        let mut controls = controls.into_iter();
        let found = controls.find(|(control, _)| control.name == name);
        found.expect("a control").1
    }

    fn swap(&self, html: &str) -> Operation {
        Operation::SetPage {
            clip: self.clip,
            html: html.to_owned(),
            fit: None,
        }
    }
}

fn read(json: &str) -> Project {
    Project::from_json(json).unwrap()
}

#[test]
fn a_page_says_its_size_its_length_and_what_can_be_changed() {
    let scene = scene();
    let page = scene.page();
    assert_eq!(page.size(), Some([1920, 1080]));
    assert_eq!(page.length(), Some(secs(2)));
    assert_eq!(page.first_words(), Some("Fish & chips"));
    assert_eq!(page.assets(), [scene.picture]);
    let names: Vec<(String, Value)> = page
        .controls()
        .into_iter()
        .map(|(control, value)| (control.name, value))
        .collect();
    assert_eq!(
        names,
        [
            ("Headline".to_owned(), json!("Fish & chips")),
            ("Title color".to_owned(), json!("#ffcc00")),
            ("Turns".to_owned(), json!(3.0)),
            ("Gap".to_owned(), json!("24px")),
            ("Photo".to_owned(), json!(scene.picture.0)),
        ]
    );
    assert!(matches!(page.controls()[1].0.kind, ControlKind::Color {}));
}

#[test]
fn a_control_changes_its_place_in_the_text_and_nothing_else() {
    let mut scene = scene();
    let before = scene.page().html().to_owned();
    scene.set("Headline", json!("<b>1 < 2</b>")).unwrap();
    assert_eq!(scene.value("Headline"), json!("<b>1 < 2</b>"));
    scene.set("Headline", json!("Fish & chips")).unwrap();
    assert_eq!(scene.page().html(), before);

    scene.set("Title color", json!("#00FF0080")).unwrap();
    scene.set("--turns", json!(5)).unwrap();
    let changed = before
        .replace("#ffcc00", "#00FF0080")
        .replace("--turns: 3", "--turns: 5");
    assert_eq!(scene.page().html(), changed);

    let (picture, other) = (scene.picture, scene.other);
    assert_eq!(scene.value("Photo"), json!(picture.0));
    scene.set("Photo", json!(other.0)).unwrap();
    assert_eq!(scene.page().assets(), [other]);
    let video = scene.video;
    assert!(scene.set("Photo", json!(video.0)).is_err());
    assert!(scene.set("Photo", Value::Null).is_err());

    assert!(matches!(
        scene.set("Subtitle", json!("x")),
        Err(OpError::MissingControl(_))
    ));
}

#[test]
fn a_value_brings_in_nothing_but_itself() {
    let mut scene = scene();
    let before = scene.page().html().to_owned();
    for bad in [
        "red; --more: 1",
        "red; } body { color: blue",
        "</style><h1 id=\"new\">x</h1><style>",
        "",
        "url(https://example.com/x.png)",
        "#ffcc00 /*",
    ] {
        for name in ["Title color", "Gap"] {
            assert!(scene.set(name, json!(bad)).is_err(), "{name}: {bad}");
        }
    }
    assert!(scene.set("Turns", json!(true)).is_err());
    assert_eq!(scene.page().html(), before);
}

#[test]
fn a_whole_page_an_element_and_a_picture_are_replaced() {
    let mut scene = scene();
    let (clip, picture, other) = (scene.clip, scene.picture, scene.other);
    let element = |html: &str| Operation::SetPageElement {
        clip,
        element: "title".to_owned(),
        html: html.to_owned(),
    };
    ok(&mut scene.project, element(r#"<h2 id="title">New</h2>"#));
    assert!(
        scene
            .page()
            .html()
            .contains("<h2 id=\"title\">New</h2>\n<img")
    );
    ok(&mut scene.project, element(""));
    assert!(!scene.page().html().contains("<h2"));
    let gone = fails(&mut scene.project, element("x"));
    assert!(matches!(gone, OpError::MissingElement(_)));

    let swap = |old, new| Operation::SetPagePicture { clip, old, new };
    ok(&mut scene.project, swap(picture, other));
    assert_eq!(scene.page().assets(), [other]);
    let video = scene.video;
    fails(&mut scene.project, swap(other, video));
    fails(&mut scene.project, swap(picture, other));

    let whole = Operation::SetPage {
        clip,
        html: html(picture),
        fit: Some(Fit::Own),
    };
    ok(&mut scene.project, whole);
    assert_eq!(scene.page().fit, Fit::Own);
    assert_eq!(scene.page().html(), html(picture));
}

#[test]
fn what_the_checker_refuses_does_not_come_in() {
    let mut scene = scene();
    let script = html(scene.picture).replace("<body>", "<body><script>1</script>");
    let refused = fails(&mut scene.project.clone(), scene.swap(&script));
    assert!(matches!(refused, OpError::BadPage(why) if why.contains("line")));
    let large = scene.swap(&" ".repeat(MAX_PAGE_BYTES + 1));
    fails(&mut scene.project, large);
    let nobody = scene.swap(&html(Id(99_999)));
    fails(&mut scene.project, nobody);
    let main = scene.project.timeline.main.clips[0].id;
    let elsewhere = Operation::SetPage {
        clip: main,
        html: html(scene.picture),
        fit: None,
    };
    let not = fails(&mut scene.project, elsewhere);
    assert_eq!(not, OpError::NotAPage(main));
}

#[test]
fn a_project_with_a_refused_page_opens_and_keeps_it() {
    let scene = scene();
    let picture = scene.picture;
    let mut file: Value = serde_json::from_str(&scene.project.to_json().unwrap()).unwrap();
    let place = "/timeline/overlay/0/clips/0/kind/html";
    let newer = html(picture).replace("<body>", "<body><hologram>1</hologram>");
    *file.pointer_mut(place).unwrap() = json!(newer);
    let mut project = read(&file.to_string());
    let opened = Scene { project, ..scene };
    assert_eq!(opened.page().html(), newer);
    assert!(opened.page().problem().unwrap().starts_with("line "));
    assert_eq!(opened.page().length(), None);
    assert!(opened.page().controls().is_empty());
    // It may be shown again, so its picture stays.
    project = opened.project;
    fails(&mut project, Operation::RemoveAsset { asset: picture });
    assert_eq!(read(&project.to_json().unwrap()), project);
}

#[test]
fn a_picture_that_a_page_shows_is_not_removed() {
    let mut scene = scene();
    let asset = scene.picture;
    fails(&mut scene.project, Operation::RemoveAsset { asset });
    let clip = scene.project.timeline.clip(scene.clip).unwrap();
    assert!(clip.uses(asset));
    assert!(!clip.uses(scene.other));
    let asset = scene.other;
    ok(&mut scene.project, Operation::RemoveAsset { asset });
}

#[test]
fn the_right_half_goes_on_where_the_left_one_stopped() {
    let mut scene = scene();
    let clip = scene.clip;
    let split = Operation::SplitClip { clip, at: secs(2) };
    let right = ok(&mut scene.project, split).created[0];
    let right = scene.project.timeline.clip(right).unwrap();
    assert_eq!(right.trim_in, secs(1));
    let shown = |clip: &reframe_core::Clip, at| clip.source_time_at(at).unwrap();
    assert_eq!(shown(right, secs(2)), secs(1));

    let trim = Operation::TrimClip {
        clip,
        edge: Edge::Head,
        delta: Ticks(SEC / 2),
        ripple: false,
    };
    ok(&mut scene.project, trim);
    let left = scene.project.timeline.clip(clip).unwrap();
    assert_eq!(left.trim_in, Ticks(SEC / 2));
}

/// The version an app must know to open the file, as 1.1.3 (format 7) works it out too.
fn needs(project: &Project) -> Value {
    let file: Value = serde_json::from_str(&project.to_json().unwrap()).unwrap();
    assert_eq!(file["format_version"], 8);
    let least = file.get("min_version");
    least.unwrap_or(&file["format_version"]).clone()
}

#[test]
fn an_older_app_is_told_that_it_is_too_old() {
    let mut scene = scene();
    let clip = scene.clip;
    assert_eq!(needs(&scene.project), 8);
    let compound = Operation::CreateCompound { clips: vec![clip] };
    let made = ok(&mut scene.project, compound);
    assert_eq!(needs(&scene.project), 8, "also inside of a compound clip");
    ok(&mut scene.project, made.inverse);
    ok(
        &mut scene.project,
        Operation::DeleteClip {
            clip,
            ripple: false,
        },
    );
    assert_eq!(needs(&scene.project), 7);
}

#[derive(Debug, Clone)]
enum Step {
    Words(String),
    Color([u8; 4]),
    Number(i32),
    Element(String),
    Picture,
    Whole,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        "[^\0]{0,20}".prop_map(Step::Words),
        any::<[u8; 4]>().prop_map(Step::Color),
        (-20_000..=20_000).prop_map(Step::Number),
        "[a-zA-Z ]{0,12}".prop_map(Step::Element),
        Just(Step::Picture),
        Just(Step::Whole),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever is done to a page is saved, loaded and undone without a difference.
    #[test]
    fn saved_loaded_and_undone_without_a_difference(
        steps in prop::collection::vec(step(), 1..12),
    ) {
        let mut scene = scene();
        let (clip, picture, other) = (scene.clip, scene.picture, scene.other);
        let control = |name: &str, value: Value| Operation::SetControl {
            clip,
            name: name.to_owned(),
            value,
        };
        for step in steps {
            let op = match step {
                Step::Words(words) => control("Headline", json!(words)),
                Step::Color([r, g, b, a]) => {
                    control("Title color", json!(format!("#{r:02X}{g:02X}{b:02X}{a:02X}")))
                }
                Step::Number(number) => control("Turns", json!(number)),
                Step::Element(words) => Operation::SetPageElement {
                    clip,
                    element: "title".to_owned(),
                    html: format!(r#"<h1 id="title" data-control="Headline">{words}</h1>"#),
                },
                Step::Picture => {
                    let old = scene.page().assets()[0];
                    let new = if old == picture { other } else { picture };
                    Operation::SetPagePicture { clip, old, new }
                }
                Step::Whole => scene.swap(&html(picture)),
            };
            let before = scene.project.clone();
            let done = ok(&mut scene.project, op);
            prop_assert_eq!(&read(&scene.project.to_json().unwrap()), &scene.project);
            prop_assert!(scene.page().problem().is_none());
            let mut undone = scene.project.clone();
            ok(&mut undone, done.inverse);
            prop_assert_eq!(undone.to_json().unwrap(), before.to_json().unwrap());
        }
    }
}
