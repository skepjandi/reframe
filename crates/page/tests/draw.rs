//! Pages as pictures.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use reframe_frame::Frame;
use reframe_page::{FontFile, PageError, Props, Stage};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn fonts() -> Vec<FontFile> {
    static FONTS: OnceLock<Vec<FontFile>> = OnceLock::new();
    let read = || {
        let folder = Path::new(ROOT).join("assets/fonts");
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|f| f.path())
            .collect();
        files.retain(|file| file.extension().is_some_and(|end| end == "ttf"));
        files.sort();
        files
            .iter()
            .map(|file| Arc::new(std::fs::read(file).unwrap()) as FontFile)
            .collect()
    };
    FONTS.get_or_init(read).clone()
}

fn props() -> Props {
    Props {
        fonts: fonts(),
        pictures: Vec::new(),
    }
}

/// The pages of the trial that pass the check.
fn pages() -> BTreeMap<String, String> {
    let folder = Path::new(ROOT).join("crates/html/tests/pages");
    let files = std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|file| file.path());
    let named = files.map(|file| {
        (
            file.file_stem().unwrap().to_string_lossy().into_owned(),
            std::fs::read_to_string(&file).unwrap(),
        )
    });
    named
        .filter(|(_, html)| reframe_html::check(html).is_ok())
        .collect()
}

fn small(inside: &str) -> String {
    format!("<meta name=\"size\" content=\"200x100\"><style>body{{margin:0}}</style>{inside}")
}

fn draw(html: &str, seconds: f64) -> Arc<Frame> {
    Stage::new(html, None, 1.0, props())
        .unwrap()
        .frame(seconds)
        .unwrap()
}

/// FNV-1a: enough to see that two pictures are the same.
fn hash(frame: &Frame) -> String {
    let start = 0xcbf2_9ce4_8422_2325_u64;
    let hash = frame.data().iter().fold(start, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

#[test]
fn a_moment_looks_the_same_however_it_is_reached() {
    for (name, html) in pages() {
        let fresh = |seconds| draw(&html, seconds);
        let moments = [0.0, 0.5, 1.5, 3.0];
        let alone: Vec<_> = moments.iter().map(|at| fresh(*at)).collect();
        let mut stage = Stage::new(&html, None, 1.0, props()).unwrap();
        for frame in 0..=90 {
            let seen = stage.frame(f64::from(frame) / 30.0).unwrap();
            if let Some(at) = moments
                .iter()
                .position(|at| (at * 30.0 - f64::from(frame)).abs() < 1e-9)
            {
                assert!(seen == alone[at], "{name}: forward, frame {frame}");
            }
        }
        for (at, seconds) in [(1, 0.5), (3, 3.0), (0, 0.0), (2, 1.5)] {
            assert!(
                stage.frame(seconds).unwrap() == alone[at],
                "{name}: at random, {seconds}"
            );
        }
    }
}

/// With `REFRAME_UPDATE=1` the pictures are accepted as they are.
#[test]
fn pages_look_as_they_did() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden.txt");
    let mut found = String::new();
    for (name, html) in pages() {
        let mut stage = Stage::new(&html, None, 0.5, props()).unwrap();
        let hashes = [0.0, 1.0, 3.0].map(|at| hash(&stage.frame(at).unwrap()));
        found += &format!("{name} {}\n", hashes.join(" "));
    }
    if std::env::var_os("REFRAME_UPDATE").is_some() {
        std::fs::write(file, found).unwrap();
        return;
    }
    let known = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
    assert!(found == known, "found:\n{found}");
}

#[test]
fn what_is_not_drawn_is_see_through_and_edges_keep_their_colour() {
    let frame = draw(
        &small(
            "<div style=\"width:100px;height:50px;border-radius:25px;background:#ff8000\"></div>",
        ),
        0.0,
    );
    assert_eq!((frame.width(), frame.height()), (200, 100));
    assert_eq!(frame.pixel(150, 80), Some([0; 4]));
    assert_eq!(frame.pixel(50, 25), Some([255, 128, 0, 255]));
    let edges = frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| (20..255).contains(&pixel[3]));
    let mut count = 0;
    for pixel in edges {
        count += 1;
        assert!(
            pixel[0] > 240 && pixel[1].abs_diff(128) < 10 && pixel[2] < 12,
            "{pixel:?}"
        );
    }
    assert!(count > 20, "{count}");
}

