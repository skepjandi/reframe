//! Pages from elsewhere: what is left is allowed, and what is not is told.
#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use reframe_html::check;
use reframe_html::clean::{Cleaned, Files, Unclean, clean};

/// One style sheet and one picture.
struct Beside;

impl Files for Beside {
    fn style(&mut self, address: &str) -> Option<String> {
        let css = "h1 { color: red } .pic { background: url(../img/a.png) no-repeat }";
        (address == "css/main.css").then(|| css.to_owned())
    }

    fn picture(&mut self, address: &str) -> Option<u64> {
        let known = ["a.png", "css/../img/a.png", "data:image/png;base64,AA=="];
        known.contains(&address).then_some(7)
    }
}

fn cleaned(html: &str) -> Cleaned {
    let made = clean(html, (1920, 1080), &mut Beside).unwrap();
    let problems = check(&made.html).err();
    assert_eq!(problems, None, "{}", made.html);
    made
}

fn told(made: &Cleaned, part: &str) -> bool {
    made.notes.iter().any(|note| note.contains(part))
}

#[test]
fn programs_are_left_out_and_told_first() {
    let made = cleaned(
        "<html><head><script>1</script></head><body onload='x()'><p onclick=\"y()\">Hi</p>\
         <script>document.write('no')</script><noscript>Shown</noscript></body></html>",
    );
    assert!(made.html.contains("<p>Hi</p>"));
    assert!(made.html.contains("Shown"));
    assert!(!made.html.contains("no'"));
    assert!(made.notes[0].contains("programs"));
}

#[test]
fn broken_html_is_repaired_as_browsers_do() {
    let made = cleaned("<h1>One<p>Two<p>Three <b>bold<li>Item<br>two");
    for words in ["One", "Two", "Three", "bold", "Item"] {
        assert!(made.html.contains(words), "{words}: {}", made.html);
    }
    cleaned("<table>text<tr><td>1<td>2</table><ul>loose<li>x</ul><dl>loose<dt>a<dd>b</dl>");
}

#[test]
fn what_is_not_known_becomes_what_is() {
    let made = cleaned(
        "<body><a href=https://example.com class=\"link\">Go</a><my-card>Card</my-card>\
         <form><fieldset><input value=1><label>Name</label></fieldset></form>\
         <table><caption>Prices</caption><tr><td>1</td></tr></table>",
    );
    assert!(made.html.contains("<span class=\"link\">Go</span>"));
    assert!(made.html.contains("<span>Card</span>"));
    assert!(made.html.contains("<div>Prices</div><table>"));
    assert!(told(&made, "`<input>`"));
    assert!(!made.html.contains("example.com"));
}

#[test]
fn styles_keep_what_is_allowed() {
    let made = cleaned(
        "<style>@import url(https://example.com/x.css);\n\
         @layer base { .kept { color: #123456 } }\n\
         .a { color: blue; transition: all 1s; margin: 3px }\n\
         .a:hover { color: green }\n\
         @media (max-width: 600px) { .a { cursor: pointer; padding: 1px } }\n\
         @keyframes in { from { opacity: 0; cursor: help } to { opacity: 1 } }</style>\
         <p class=a style=\"width: 3px; cursor: pointer; height: 4px\">Text</p>",
    );
    for kept in [
        ".kept { color: #123456 }",
        "color: blue;",
        "margin: 3px",
        "padding: 1px",
        "opacity: 0;",
        "opacity: 1",
        "width: 3px;",
        "height: 4px",
    ] {
        assert!(made.html.contains(kept), "{kept}: {}", made.html);
    }
    for gone in [
        "@import",
        "@layer",
        "transition",
        "hover",
        "cursor",
        "example",
    ] {
        assert!(!made.html.contains(gone), "{gone}: {}", made.html);
    }
    assert!(told(&made, "transition"));
}

