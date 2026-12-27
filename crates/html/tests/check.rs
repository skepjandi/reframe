//! Pages that are read, and pages from somebody who means harm.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proptest::prelude::*;
use reframe_html::{MAX_BYTES, Page, Problem, ValueKind, check, escaped};

const SIZE: &str = "<meta name=\"size\" content=\"1920x1080\">";

fn page(inside: &str) -> Result<Page, Vec<Problem>> {
    check(&format!("{SIZE}{inside}"))
}

fn styled(css: &str) -> Result<Page, Vec<Problem>> {
    page(&format!("<style>{css}</style><div class=\"a\">Hello</div>"))
}

#[track_caller]
fn refused(result: Result<Page, Vec<Problem>>, part: &str) {
    let problems = result.expect_err(part);
    let all: Vec<_> = problems.iter().map(ToString::to_string).collect();
    assert!(all.iter().any(|one| one.contains(part)), "{part}: {all:#?}");
}

#[test]
fn pages_of_the_trial_are_read_or_say_what_is_missing() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .collect();
    files.sort();
    let mut refused = Vec::new();
    for file in files {
        let html = std::fs::read_to_string(&file).unwrap();
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        match check(&html) {
            Ok(page) => assert!(page.seconds <= 60.0, "{name}: {}", page.seconds),
            Err(problems) => {
                println!("{name}: {problems:#?}");
                refused.push(name);
            }
        }
    }
    // Each of them uses something that the engine does not draw right: see `html-trial.md`.
    let expected = ["07-donut", "11-comparison", "16-weather", "18-statistic"];
    assert_eq!(refused, expected);
}

#[test]
fn what_can_be_changed_is_found_where_it_stands() {
    let html = "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"size\" content=\"1080x1920\">\
        <style>:root { --main: #ff8800; --gap : 24px ; --n: 3; --mood: calm sea; } h1 { color: var(--main); background: url(\"media:7\") }</style></head>\
        <body><h1 id=\"top\" data-control=\"Headline\">Fish &amp; Chips</h1><img src=\"media:12\" alt=\"\"></body></html>";
    let page = check(html).unwrap();
    assert_eq!((page.width, page.height, page.seconds), (1080, 1920, 0.0));
    assert_eq!(page.texts.len(), 1);
    assert_eq!(
        (page.texts[0].name.as_str(), page.texts[0].words.as_str()),
        ("Headline", "Fish & Chips")
    );
    assert_eq!(&html[page.texts[0].at.clone()], "Fish &amp; Chips");
    let values: Vec<_> = page
        .values
        .iter()
        .map(|v| (&*v.name, &html[v.at.clone()], v.kind))
        .collect();
    assert_eq!(
        values,
        [
            ("--main", "#ff8800", ValueKind::Color),
            ("--gap", "24px", ValueKind::Length),
            ("--n", "3", ValueKind::Number),
            ("--mood", "calm sea", ValueKind::Text),
        ]
    );
    let pictures: Vec<_> = page
        .pictures
        .iter()
        .map(|p| (p.media, &html[p.at.clone()]))
        .collect();
    assert_eq!(pictures, [(7, "media:7"), (12, "media:12")]);
    assert_eq!(page.elements.len(), 1);
    let element = &html[page.elements[0].at.clone()];
    assert!(element.starts_with("<h1 id=") && element.ends_with("</h1>"));
}

#[test]
fn the_length_is_when_the_last_animation_is_over() {
    for (css, seconds) in [
        ("", 0.0),
        (".a { animation: up 1.5s .5s ease-out both }", 2.0),
        (".a { animation: up 500ms 2, down 1s 3s }", 4.0),
        (".a { animation: up 2s infinite }", 2.0),
        (
            ".a { animation-name: up; animation-duration: 1s, 2s; animation-delay: 3s }",
            5.0,
        ),
        (
            ".a { animation: up 1s; animation-delay: calc(var(--i) * .25s) } .b { --i: 2 } .c { --i: 4 }",
            2.0,
        ),
        (
            ".a { animation: up 1s calc(2s - var(--i) * .5s) } .b { --i: 1 } .c { --i: 3 }",
            2.5,
        ),
        (".a { animation: up var(--d) } :root { --d: 4s }", 4.0),
        // The rest is in another rule.
        (
            "li { animation: up .6s both } li:nth-child(2) { animation-delay: .5s } li:nth-child(4) { animation-delay: 1.5s }",
            2.1,
        ),
        (
            ".a { animation: up 1s 2s } .b { animation-iteration-count: 3 }",
            5.0,
        ),
        (
            ".a { animation: up 1s 2s } .b { animation-duration: 4s }",
            6.0,
        ),
        (".a { animation-delay: 2s }", 2.0),
        (
            ".a { animation: up 1s calc((var(--i, 0) + 1) / 2 * 1s) }",
            1.5,
        ),
    ] {
        let found = styled(css).unwrap_or_else(|problems| panic!("{css}: {problems:?}"));
        assert!(
            (found.seconds - seconds).abs() < 1e-5,
            "{css}: {}",
            found.seconds
        );
    }
    refused(styled(".a { animation: up var(--who) }"), "cannot be told");
    refused(styled(".a { animation: up 599s 599s }"), "longer than");
    refused(styled(".a { animation: up 1s 700s }"), "too large");
}