#[test]
fn a_page_is_drawn_as_large_as_it_is_shown() {
    let html = small("<div style=\"width:100px;height:50px;background:#00f\"></div>");
    let frame = Stage::new(&html, None, 2.0, props())
        .unwrap()
        .frame(0.0)
        .unwrap();
    assert_eq!((frame.width(), frame.height()), (400, 200));
    assert_eq!(frame.pixel(199, 99), Some([0, 0, 255, 255]));
    assert_eq!(frame.pixel(201, 101), Some([0; 4]));
}

#[test]
fn a_page_can_be_laid_out_for_another_shape() {
    let html = small(
        "<div style=\"position:absolute;right:0;bottom:0;width:20px;height:20px;background:#00f\"></div>",
    );
    let mut stage = Stage::new(&html, Some([100, 300]), 2.0, props()).unwrap();
    let frame = stage.frame(0.0).unwrap();
    assert_eq!((frame.width(), frame.height()), (200, 600));
    assert_eq!(frame.pixel(199, 599), Some([0, 0, 255, 255]));
    assert_eq!(frame.pixel(150, 599), Some([0; 4]));
}

#[test]
fn only_pictures_that_were_given_are_shown() {
    let html = small(
        "<img src=\"media:7\" width=\"100\" height=\"100\"><div style=\"position:absolute;left:100px;top:0;width:100px;height:100px;background:url(media:8)\"></div>",
    );
    let picture = Arc::new(Frame::filled(10, 10, [10, 200, 30, 255]).unwrap());
    let shown = |pictures| {
        Stage::new(
            &html,
            None,
            1.0,
            Props {
                pictures,
                ..props()
            },
        )
        .unwrap()
        .frame(0.0)
        .unwrap()
    };
    let both = shown(vec![(7, Arc::clone(&picture)), (8, Arc::clone(&picture))]);
    assert_eq!(
        (both.pixel(50, 50), both.pixel(150, 50)),
        (Some([10, 200, 30, 255]), Some([10, 200, 30, 255]))
    );
    let one = shown(vec![(8, picture)]);
    assert_eq!(
        (one.pixel(50, 50), one.pixel(150, 50)),
        (Some([0; 4]), Some([10, 200, 30, 255]))
    );
}

#[test]
fn a_page_that_is_not_allowed_is_not_drawn() {
    let refused = Stage::new(&small("<script>x</script>"), None, 1.0, props());
    assert!(matches!(refused, Err(PageError::Refused(problems)) if problems.len() == 1));
}

#[test]
fn what_the_check_lets_through_is_drawn() {
    // A media query of the computer does not count.
    let html = small(
        "<style>@media (prefers-reduced-motion: reduce) { div { background: red !important } } @media (prefers-color-scheme: dark) { div { background: red !important } }</style><div style=\"width:200px;height:100px;background:lime\"></div>",
    );
    assert_eq!(draw(&html, 0.0).pixel(9, 9), Some([0, 255, 0, 255]));
    // An animation in the middle.
    let html = small(
        "<style>@keyframes go { from { transform: translateX(0) } to { transform: translateX(100px) } } div { width: 100px; height: 100px; background: blue; animation: go 2s linear both }</style><div></div>",
    );
    let frame = draw(&html, 1.0);
    assert_eq!(
        [25, 75, 125, 175].map(|x| frame.pixel(x, 50).unwrap()[3]),
        [0, 255, 255, 0]
    );
}