#[test]
fn files_beside_the_page_come_along() {
    let made = cleaned(
        "<link rel=stylesheet href=css/main.css><link rel=stylesheet href=https://example.com/a.css>\
         <h1 class=pic>Hi</h1><img src=a.png alt=\"A &quot;b&quot;\"><img src=missing.png>\
         <img src='data:image/png;base64,AA=='>",
    );
    assert!(made.html.contains("color: red"));
    assert!(made.html.contains("url(media:7)"));
    assert_eq!(made.html.matches("src=\"media:7\"").count(), 2);
    assert!(told(&made, "missing.png"));
    assert!(told(&made, "example.com/a.css"));
}

#[test]
fn a_page_that_is_allowed_stays_as_it_is_drawn() {
    let page = "<!doctype html><html lang=\"en\"><head><meta name=\"size\" content=\"1080x1920\">\
                <title>A &amp; b</title><style>:root { --c: red; } h1 { color: var(--c); }</style>\
                </head><body class=\"x\"><h1 id=\"t\" data-control=\"Title\">1 &lt; 2</h1>\
                <svg viewBox=\"0 0 10 10\"><linearGradient id=\"g\"><stop offset=\"1\"></stop>\
                </linearGradient><path d=\"M0 0h5\"/></svg></body></html>";
    let made = cleaned(page);
    assert_eq!(made.notes, Vec::<String>::new());
    let (old, new) = (check(page).unwrap(), check(&made.html).unwrap());
    assert_eq!((new.width, new.height), (1080, 1920));
    assert_eq!(new.texts[0].words, old.texts[0].words);
    assert_eq!(new.values[0].value, "red");
    let again = cleaned(&made.html);
    assert_eq!(again.html, made.html, "a second time changes nothing");
}

#[test]
fn nothing_and_too_much_are_refused() {
    let of = |html: &str| clean(html, (100, 100), &mut Beside);
    assert_eq!(of(""), Err(Unclean::Nothing));
    assert_eq!(of("<script>1</script>"), Err(Unclean::Nothing));
    assert_eq!(of(&"<p>x</p>".repeat(3_000)), Err(Unclean::TooMuch));
    let deep = format!("{}x", "<div>".repeat(5_000));
    assert!(of(&deep).is_ok_and(|made| check(&made.html).is_ok()));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever comes in, what comes out is allowed or there is nothing.
    #[test]
    fn what_comes_out_is_always_allowed(
        parts in prop::collection::vec(prop_oneof![
            Just("<ul>"), Just("</ul>"), Just("<li>"), Just("<p>"), Just("<table>"),
            Just("<tr>"), Just("<td>"), Just("</table>"), Just("<svg>"), Just("</svg>"),
            Just("<text>"), Just("<h2>"), Just("<button>"), Just("<a href='x\"y'>"),
            Just("<div style=\"color:red;foo:bar;width:calc(1px\">"), Just("<dl>"), Just("<dt>"),
            Just("<style>a{b:c;color:red}@x y;p:hover{}"), Just("</style>"), Just("<!--"),
            Just("-->"), Just("&amp"), Just("&#0;"), Just("words"), Just("<img src=a.png>"),
            Just("<p id=a id=b data-control='x'>"), Just("<select>"), Just("<title>"),
            Just("}"), Just("\""), Just("<foreignObject>"), Just("<caption>"), Just("<body x=1>"),
        ], 0..25),
    ) {
        if let Ok(made) = clean(&parts.concat(), (640, 480), &mut Beside) {
            prop_assert_eq!(check(&made.html).err(), None);
        }
    }
}

#[test]
fn lines_of_tables_stay() {
    let made = cleaned(
        "<style>table { border-collapse : collapse; color: #123456 } \
         .b { border-collapse: separate }</style>\
         <table style=\"border-collapse:collapse\"><tr><td>1</td></tr></table>",
    );
    assert!(!made.html.contains("collapse: collapse") && !made.html.contains("collapse:collapse"));
    assert_eq!(
        made.html.matches("border-spacing: 0").count(),
        2,
        "{}",
        made.html
    );
    assert!(made.html.contains("border-collapse: separate"));
}