#[test]
fn the_fonts_it_wants_are_named() {
    let page = styled(
        ".a { font: 700 42px/1.2 'Space Grotesk', sans-serif } .b { font-family: Playfair Display, serif } .c { font-family: system-ui } .d { font: inherit } .e { font-family: 'Space Grotesk' }",
    );
    assert_eq!(page.unwrap().fonts, ["Space Grotesk", "Playfair Display"]);
}

#[test]
fn the_signs_it_shows_are_named() {
    let page = styled(".a::before { content: '→' } /* 漢 */").unwrap();
    assert_eq!(page.signs.into_iter().collect::<String>(), "→");
    let page = check("<meta name=\"size\" content=\"100x100\"><p title=\"é\">a → ü</p>");
    assert_eq!(page.unwrap().signs.into_iter().collect::<String>(), "ü→");
}

#[test]
fn nothing_runs() {
    for (html, part) in [
        ("<script>alert(1)</script>", "nothing in a page can run"),
        (
            "<SCRIPT SRC=\"media:1\"></SCRIPT>",
            "nothing in a page can run",
        ),
        ("<div onclick=\"x()\">a</div>", "nothing in a page can run"),
        (
            "<img src=\"media:1\" ONERROR=\"x()\">",
            "nothing in a page can run",
        ),
        ("<svg><script>x</script></svg>", "not allowed"),
        ("<svg onload=\"x()\"></svg>", "nothing in a page can run"),
        ("<svg><a></a></svg>", "not allowed"),
        ("<svg><animate/></svg>", "not allowed"),
        ("<svg><foreignObject></foreignObject></svg>", "not allowed"),
        ("<img src=\"javascript:x\">", "not a picture of the project"),
        ("<img src=\"javascript&#58;x\">", "without `&`"),
        (
            "<button formaction=\"javascript:x\">a</button>",
            "not allowed",
        ),
    ] {
        refused(page(html), part);
    }
}

#[test]
fn nothing_is_loaded() {
    for url in [
        "https://example.org/a.png",
        "//example.org/a.png",
        "file:///etc/passwd",
        "../a.png",
        "/a.png",
        "a.png",
        "data:image/png;base64,AAAA",
        "media:",
        "media:../1",
        "media:-1",
        "media:1 ",
        "MEDIA:1",
        "media:99999999999999999999999",
        "blob:1",
        "",
    ] {
        refused(page(&format!("<img src=\"{url}\">")), "not a picture");
        refused(
            styled(&format!(".a {{ background: url('{url}') }}")),
            "not a picture",
        );
    }
    for (html, part) in [
        ("<link rel=\"stylesheet\" href=\"x\">", "nothing is loaded"),
        ("<iframe src=\"x\"></iframe>", "cannot hold another"),
        ("<object data=\"x\"></object>", "cannot hold another"),
        ("<base href=\"https://example.org/\">", "not allowed"),
        ("<form action=\"x\"></form>", "nobody can type"),
        ("<video src=\"x\"></video>", "video clip"),
        ("<meta http-equiv=\"refresh\" content=\"0\">", "not allowed"),
        (
            "<img srcset=\"x 2x\" src=\"media:1\">",
            "`srcset` is not allowed",
        ),
        ("<svg><image href=\"x\"/></svg>", "not allowed"),
        ("<svg><use href=\"#a\"/></svg>", "not allowed"),
        (
            "<svg><rect fill=\"url(https://example.org/a)\"/></svg>",
            "not",
        ),
        ("<svg><rect fill=\"URL( 'x')\"/></svg>", "only `url(#…)`"),
        ("<svg><rect fill=\"u\\72l(x)\"/></svg>", "cannot be read"),
        ("<table background=\"x\"></table>", "not allowed"),
        ("<div style=\"background:url(x)\">a</div>", "not a picture"),
    ] {
        refused(page(html), part);
    }
    for (css, part) in [
        ("@import url(x);", "nothing is loaded"),
        ("@import 'x';", "nothing is loaded"),
        ("@font-face { src: url(x) }", "nothing is loaded"),
        ("@media print { .a { color: red } }", "`@media` may ask for"),
        (
            "@media (min-width: calc(1px)) { .a { color: red } }",
            "`@media` may ask for",
        ),
        (
            "@media screen { .a { background: url(x) } }",
            "not a picture",
        ),
        ("@media screen { @import url(x); }", "nothing is loaded"),
        (".a { background: \\75 rl(x) }", "not a picture"),
        (".a { background: url(x }", "cannot be read"),
        (
            ".a { background: image-set('x' 1x) }",
            "`image-set()` is not allowed",
        ),
        (".a { background: image(x) }", "not allowed"),
        (".a { background: src('x') }", "not allowed"),
        (".a { --x: url(x) }", "not a picture"),
        (".a { content: attr(title) }", "not allowed"),
        (".a { behavior: url(x) }", "`behavior` is not allowed"),
        (".a { width: expression(x) }", "not allowed"),
        (".a { cursor: url(x) }", "no pointer"),
        (".a { src: local(x) }", "not allowed"),
    ] {
        refused(styled(css), part);
    }
}