/// Nobody can load anything with crates that are not there.
#[test]
fn neither_scripts_nor_a_network_come_with_the_engine() {
    let lock = std::fs::read_to_string(Path::new(ROOT).join("Cargo.lock")).unwrap();
    let mut needs: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for package in lock.split("[[package]]").skip(1) {
        let field = |name: &str| {
            package.lines().find_map(|line| {
                line.strip_prefix(name)?
                    .strip_prefix(" = \"")?
                    .strip_suffix('"')
            })
        };
        let list = package.split("dependencies = [").nth(1).unwrap_or_default();
        let list = list
            .lines()
            .filter_map(|line| line.trim().strip_prefix('"')?.split([' ', '"']).next());
        needs
            .entry(field("name").unwrap())
            .or_default()
            .extend(list);
    }
    let (mut found, mut open) = (vec!["reframe-page"], vec!["reframe-page"]);
    while let Some(name) = open.pop() {
        for next in needs.get(name).into_iter().flatten() {
            if !found.contains(next) {
                found.push(next);
                open.push(next);
            }
        }
    }
    assert!(found.contains(&"blitz-dom"), "{found:?}");
    for name in found {
        let bad = [
            "boa",
            "blitz-net",
            "blitz-vibey",
            "blitz-shell",
            "reqwest",
            "hyper",
            "ureq",
            "rustls",
            "tokio",
            "socket2",
            "mio",
            "v8",
            "mozjs",
            "quickjs",
            "deno",
        ];
        assert!(
            !bad.iter().any(|bad| name.starts_with(bad)),
            "{name} is in the tree"
        );
    }
}

/// Pages that pass the check and cost as much as possible.
fn worst() -> Vec<(&'static str, String)> {
    let page = |inside: String| format!("<meta name=\"size\" content=\"1920x1080\">{inside}");
    let many = |piece: &str, count: usize| piece.repeat(count);
    vec![
        (
            "blurs beside each other",
            page(format!(
                "<style>i{{position:absolute;inset:0;background:#f004;filter:blur(200px)}}</style>{}",
                many("<i></i>", 499)
            )),
        ),
        (
            "blurs inside of each other",
            page(format!(
                "<style>div{{position:absolute;inset:0;background:#f004;filter:blur(200px)}}</style>{}{}",
                many("<div>", 31),
                many("</div>", 31)
            )),
        ),
        (
            "shadows",
            page(format!(
                "<style>i{{position:absolute;inset:100px;border-radius:50%;box-shadow:{}0 0 900px red}}</style>{}",
                many("0 0 900px blue,", 60),
                many("<i></i>", 499)
            )),
        ),
        (
            "text shadows",
            page(format!(
                "<style>p{{font-size:300px;text-shadow:{}0 0 200px red}}</style>{}",
                many("0 0 200px blue,", 60),
                many("<p>Mmmmm</p>", 99)
            )),
        ),
        (
            "see-through layers",
            page(format!(
                "<style>i{{position:absolute;inset:0;background:#0f04;opacity:.5;mix-blend-mode:difference}}</style>{}",
                many("<i></i>", 499)
            )),
        ),
        (
            "gradients",
            page(format!(
                "<style>i{{position:absolute;inset:0;background:{}conic-gradient(red,blue)}}</style>{}",
                many("conic-gradient(#f001,#00f1,#0f01),", 40),
                many("<i></i>", 499)
            )),
        ),
        (
            "small tiles",
            page(format!(
                "<style>i{{position:absolute;inset:0;background:radial-gradient(red,#0000) 0 0/1px 1px}}</style>{}",
                many("<i></i>", 499)
            )),
        ),
        (
            "a grid",
            page(format!(
                "<style>main{{display:grid;grid-template-columns:repeat(200,minmax(min-content,1fr));grid-auto-rows:minmax(min-content,auto)}}</style><main>{}</main>",
                many("<i>a</i>", 1_900)
            )),
        ),
        (
            "nested grids",
            page(format!(
                "<style>div{{display:grid;grid-template-columns:repeat(9,minmax(min-content,max-content))}}</style>{}a{}",
                many("<div>", 31),
                many("</div>", 31)
            )),
        ),
        (
            "nested flex",
            page(format!(
                "<style>div{{display:flex;flex-wrap:wrap;flex:1 1 auto;height:auto}}</style>{}a{}",
                many("<div><b>a</b>", 31),
                many("</div>", 31)
            )),
        ),
        (
            "nested tables",
            page(format!(
                "{}a{}",
                many("<table><tbody><tr><td>", 7),
                many("</td></tr></tbody></table>", 7)
            )),
        ),
        (
            "much text",
            page(format!(
                "<p style=\"font-size:9px\">{}</p>",
                many("wort ", 50_000)
            )),
        ),
        (
            "one long word",
            page(format!(
                "<p style=\"font-size:9px;word-break:break-all\">{}</p>",
                many("m", 250_000)
            )),
        ),
        (
            "selectors",
            page(format!(
                "<style>{}</style>{}",
                (0..999)
                    .map(|n| format!(
                        "i:not(.a{n}) ~ i:not(.b) ~ i:nth-last-child(2n+1){{top:{n}px}}"
                    ))
                    .collect::<String>(),
                many("<i></i>", 1_900)
            )),
        ),
        (
            "a path",
            page(format!(
                "<svg viewBox=\"0 0 1920 1080\" width=\"1920\" height=\"1080\"><path stroke=\"red\" stroke-width=\"40\" stroke-dasharray=\"0.5\" fill=\"none\" d=\"M0 0{}\"/></svg>",
                many("L1920 1080L0 9", 8_000)
            )),
        ),
        (
            "as much as is allowed",
            page(format!(
                "<style>i,b,u{{position:absolute;inset:0}}i{{background:#f004;filter:blur(200px)}}b{{box-shadow:0 0 400px red}}u{{background:#0f04;opacity:.5;mix-blend-mode:difference}}</style>{}{}{}",
                many("<i></i>", 20),
                many("<b></b>", 200),
                many("<u></u>", 270)
            )),
        ),
        (
            "masks",
            page(format!(
                "<svg viewBox=\"0 0 1920 1080\" width=\"1920\" height=\"1080\"><defs><mask id=\"m\"><rect width=\"1920\" height=\"1080\" fill=\"#fff\"/></mask></defs>{}</svg>",
                many(
                    "<g mask=\"url(#m)\"><rect width=\"1920\" height=\"1080\" fill=\"#f001\"/></g>",
                    900
                )
            )),
        ),
    ]
}

