//! Small changes: what is asked for changes, and nothing beside it.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::ops::Range;

use reframe_html::check;
use reframe_html::edit::{
    Spot, element, with_attribute, with_first_styles, with_inserted, with_rule, with_styles,
    with_words,
};

const PAGE: &str = r#"<!doctype html>
<html>
<head>
<meta name="size" content="1920x1080">
<style>
@keyframes in { from { opacity: 0; } to { opacity: 1; } }
#title,  .big { color: red; }
#title { font-size: 3vmin; }
</style>
</head>
<body>
<h1 id="title" class="big" title="a > b" style="margin: 1px; font-family: 'A; b'">Hi <b>you</b></h1>
<p data-control="Text">Words</p>
<img id="pic" src="media:4" alt="">
</body>
</html>
"#;

fn at(name: &str) -> Range<usize> {
    element(PAGE, &check(PAGE).unwrap(), name).unwrap()
}

/// The page is allowed after the change, and is `PAGE` with `new` in place of `old`.
fn is(made: &str, old: &str, new: &str) {
    assert_eq!(made, PAGE.replacen(old, new, 1));
    check(made).unwrap();
}

#[test]
fn words_go_in_as_words() {
    let made = with_words(PAGE, &at("title"), "1 < 2").unwrap();
    is(&made, "Hi <b>you</b>", "1 &lt; 2");
    let made = with_words(PAGE, &at("Text"), "New").unwrap();
    is(&made, "Words", "New");
    assert_eq!(with_words(PAGE, &at("pic"), "x"), None);
}

#[test]
fn an_element_is_found_by_its_id_or_control() {
    let page = check(PAGE).unwrap();
    assert_eq!(&PAGE[at("Text")], r#"<p data-control="Text">Words</p>"#);
    assert!(PAGE[at("title")].starts_with("<h1 id") && PAGE[at("title")].ends_with("</h1>"));
    assert_eq!(element(PAGE, &page, "nobody"), None);
}

#[test]
fn styles_of_one_element_change_one_by_one() {
    let of = |name: &str, value: Option<&str>| (name.to_owned(), value.map(str::to_owned));
    let changes = [of("margin", Some("2px")), of("color", Some("blue"))];
    let made = with_styles(PAGE, &at("title"), &changes).unwrap();
    is(
        &made,
        "margin: 1px; font-family: 'A; b'",
        "margin: 2px; font-family: 'A; b'; color: blue",
    );
    let gone = [of("margin", None), of("font-family", None)];
    let made = with_styles(PAGE, &at("title"), &gone).unwrap();
    is(&made, " style=\"margin: 1px; font-family: 'A; b'\"", "");
    let made = with_styles(PAGE, &at("Text"), &[of("color", Some("blue"))]).unwrap();
    is(&made, "<p data", "<p style=\"color: blue\" data");
}

#[test]
fn attributes_and_neighbours() {
    let made = with_attribute(PAGE, &at("pic"), "alt", Some("a \"b\"")).unwrap();
    is(&made, "alt=\"\"", "alt=\"a &quot;b&quot;\"");
    let made = with_attribute(PAGE, &at("title"), "class", None).unwrap();
    is(&made, " class=\"big\"", "");
    for (spot, old, new) in [
        (Spot::Before, "<h1 id", "<hr><h1 id"),
        (Spot::After, "</h1>", "</h1><hr>"),
        (Spot::First, ">Hi ", "><hr>Hi "),
        (Spot::Last, "</b></h1>", "</b><hr></h1>"),
    ] {
        is(
            &with_inserted(PAGE, &at("title"), spot, "<hr>").unwrap(),
            old,
            new,
        );
    }
    assert_eq!(with_inserted(PAGE, &at("pic"), Spot::First, "x"), None);
}

#[test]
fn rules_are_exchanged_added_and_taken_away() {
    is(
        &with_rule(PAGE, "#title, .big", "color: blue;"),
        "#title,  .big { color: red; }",
        "#title, .big { color: blue; }",
    );
    is(
        &with_rule(PAGE, "@keyframes in", "to { opacity: 0.5; }"),
        "@keyframes in { from { opacity: 0; } to { opacity: 1; } }",
        "@keyframes in { to { opacity: 0.5; } }",
    );
    is(
        &with_rule(PAGE, "#title", ""),
        "#title { font-size: 3vmin; }",
        "",
    );
    is(
        &with_rule(PAGE, "p", "color: blue"),
        "3vmin; }\n",
        "3vmin; }\np { color: blue }\n",
    );
    let bare = "<meta name=\"size\" content=\"100x100\"><p id=\"a\">x</p>";
    let made = with_rule(bare, "p", "color: blue");
    assert!(made.contains("<style>\np { color: blue }\n</style>"));
    check(&made).unwrap();
    is(
        &with_first_styles(PAGE, ":root { --a: 1; }"),
        "<style>\n",
        "<style>\n:root { --a: 1; }\n",
    );
}