#[test]
fn endless_work_is_refused() {
    let many = |piece: &str, count: usize| piece.repeat(count);
    refused(check(&many("a", MAX_BYTES + 1)), "larger than 256 KB");
    refused(page(&many("<br>", 2_001)), "more than 2000 elements");
    refused(page(&many("<div>", 100_000 / 5)), "inside of each other");
    refused(
        page(&format!(
            "<div{}></div>",
            (0..31)
                .map(|n| format!(" data-a{n}=\"\""))
                .collect::<String>()
        )),
        "more than 30 attributes",
    );
    refused(
        styled(&many(".a{color:red}", 1_001)),
        "more than 1000 rules",
    );
    refused(
        styled(&format!(".a{{{}}}", many("color:red;", 8_001))),
        "more than 8000 lines",
    );
    refused(
        styled(&format!(
            ".a{{width:{}1px{}}}",
            many("calc(", 200),
            many(")", 200)
        )),
        "inside of each other",
    );
    refused(
        styled(&format!(".a{{width:{}", many("(", 50_000))),
        "a bracket",
    );
    refused(
        styled(&format!("{}{{color:red}}", many(".a ", 41))),
        "too long",
    );
    refused(
        page(&format!(
            "<style>.a{{animation:x 1s}}</style>{}",
            many("<br>", 500)
        )),
        "a page that moves",
    );
    refused(
        page(&many("<img src=\"media:1\">", 51)),
        "more than 50 pictures",
    );
    for (css, part) in [
        (".a { --a: var(--b) var(--b) }", "one other at most"),
        (
            ".a { grid-template-columns: repeat(100000, 1fr) }",
            "`repeat()`",
        ),
        (
            ".a { grid-template-columns: repeat(auto-fill, 1px) }",
            "`repeat()`",
        ),
        (".a { grid-row: 1 / 100000 }", "too large"),
        (".a { filter: blur(5000px) }", "too large"),
        (".a { filter: blur(var(--x)) }", "in px"),
        (".a { width: 1e30px }", "too large"),
        (
            ".a { width: 99999999999999999999999999999999999999999999px }",
            "too large",
        ),
        (".a { font-size: 5000em }", "too large"),
        (".a { animation: x 1s 99999 }", "too large"),
        (".a { backdrop-filter: blur(2px) }", "not drawn yet"),
        (".a:has(.b) { color: red }", "`:has()` is not allowed"),
        (".a { .b { color: red } }", "inside of each other"),
        (".a { transform: rotateX(20deg) }", "no 3D"),
    ] {
        refused(styled(css), part);
    }
    for html in [
        "<table><tr><td colspan=\"100000\">a</td></tr></table>",
        "<svg><path d=\"M0 0H1e9\"/></svg>",
        "<svg><path d=\"M0 0H999999\"/></svg>",
        "<svg><path stroke-dasharray=\"0.001\" d=\"M0 0H9\"/></svg>",
    ] {
        assert!(page(html).is_err(), "{html}");
    }
}

