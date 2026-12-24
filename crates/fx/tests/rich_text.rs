//! Mixed styles, boxes, paths and scripts other than Latin.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::sync::Arc;

use reframe_frame::Frame;
use reframe_fx::text::{
    Background, FontSource, Gradient, GradientShape, Line, Piece, Pieces, RenderedText, Span,
    Stroke, TextAlign, TextEngine, TextPath, TextStyle, Unit,
};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn engine() -> TextEngine {
    let mut engine = TextEngine::new();
    for file in ["sinhala", "tamil", "japanese", "emoji"] {
        let path = format!("{}/tests/fonts/{file}.ttf", env!("CARGO_MANIFEST_DIR"));
        engine.load_font_file(path.as_ref()).unwrap();
    }
    engine
}

fn style(size: f32) -> TextStyle {
    TextStyle {
        size,
        ..TextStyle::default()
    }
}

fn draw(style: &TextStyle, text: &str) -> RenderedText {
    engine().render(style, text).unwrap()
}

/// How many letters, words and lines move on their own.
fn parts(text: &str) -> [usize; 3] {
    let seen = [const { Cell::new(0) }; 3];
    let units = [Unit::Character, Unit::Word, Unit::Line];
    let count = |i: usize| {
        let seen = &seen[i];
        move |_: usize, n: usize| {
            seen.set(n);
            Piece::REST
        }
    };
    let at = [count(0), count(1), count(2)];
    let layers = [0, 1, 2].map(|i| Pieces {
        unit: units[i],
        at: &at[i],
    });
    engine().render_pieces(&style(40.0), text, &layers).unwrap();
    [seen[0].get(), seen[1].get(), seen[2].get()]
}

/// How much of a colour channel there is in some columns.
fn channel(frame: &Frame, c: usize, from: u32, to: u32) -> f64 {
    let mut sum = 0.0;
    for y in 0..frame.height() {
        for x in from..to.min(frame.width()) {
            let px = frame.pixel(x, y).unwrap();
            sum += f64::from(px[c]) * f64::from(px[3]) / 255.0;
        }
    }
    sum
}

fn ink(frame: &Frame) -> f64 {
    frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| f64::from(px[3]))
        .sum()
}

#[test]
fn a_span_changes_only_its_letters() {
    let plain = style(40.0);
    let red = TextStyle {
        spans: vec![Span {
            color: Some(RED),
            ..Span::new(4, 7)
        }],
        ..plain.clone()
    };
    let (before, after) = (draw(&plain, "One two"), draw(&red, "One two"));
    assert_eq!(before.metrics, after.metrics);
    let start = before.text_box.x as u32;
    let first = start + draw(&plain, "One ").metrics.width as u32;
    let end = after.frame.width();
    assert!(channel(&after.frame, 1, start, first) > 0.0);
    assert_eq!(channel(&after.frame, 1, first + 1, end), 0.0);
    let reds = [&before, &after].map(|r| channel(&r.frame, 0, first + 1, end));
    assert!((reds[0] / reds[1] - 1.0).abs() < 0.01, "{reds:?}");
}

#[test]
fn sizes_weights_and_fonts_mix_in_one_line() {
    let plain = draw(&style(40.0), "Big deal").metrics;
    let with = |span: Span| {
        let style = TextStyle {
            spans: vec![span],
            ..style(40.0)
        };
        draw(&style, "Big deal").metrics
    };
    let big = with(Span {
        scale: 2.0,
        ..Span::new(0, 3)
    });
    assert!(big.width > plain.width * 1.3 && big.height > plain.height * 1.5);
    assert_eq!(big.lines, 1);
    let spaced = with(Span {
        letter_spacing: Some(0.5),
        ..Span::new(0, 3)
    });
    assert!(
        (spaced.width - plain.width - 60.0).abs() < 1.0,
        "{spaced:?}"
    );
    let other = with(Span {
        font: Some(FontSource::Family("Anton".into())),
        ..Span::new(4, 8)
    });
    assert!(other.width != plain.width);
}

#[test]
fn a_variable_font_has_every_weight_between() {
    let heavy = |weight| {
        let style = TextStyle {
            font: FontSource::Family("Inter".into()),
            weight,
            ..style(80.0)
        };
        ink(&draw(&style, "Weight").frame)
    };
    let inks = [100, 300, 450, 600, 900].map(heavy);
    assert!(inks.windows(2).all(|w| w[1] > w[0] * 1.05), "{inks:?}");
}