#[test]
fn a_page_that_draws_too_much_says_of_what() {
    for (name, what) in [
        ("blurs beside each other", "elements with `filter`"),
        ("blurs inside of each other", "elements with `filter`"),
        ("shadows", "shadows"),
        ("see-through layers", "layers"),
        ("a path", "dashes"),
    ] {
        let (_, html) = worst()
            .into_iter()
            .find(|(known, _)| *known == name)
            .unwrap();
        let error = Stage::new(&html, None, 0.1, props())
            .unwrap()
            .frame(0.0)
            .unwrap_err();
        assert!(
            matches!(&error, PageError::TooMuch(found) if found.contains(what)),
            "{name}: {error}"
        );
    }
}

/// How the limits in `reframe-html` were found: run it alone, optimized.
#[test]
#[ignore = "measures time: run it alone, optimized"]
fn the_slowest_pages() {
    // One at a time in a process of its own, because it may take all memory.
    let only = std::env::var("REFRAME_PAGE")
        .ok()
        .and_then(|number| number.parse().ok());
    for (_, (name, html)) in worst()
        .into_iter()
        .enumerate()
        .filter(|(number, _)| only.is_none_or(|only: usize| only == *number))
    {
        if let Err(problems) = reframe_html::check(&html) {
            println!("{name}: refused, {}", problems[0]);
            continue;
        }
        let start = Instant::now();
        let mut stage = Stage::new(&html, None, 1.0, props()).unwrap();
        let first = stage.frame(0.0).map(|_| ());
        println!(
            "{name}: {:.2} s {}",
            start.elapsed().as_secs_f64(),
            first.map_or_else(|error| error.to_string(), |()| String::new())
        );
        // Those that are still at it would slow down the next.
        std::thread::sleep(Duration::from_secs(1));
    }
}