/// Each of these is another tree in a browser than it looks like.
#[test]
fn what_a_browser_would_repair_is_refused() {
    for (html, part) in [
        ("<p>a<div>b</div></p>", "inside of `<p>`"),
        ("<div>a", "is not closed"),
        ("<b><i>a</b></i>", "comes before"),
        ("<div/>a", "does not close it"),
        (
            "<table><div>a</div></table>",
            "directly inside of `<table>`",
        ),
        ("<table>a</table>", "cannot stand here"),
        ("<li>a</li>", "`<li>` cannot stand"),
        (
            "<button><button>a</button></button>",
            "inside of `<button>`",
        ),
        ("a < b", "&lt;"),
        ("&notit;", "&amp;"),
        ("&copy 2026", "&amp;"),
        ("&#128;", "&amp;"),
        ("<!-->a-->", "comment"),
        ("<!-- a --!> <b> -->", "comment"),
        ("<!--a", "comment"),
        ("<![CDATA[a]]>", "doctype"),
        ("<?php ?>", "&lt;"),
        ("<style>.a{}</styl></style>", "no `</`"),
        ("<style><!-- .a{} --></style>", "no `</`"),
        ("<div class=a>b</div>", "quotation marks"),
        ("<div class = \"a\">b</div>", "cannot be read"),
        ("<div class=\"a\"id=\"b\">b</div>", "cannot be read"),
        ("<div id=\"a\" ID=\"b\">b</div>", "twice"),
        ("<i id=\"a\"></i><i id=\"a\"></i>", "twice"),
        ("<svg><P>a</P></svg>", "not allowed"),
        ("<body></body>", "`<body>` cannot stand"),
        ("a\0b", "nobody can see"),
        ("<h1 data-control=\"T\">a <b>b</b></h1>", "words only"),
    ] {
        refused(page(html), part);
    }
    refused(check("<div>a</div>"), "how large it is");
    refused(
        check("<meta name=\"size\" content=\"99999x1\">"),
        "two numbers",
    );
    refused(check(&format!("{SIZE}{SIZE}")), "twice");
    refused(
        check(&format!(
            "<html><head>{SIZE}</head><body></body></html><div></div>"
        )),
        "cannot stand",
    );
}

#[test]
fn a_problem_names_its_line() {
    let problems = check(&format!(
        "{SIZE}\n<style>\n.a {{ colour: red }}\n</style>\n<blink>a</blink>"
    ))
    .unwrap_err();
    let lines: Vec<_> = problems.iter().map(|problem| problem.line).collect();
    assert_eq!(lines, [3, 5], "{problems:?}");
}

#[test]
fn ordinary_pages_pass() {
    for html in [
        "<div style=\"background: url(media:3) center / cover; --i: 2\">a</div>",
        "<svg viewBox=\"0 0 10 10\" xmlns=\"http://www.w3.org/2000/svg\"><defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#fff\"/></linearGradient></defs><path d=\"M1.5.5L-3,4z\" fill=\"url(#g)\"/></svg>",
        "<table><thead><tr><th scope=\"col\">a</th></tr></thead><tbody><tr><td colspan=\"2\">b</td></tr></tbody></table>",
        "<ul><li>AT&amp;T &mdash; R & D</li></ul><!-- a note -->",
    ] {
        page(html).unwrap_or_else(|problems| panic!("{html}: {problems:?}"));
    }
    for css in [
        "@keyframes up { from { opacity: 0 } 50%, 60% { opacity: .5 } to { opacity: 1; transform: none } } .a { color: red !important }",
        "@property --n { syntax: \"<integer>\"; inherits: false; initial-value: 0 }",
        "li:nth-child(2n+1)::before, .a > b ~ i:not(.x) { content: '\\2713'; color: rgb(1 2 3 / 50%) }",
        ".a { width: clamp(10px, 5vw, 3rem); grid-template-columns: repeat(3, minmax(0, 1fr)); font: 700 42px/1.2 'Space Grotesk', sans-serif }",
    ] {
        styled(css).unwrap_or_else(|problems| panic!("{css}: {problems:?}"));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn words_come_back_as_they_were(words in "[^\\x00-\\x1f\\x7f-\\x9f]{0,40}") {
        let html = format!("{SIZE}<p data-control=\"W\">{}</p>", escaped(&words));
        let page = check(&html).unwrap();
        prop_assert_eq!(&page.texts[0].words, &words);
    }

    #[test]
    fn any_text_is_read_or_refused(html in ".{0,300}") {
        let _ = check(&html);
    }

    #[test]
    fn pieces_in_any_order_are_read_or_refused(
        pieces in prop::collection::vec(prop::sample::select(vec![
            SIZE, "<style>", "</style>", ".a{", "}", "color:", "url(", ")", "\"", "'", "\\", "/*",
            "*/", "<div style=\"", "\">", "</div>", "<svg>", "</svg>", "<path d=\"", "/>", "<!--",
            "-->", "&", ";", "é", "🌧", "@keyframes a{", "animation:", "calc(", "var(--a", "--a:",
            "1s", "media:1", "<p data-control=\"", "<", ">", "=", " ", "\n",
        ]), 0..40)
    ) {
        if let Ok(page) = check(&pieces.concat()) {
            let html = pieces.concat();
            for at in page.texts.iter().map(|one| &one.at).chain(page.values.iter().map(|one| &one.at))
                .chain(page.pictures.iter().map(|one| &one.at)).chain(page.elements.iter().map(|one| &one.at))
            {
                prop_assert!(html.get(at.clone()).is_some());
            }
        }
    }
}