#[test]
fn every_bundled_family_can_be_used_by_name() {
    let engine = TextEngine::new();
    let families = engine.families();
    for name in [
        "Noto Sans",
        "Inter",
        "Space Grotesk",
        "Fredoka",
        "Oswald",
        "Anton",
        "Bebas Neue",
        "Playfair Display",
        "DM Serif Display",
        "JetBrains Mono",
        "Caveat",
        "Pacifico",
        "Bangers",
    ] {
        assert!(families.iter().any(|f| f == name), "{name}: {families:?}");
    }
    assert_eq!(families.len(), 14, "{families:?}");
}

#[test]
fn a_gradient_runs_over_the_whole_text() {
    let gradient = |shape| TextStyle {
        fill: Some(Gradient {
            shape,
            stops: vec![(0.0, RED), (1.0, BLUE)],
        }),
        ..style(60.0)
    };
    let across = GradientShape::Linear {
        from: [0.0, 0.0],
        to: [1.0, 0.0],
    };
    let drawn = draw(&gradient(across), "HHHHHH\nHHHHHH");
    let (start, width) = (drawn.text_box.x as u32, drawn.text_box.width);
    let share = |from: u32, to: u32| {
        let at = |part| start + width * part / 6;
        let [r, b] = [0, 2].map(|c| channel(&drawn.frame, c, at(from), at(to)));
        r / (r + b)
    };
    let shares = [share(0, 1), share(2, 4), share(5, 6)];
    assert!(shares[0] > 0.85 && shares[2] < 0.15, "{shares:?}");
    assert!((shares[1] - 0.5).abs() < 0.05, "{shares:?}");
    let radial = GradientShape::Radial {
        center: [0.5, 0.5],
        radius: 0.4,
    };
    let drawn = draw(&gradient(radial), "HHHHHH");
    let (start, width) = (drawn.text_box.x as u32, drawn.text_box.width);
    assert!(channel(&drawn.frame, 0, start, start + width / 12) < 1.0);
}

#[test]
fn outlines_lie_around_each_other() {
    let style = TextStyle {
        stroke: Some(Stroke {
            width: 4.0,
            color: RED,
        }),
        outlines: vec![Stroke {
            width: 6.0,
            color: BLUE,
        }],
        ..style(60.0)
    };
    // Without serifs, so that the edge is the same on every row.
    let drawn = draw(&style, "l");
    let row = drawn.ink.unwrap().y + drawn.ink.unwrap().height as i32 / 2;
    let left = drawn.ink.unwrap().x;
    let at = |x: i32| drawn.frame.pixel((left + x) as u32, row as u32).unwrap();
    assert_eq!(at(-2), RED);
    assert_eq!(at(-7), BLUE);
    assert_eq!(at(-12)[3], 0);
}

#[test]
fn a_highlight_is_behind_its_words_on_every_line() {
    let style = TextStyle {
        color: [0, 0, 0, 255],
        spans: vec![Span {
            highlight: Some(Background {
                color: RED,
                padding: 2.0,
                radius: 0.0,
            }),
            ..Span::new(4, 11)
        }],
        ..style(40.0)
    };
    let drawn = draw(&style, "One two\nthr four");
    let widths = [
        draw(&self::style(40.0), "One "),
        draw(&self::style(40.0), "thr"),
    ];
    let row = |line: u32| {
        let y = drawn.text_box.y as u32 + line * 48 + 10;
        let reds = (0..drawn.frame.width()).filter(|x| drawn.frame.pixel(*x, y).unwrap() == RED);
        let reds: Vec<u32> = reds.collect();
        (reds[0], reds[reds.len() - 1])
    };
    let x = drawn.text_box.x as f32;
    let near = |a: u32, b: f32| (a as f32 - b).abs() <= 3.0;
    assert!(
        near(row(0).0, x + widths[0].metrics.width - 2.0),
        "{:?}",
        row(0)
    );
    assert!(near(row(1).0, x - 2.0), "{:?}", row(1));
    assert!(
        near(row(1).1, x + widths[1].metrics.width + 1.0),
        "{:?}",
        row(1)
    );
}

