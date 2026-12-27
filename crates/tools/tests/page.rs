#![allow(clippy::unwrap_used, clippy::panic)]
//! Scenes in HTML as a model writes and changes them.

mod common;

use common::Bench;
use reframe_core::{ClipKind, Id};
use serde_json::{Value, json};

const PLANS: &str = r##"<meta name="size" content="64x36">
<style>
:root { --accent: #1144cc; }
@keyframes rise { from { opacity: 0; } to { opacity: 1; } }
h1 { color: var(--accent); animation: rise 0.5s both; }
</style>
<h1 id="title" data-control="Title">Three plans for everybody</h1>
<ul id="plans"><li id="free">Free</li><li id="plus">Plus</li></ul>
"##;

struct Pages(Bench);

impl Pages {
    fn new() -> Pages {
        let mut bench = Bench::new();
        bench.edit(json!([{ "do": "add_media", "media": bench.video.0 }]));
        Pages(bench)
    }

    fn request(&self, mut fields: Value) -> Value {
        fields["label"] = "Page".into();
        fields["base_revision"] = self.0.state.revision().into();
        fields
    }

    fn edit(&mut self, fields: Value) -> Value {
        let request = self.request(fields);
        self.0.ok("edit_page", request)
    }

    fn add(&mut self) -> u64 {
        let made = self.edit(json!({ "html": PLANS, "at": 1 }));
        made["clip"].as_u64().unwrap()
    }

    fn html(&self, clip: u64) -> String {
        match &self.0.state.project().clip(Id(clip)).unwrap().kind {
            ClipKind::Page(page) => page.html().to_owned(),
            _ => panic!("no page"),
        }
    }
}

#[test]
fn a_page_becomes_a_clip_and_says_what_is_in_it() {
    let mut pages = Pages::new();
    let made = pages.edit(json!({ "html": PLANS, "at": 1 }));
    assert_eq!((&made["from"], &made["to"]), (&json!("1"), &json!("1.5")));
    assert_eq!(made["page"]["own_shape"], false, "it covers the video");
    assert_eq!(
        made["page"]["elements"],
        json!(["title", "free", "plus", "plans"])
    );
    let clip = made["clip"].as_u64().unwrap();
    let read = pages.0.ok("get_clips", json!({ "clips": [clip] }));
    assert_eq!(read["clips"][0]["html"], PLANS);
    assert_eq!(read["clips"][0]["page"]["controls"][0]["name"], "Title");
}

#[test]
fn a_shorter_headline_changes_one_text_and_nothing_else() {
    let mut pages = Pages::new();
    let clip = pages.add();
    let text = json!({ "do": "text", "element": "title", "value": "Three plans" });
    pages.edit(json!({ "clip": clip, "edits": [text] }));
    let wanted = PLANS.replace("Three plans for everybody", "Three plans");
    assert_eq!(pages.html(clip), wanted);
    assert!(pages.0.state.undo().unwrap());
    assert_eq!(pages.html(clip), PLANS);
}

#[test]
fn every_kind_of_edit_changes_its_place() {
    let mut pages = Pages::new();
    let clip = pages.add();
    pages.edit(json!({ "clip": clip, "edits": [
        { "do": "style", "element": "plus", "name": "color", "value": "red" },
        { "do": "attribute", "element": "plans", "name": "class", "value": "wide" },
        { "do": "after", "element": "plus", "value": "<li id=\"team\">Team</li>" },
        { "do": "replace", "element": "free", "value": "<li id=\"none\">Nothing</li>" },
        { "do": "rule", "name": "h1", "value": "color: black;" },
        { "do": "rule", "name": "li", "value": "margin: 1px;" },
        { "do": "replace", "element": "title" },
    ] }));
    let wanted = PLANS
        .replace(
            "<h1 id=\"title\" data-control=\"Title\">Three plans for everybody</h1>",
            "",
        )
        .replace(
            "<ul id=\"plans\"><li id=\"free\">Free</li><li id=\"plus\">Plus</li></ul>",
            "<ul class=\"wide\" id=\"plans\"><li id=\"none\">Nothing</li>\
             <li style=\"color: red\" id=\"plus\">Plus</li><li id=\"team\">Team</li></ul>",
        )
        .replace(
            "h1 { color: var(--accent); animation: rise 0.5s both; }\n",
            "h1 { color: black; }\nli { margin: 1px; }\n",
        );
    assert_eq!(pages.html(clip), wanted);
}

#[test]
fn mistakes_say_where_and_what_to_do_instead() {
    let mut pages = Pages::new();
    let clip = pages.add();
    let before = pages.html(clip);
    let mut fails = |fields: Value| {
        let request = pages.request(fields);
        pages.0.fails("edit_page", request)
    };
    let bad = PLANS
        .replace("opacity: 0;", "perspective: 3px;")
        .replace("animation:", "transition:");
    let error = fails(json!({ "html": bad, "at": 0 }));
    assert!(error.message.contains("line 4: `perspective`"), "{error}");
    assert!(error.message.contains("line 5: `transition`"), "{error}");
    assert!(error.message.contains("use `animation`"), "{error}");
    let text = json!({ "do": "text", "element": "titel", "value": "x" });
    let error = fails(json!({ "clip": clip, "edits": [text] }));
    assert_eq!(error.edit, Some(1));
    assert!(error.choices.contains(&"title".to_owned()), "{error:?}");
    let script = json!({ "do": "after", "element": "title", "value": "<script></script>" });
    let ok = json!({ "do": "text", "element": "title", "value": "x" });
    let error = fails(json!({ "clip": clip, "edits": [ok, script] }));
    assert_eq!(error.edit, Some(2));
    assert_eq!(pages.html(clip), before, "all or nothing");
}

#[test]
fn the_brand_arrives_as_variables() {
    let mut pages = Pages::new();
    let page = PLANS.replace("var(--accent)", "var(--brand-accent)");
    let told = pages.edit(json!({ "html": page, "at": 1 }));
    assert!(told["notes"][0].as_str().unwrap().contains("no brand kit"));
    pages
        .0
        .edit(json!([{ "do": "brand_kit", "kit": "studio" }]));
    let told = pages.edit(json!({ "html": page, "at": 3 }));
    let clip = told["clip"].as_u64().unwrap();
    let brand = pages.0.state.project().brand.clone().unwrap();
    let (_, accent) = &brand.variables()[4];
    let line = format!(":root {{ --brand-accent: {accent}; }}");
    assert!(pages.html(clip).contains(&line), "{}", pages.html(clip));
}

#[test]
fn a_page_becomes_a_graphic_for_single_things() {
    let mut pages = Pages::new();
    let clip = pages.add();
    let text = json!({ "do": "text", "element": "title", "value": "Two plans" });
    let made = pages.edit(json!({ "clip": clip, "edits": [text], "to_graphic": true }));
    assert_eq!(made["clip"], clip, "it stays the same clip");
    assert!(made["graphic"].to_string().contains("Two plans"), "{made}");
    let request = pages.request(json!({ "clip": clip, "to_graphic": true }));
    let error = pages.0.fails("edit_page", request);
    assert!(error.message.contains("no HTML page"), "{error}");
}