#[test]
fn lines_are_limited_and_balanced() {
    let text = "a line that is just a bit too long";
    let wrapped = TextStyle {
        max_width: Some(560.0),
        ..style(40.0)
    };
    let plain = draw(&wrapped, text).metrics;
    assert_eq!(plain.lines, 2);
    let balanced = TextStyle {
        balance: true,
        ..wrapped.clone()
    };
    let even = draw(&balanced, text).metrics;
    assert_eq!(even.lines, 2);
    assert!(even.width < plain.width * 0.8, "{plain:?} {even:?}");
    // One long word is not broken to make lines even.
    let word = draw(&balanced, "Extraordinary a").metrics;
    let whole = draw(&style(40.0), "Extraordinary").metrics;
    assert!(word.width >= whole.width - 1.0, "{word:?} {whole:?}");

    let long = "one two three four five six seven eight nine ten eleven twelve";
    let limited = TextStyle {
        max_width: Some(300.0),
        max_lines: Some(2),
        ..style(40.0)
    };
    let cut = draw(&limited, long).metrics;
    assert_eq!(cut.lines, 2);
    assert!(cut.width <= 300.5);
    assert_eq!(draw(&limited, "short").metrics.lines, 1);
}

#[test]
fn text_stands_on_a_line() {
    let line = |points: Vec<[f32; 2]>, closed| Arc::new(Line::new(points, closed).unwrap());
    let on = |line: &Arc<Line>, align, offset| TextStyle {
        align,
        path: Some(TextPath {
            line: Arc::clone(line),
            offset,
        }),
        ..style(30.0)
    };
    // Straight down: the text is as high as it was wide.
    let down = line(vec![[50.0, 0.0], [50.0, 400.0]], false);
    let flat = draw(&style(30.0), "Down it goes").ink.unwrap();
    let fallen = draw(&on(&down, TextAlign::Left, 0.0), "Down it goes");
    let ink = fallen.ink.unwrap();
    assert!(ink.height.abs_diff(flat.width) <= 2 && ink.width.abs_diff(flat.height) <= 2);
    // Letters stand to the right of a line that goes down.
    let x = ink.x - fallen.text_box.x;
    assert!(x >= 40 && x + ink.width as i32 >= 60, "{ink:?}");
    let middle = |align, offset| {
        let drawn = draw(&on(&down, align, offset), "ooo");
        let ink = drawn.ink.unwrap();
        ink.y - drawn.text_box.y + ink.height as i32 / 2
    };
    assert!((middle(TextAlign::Center, 0.0) - 200).abs() <= 2);
    assert!((middle(TextAlign::Center, 0.25) - 300).abs() <= 2);
    assert!(middle(TextAlign::Left, 0.0) < 40 && middle(TextAlign::Right, 0.0) > 360);
}

#[test]
fn letters_are_what_a_reader_calls_letters() {
    assert_eq!(parts("Two words"), [9, 2, 1]);
    assert_eq!(parts("e\u{301}a\u{308}"), [2, 1, 1]);
    // Two lines, one of them wrapped by hand.
    assert_eq!(parts("ab\ncd e"), [6, 3, 2]);
    assert_eq!(parts("日本語"), [3, 1, 1]);
    // A vowel sign that is written around its consonant stays with it.
    assert_eq!(parts("கொ"), [1, 1, 1]);
    assert_eq!(parts("தமிழ்"), [3, 1, 1]);
    assert_eq!(parts("ශ්‍රී ලංකාව")[1], 2);
    // Letters of Arabic hang together: a word moves as one.
    assert_eq!(parts("مرحبا بك")[..2], [3, 2]);
    assert_eq!(parts("😀🇱🇰"), [2, 1, 1]);
}

#[test]
fn right_to_left_text_begins_on_the_right() {
    let mut engine = engine();
    let first = |i: usize, _: usize| Piece {
        alpha: if i == 0 { 1.0 } else { 0.0 },
        ..Piece::REST
    };
    let layer = Pieces {
        unit: Unit::Word,
        at: &first,
    };
    for (text, on_right) in [("مرحبا بك", true), ("Hello you", false)] {
        let drawn = engine.render_pieces(&style(40.0), text, &[layer]).unwrap();
        let ink = drawn.ink.unwrap();
        let middle = ink.x - drawn.text_box.x + ink.width as i32 / 2;
        let half = drawn.text_box.width as i32 / 2;
        assert_eq!(middle > half, on_right, "{text}");
    }
}

#[test]
fn emoji_keep_their_colours() {
    let red = TextStyle {
        color: RED,
        ..style(50.0)
    };
    let drawn = draw(&red, "😀");
    let (start, y) = (drawn.text_box.x as u32, drawn.ink.unwrap().y as u32 + 25);
    let at = |x: u32| drawn.frame.pixel(start + x, y).unwrap();
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 3);
    assert!(near(at(10), [255, 204, 0, 255]), "{:?}", at(10));
    assert!(near(at(40), [255, 51, 0, 255]), "{:?}", at(40));
    // The two letters of a flag are one picture, and it can be turned and blurred.
    let turned = |_: usize, _: usize| Piece {
        rotation: 180.0,
        blur: 1.0,
        ..Piece::REST
    };
    let layer = Pieces {
        unit: Unit::Character,
        at: &turned,
    };
    let flag = engine().render_pieces(&red, "🇱🇰", &[layer]).unwrap();
    let ink = flag.ink.unwrap();
    let at = |part: i32| {
        let (x, y) = (
            ink.x + ink.width as i32 * part / 4,
            ink.y + ink.height as i32 / 2,
        );
        flag.frame.pixel(x as u32, y as u32).unwrap()
    };
    let (left, right) = (at(1), at(3));
    assert!(
        left[2] > 200 && left[1] < 80,
        "blue came to the left: {left:?}"
    );
    assert!(right[1] > 100 && right[2] < 80, "{right:?}");
}

#[test]
fn every_script_is_drawn_still_and_moving() {
    let half = |_: usize, _: usize| Piece {
        offset: [3.5, -2.25],
        ..Piece::REST
    };
    for text in [
        "Reframe",
        "مرحبا بك",
        "ශ්‍රී ලංකාව",
        "தமிழ்",
        "日本語の字幕です。",
        "😀🇱🇰",
    ] {
        let mut engine = engine();
        let style = style(60.0);
        let still = engine.render(&style, text).unwrap();
        assert!(ink(&still.frame) > 100_000.0, "{text}");
        for unit in [Unit::Character, Unit::Word, Unit::Line] {
            let layer = Pieces { unit, at: &half };
            let moved = engine.render_pieces(&style, text, &[layer]).unwrap();
            let change = ink(&moved.frame) / ink(&still.frame);
            assert!((change - 1.0).abs() < 0.02, "{text} {unit:?}: {change}");
        }
    }
}

#[test]
fn hostile_spans_and_paths_do_not_break_it() {
    let spans = vec![
        Span::new(5, 2),
        Span::new(0, usize::MAX),
        Span::new(usize::MAX, usize::MAX),
        Span {
            scale: 20.0,
            ..Span::new(1, 2)
        },
    ];
    let wild = TextStyle {
        spans,
        max_lines: Some(usize::MAX),
        balance: true,
        max_width: Some(1.0),
        ..style(20.0)
    };
    for text in ["", " ", "\n\n", "é日本😀", "a b c d e f g"] {
        engine().render(&wild, text).unwrap();
    }
    assert_eq!(Line::new(vec![[f32::NAN, 0.0], [1.0, 1.0]], false), None);
    let far = Line::new(vec![[-1e9, 0.0], [1e9, 5.0]], false).unwrap();
    let on = TextStyle {
        path: Some(TextPath {
            line: Arc::new(far),
            offset: 5.0,
        }),
        ..style(20.0)
    };
    assert!(
        engine().render(&on, "far").is_err(),
        "larger than any picture"
    );
}

#[test]
fn a_text_keeps_its_line_breaks_when_they_are_written_out() {
    use reframe_fx::text::break_lines;
    for text in [
        "Some words that are far too long for one line",
        "First paragraph is long\n\nand another one is long too",
        "كلمات كثيرة لا تتسع في سطر واحد",
    ] {
        let narrow = TextStyle {
            max_width: Some(220.0),
            ..style(30.0)
        };
        let broken = break_lines(&narrow, text).unwrap();
        assert_eq!(broken.chars().count(), text.chars().count());
        assert_eq!(broken.replace('\n', " "), text.replace('\n', " "));
        let lines = engine().measure(&narrow, text).unwrap().lines;
        assert!(lines > 1);
        let wide = TextStyle {
            max_width: None,
            ..narrow
        };
        assert_eq!(engine().measure(&wide, &broken).unwrap().lines, lines);
    }
}
