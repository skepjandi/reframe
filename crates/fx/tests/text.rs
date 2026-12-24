//! Text rendering against the bundled Noto Sans only (hermetic).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use reframe_frame::Frame;
use reframe_fx::FxError;
use reframe_fx::text::*;

const ARABIC: &str = "مرحبا بالعالم";

fn base(size: f32) -> TextStyle {
    TextStyle {
        size,
        ..TextStyle::default()
    }
}

fn ink(style: &TextStyle, text: &str) -> Rect {
    render_text_detailed(style, text).unwrap().ink.expect("ink")
}

fn alpha_at(f: &Frame, x: u32, y: u32) -> u8 {
    f.pixel(x, y).unwrap()[3]
}

fn opaque_count(f: &Frame) -> usize {
    f.data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .count()
}

/// Bounding box of pixels whose alpha exceeds `cut`.
fn bbox(f: &Frame, cut: u8) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..f.height() {
        for x in 0..f.width() {
            if alpha_at(f, x, y) > cut {
                b = Some(match b {
                    None => (x, y, x + 1, y + 1),
                    Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x + 1), e.max(y + 1)),
                });
            }
        }
    }
    b
}

#[test]
fn default_style_draws_white_text_on_transparent() {
    let r = render_text_detailed(&base(64.0), "Hello").unwrap();
    let f = &r.frame;
    assert!(f.width() > 100 && f.height() > 50);
    assert!(
        f.data()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 0 || (p[0] == 255 && p[1] == 255 && p[2] == 255))
    );
    assert!(opaque_count(f) > 300);
    assert_eq!(f.pixel(0, 0).unwrap(), [0, 0, 0, 0]);
}

#[test]
fn capital_h_height_matches_the_font_cap_height() {
    // Noto Sans cap height is 714 / 1000 em.
    let r = ink(&base(200.0), "H");
    let h = f64::from(r.height);
    assert!((h - 142.8).abs() <= 3.0, "cap height {h}");
}

#[test]
fn ink_scales_linearly_with_size() {
    let a = ink(&base(50.0), "Wide Text");
    let b = ink(&base(100.0), "Wide Text");
    let ratio = f64::from(b.width) / f64::from(a.width);
    assert!((ratio - 2.0).abs() < 0.08, "{ratio}");
    let m50 = measure_text(&base(50.0), "Wide Text").unwrap();
    let m100 = measure_text(&base(100.0), "Wide Text").unwrap();
    assert!((m100.width / m50.width - 2.0).abs() < 0.05);
    assert!((m100.height - 2.0 * m50.height).abs() < 0.01);
}

#[test]
fn measured_metrics_agree_with_the_render() {
    let style = base(60.0);
    let r = render_text_detailed(&style, "Metrics").unwrap();
    let m = measure_text(&style, "Metrics").unwrap();
    assert_eq!(r.metrics, m);
    assert_eq!(m.lines, 1);
    assert!(!m.rtl);
    assert!((m.height - 72.0).abs() < 0.01, "60 px at line height 1.2");
    let ink = r.ink.unwrap();
    assert!(
        ink.width as f32 <= m.width + 2.0,
        "ink fits the advance width"
    );
    assert_eq!(
        (r.text_box.width, r.text_box.height),
        (m.width.ceil() as u32, m.height.ceil() as u32)
    );
    let tb = r.text_box;
    assert!(ink.x >= tb.x - 4 && ink.y >= tb.y - 4);
    assert!(ink.x + ink.width as i32 <= tb.x + tb.width as i32 + 4);
}

#[test]
fn bold_is_wider_and_heavier_than_regular() {
    let regular = render_text_detailed(&base(80.0), "Weight").unwrap();
    let bold = render_text_detailed(
        &TextStyle {
            weight: 700,
            ..base(80.0)
        },
        "Weight",
    )
    .unwrap();
    assert!(bold.metrics.width > regular.metrics.width);
    assert!(opaque_count(&bold.frame) > opaque_count(&regular.frame));
}

#[test]
fn italic_slants_glyphs_to_the_right() {
    let plain = ink(&base(120.0), "I");
    let slanted = ink(
        &TextStyle {
            italic: true,
            ..base(120.0)
        },
        "I",
    );
    assert!(
        slanted.width > plain.width + 10,
        "{} vs {}",
        slanted.width,
        plain.width
    );
    let f = render_text(
        &TextStyle {
            italic: true,
            ..base(120.0)
        },
        "I",
    )
    .unwrap();
    let (x0, y0, x1, y1) = bbox(&f, 128).unwrap();
    let centre = |y: u32| {
        let xs: Vec<u32> = (x0..x1).filter(|&x| alpha_at(&f, x, y) > 128).collect();
        f64::from(xs.iter().sum::<u32>()) / xs.len() as f64
    };
    assert!(
        centre(y0 + 4) > centre(y1 - 4) + 10.0,
        "top is right of the bottom"
    );
}

#[test]
fn stroke_grows_the_ink_by_its_width_with_the_stroke_colour() {
    let plain = render_text_detailed(&base(100.0), "H").unwrap();
    let style = TextStyle {
        stroke: Some(Stroke {
            width: 6.0,
            color: [255, 0, 0, 255],
        }),
        ..base(100.0)
    };
    let stroked = render_text_detailed(&style, "H").unwrap();
    let (a, b) = (plain.ink.unwrap(), stroked.ink.unwrap());
    assert_eq!(
        (a.width, a.height),
        (b.width, b.height),
        "reported ink is the glyph fill only"
    );
    let pb = bbox(&plain.frame, 0).unwrap();
    let sb = bbox(&stroked.frame, 0).unwrap();
    let (pw, sw) = (pb.2 - pb.0, sb.2 - sb.0);
    assert!(
        (9..=14).contains(&(sw - pw)),
        "grew by about 2 * 6 (AA edges): {pw} -> {sw}"
    );
    // Just outside the glyph's left stem, inside the stroke, the colour is the stroke's.
    let y = (sb.1 + sb.3) / 2;
    let px = stroked.frame.pixel(sb.0 + 2, y).unwrap();
    assert_eq!((px[0], px[1], px[2], px[3]), (255, 0, 0, 255));
    let row = sb.1 + 12;
    let first_white = (sb.0..sb.2)
        .find(|&x| stroked.frame.pixel(x, row).unwrap() == [255, 255, 255, 255])
        .unwrap();
    assert!(
        first_white - sb.0 >= 4,
        "a stroke band precedes the stem: {}",
        first_white - sb.0
    );
    assert_eq!(
        stroked.frame.pixel(first_white - 3, row).unwrap(),
        [255, 0, 0, 255]
    );
}

#[test]
fn zero_width_stroke_draws_nothing() {
    let a = render_text(&base(50.0), "Ab").unwrap();
    let b = render_text(
        &TextStyle {
            stroke: Some(Stroke {
                width: 0.0,
                color: [255, 0, 0, 255],
            }),
            ..base(50.0)
        },
        "Ab",
    )
    .unwrap();
    assert_eq!(a, b);
}

#[test]
fn shadow_offsets_a_copy_of_the_text() {
    let plain = render_text(&base(80.0), "H").unwrap();
    let style = TextStyle {
        shadow: Some(Shadow {
            dx: 20.0,
            dy: 12.0,
            blur: 0.0,
            color: [0, 0, 255, 255],
        }),
        ..base(80.0)
    };
    let r = render_text_detailed(&style, "H").unwrap();
    let pb = bbox(&plain, 0).unwrap();
    let sb = bbox(&r.frame, 0).unwrap();
    assert_eq!(sb.2 - sb.0, pb.2 - pb.0 + 20, "grew right by dx");
    assert_eq!(sb.3 - sb.1, pb.3 - pb.1 + 12, "grew down by dy");
    let blue = r
        .frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] == 255 && p[0] == 0 && p[3] == 255)
        .count();
    assert!(blue > 200, "{blue}");
    // Negative offsets grow the left/top instead.
    let neg = TextStyle {
        shadow: Some(Shadow {
            dx: -20.0,
            dy: -12.0,
            blur: 0.0,
            color: [0, 0, 255, 255],
        }),
        ..base(80.0)
    };
    let nb = bbox(&render_text(&neg, "H").unwrap(), 0).unwrap();
    assert_eq!(nb.2 - nb.0, pb.2 - pb.0 + 20);
}

#[test]
fn blurred_shadow_is_soft_and_spreads_beyond_the_glyph() {
    let hard = TextStyle {
        shadow: Some(Shadow {
            dx: 0.0,
            dy: 0.0,
            blur: 0.0,
            color: [0, 0, 0, 255],
        }),
        color: [255, 255, 255, 0],
        ..base(80.0)
    };
    let soft = TextStyle {
        shadow: Some(Shadow {
            dx: 0.0,
            dy: 0.0,
            blur: 6.0,
            color: [0, 0, 0, 255],
        }),
        color: [255, 255, 255, 0],
        ..base(80.0)
    };
    let h = render_text(&hard, "H").unwrap();
    let s = render_text(&soft, "H").unwrap();
    assert!(s.width() > h.width());
    let partial = s
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 10 && p[3] < 245)
        .count();
    let partial_hard = h
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 10 && p[3] < 245)
        .count();
    assert!(partial > partial_hard * 3, "{partial} vs {partial_hard}");
}

#[test]
fn background_box_surrounds_the_text_with_padding_and_rounded_corners() {
    let style = TextStyle {
        background: Some(Background {
            color: [10, 20, 30, 255],
            padding: 20.0,
            radius: 12.0,
        }),
        ..base(60.0)
    };
    let r = render_text_detailed(&style, "Box").unwrap();
    let m = r.metrics;
    assert_eq!(r.frame.width(), (m.width.ceil() as u32) + 40);
    assert_eq!(r.frame.height(), (m.height.ceil() as u32) + 40);
    assert_eq!(r.text_box.x, 20);
    assert_eq!(r.text_box.y, 20);
    assert_eq!(
        r.frame.pixel(r.frame.width() / 2, 2).unwrap(),
        [10, 20, 30, 255],
        "edge midpoints are filled"
    );
    assert_eq!(alpha_at(&r.frame, 0, 0), 0, "the corner is rounded away");
    assert_eq!(
        alpha_at(&r.frame, r.frame.width() - 1, r.frame.height() - 1),
        0
    );
    let square = TextStyle {
        background: Some(Background {
            color: [10, 20, 30, 255],
            padding: 20.0,
            radius: 0.0,
        }),
        ..base(60.0)
    };
    assert_eq!(alpha_at(&render_text(&square, "Box").unwrap(), 0, 0), 255);
    let text_px = r
        .frame
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] == 255 && p[3] == 255)
        .count();
    assert!(text_px > 100, "white glyphs over the box");
}

#[test]
fn background_works_for_empty_text() {
    let style = TextStyle {
        background: Some(Background {
            color: [1, 2, 3, 255],
            padding: 5.0,
            radius: 0.0,
        }),
        ..base(30.0)
    };
    let r = render_text_detailed(&style, "").unwrap();
    assert!(r.ink.is_none());
    assert_eq!(
        r.frame
            .pixel(r.frame.width() / 2, r.frame.height() / 2)
            .unwrap(),
        [1, 2, 3, 255]
    );
}

#[test]
fn empty_and_blank_text_render_a_transparent_strip() {
    let r = render_text_detailed(&base(30.0), "").unwrap();
    assert_eq!(r.frame.width(), 1, "no advance width");
    assert_eq!(r.metrics.lines, 1, "an empty paragraph is one empty line");
    assert!(r.frame.data().iter().all(|&b| b == 0));
    assert!(r.ink.is_none());
    let blank = render_text_detailed(&base(30.0), "   ").unwrap();
    assert!(blank.ink.is_none());
    assert!(blank.metrics.width > 0.0);
}

#[test]
fn alignment_places_short_lines_relative_to_the_widest() {
    let text = "Wide line here\nshort";
    let left_of = |align: TextAlign| {
        let f = render_text(
            &TextStyle {
                align,
                ..base(40.0)
            },
            text,
        )
        .unwrap();
        // Bounding box of the second line only.
        let (_, _, _, bottom) = bbox(&f, 0).unwrap();
        let mut x0 = u32::MAX;
        let mut x1 = 0;
        for y in (bottom - 30)..bottom {
            for x in 0..f.width() {
                if alpha_at(&f, x, y) > 0 {
                    x0 = x0.min(x);
                    x1 = x1.max(x + 1);
                }
            }
        }
        (x0, x1, f.width())
    };
    let (l0, _, _) = left_of(TextAlign::Left);
    let (c0, c1, cw) = left_of(TextAlign::Center);
    let (r0, r1, rw) = left_of(TextAlign::Right);
    let (s0, _, _) = left_of(TextAlign::Start);
    assert!(l0 <= 6, "left starts at the edge: {l0}");
    assert_eq!(s0, l0, "start == left for LTR");
    let centre_error = (f64::from(c0 + c1) / 2.0 - f64::from(cw) / 2.0).abs();
    assert!(centre_error < 6.0, "{centre_error}");
    assert!(rw - r1 <= 8, "right edge flush: {}", rw - r1);
    assert!(r0 > c0 && c0 > l0);
}

#[test]
fn max_width_wraps_into_multiple_lines() {
    let text = "the quick brown fox jumps over the lazy dog";
    let free = measure_text(&base(40.0), text).unwrap();
    assert_eq!(free.lines, 1);
    let wrapped = measure_text(
        &TextStyle {
            max_width: Some(300.0),
            ..base(40.0)
        },
        text,
    )
    .unwrap();
    assert!(wrapped.lines >= 4, "{}", wrapped.lines);
    assert!(wrapped.width <= 300.0 + 0.5);
    assert!((wrapped.height - wrapped.lines as f32 * 48.0).abs() < 0.01);
    let f = render_text(
        &TextStyle {
            max_width: Some(300.0),
            ..base(40.0)
        },
        text,
    )
    .unwrap();
    assert!(f.width() <= 310 && f.height() >= 190);
    let hard = measure_text(&base(40.0), "a\nb\n\nc").unwrap();
    assert_eq!(hard.lines, 4);
}

#[test]
fn justify_stretches_wrapped_lines_to_the_width() {
    let text = "the quick brown fox jumps over the lazy dog and keeps running far away";
    let style = TextStyle {
        align: TextAlign::Justify,
        max_width: Some(320.0),
        ..base(30.0)
    };
    let m = measure_text(&style, text).unwrap();
    assert!(m.lines > 1);
    let f = render_text(&style, text).unwrap();
    let (x0, _, x1, _) = bbox(&f, 0).unwrap();
    assert!(x1 - x0 >= 300, "{}", x1 - x0);
}

#[test]
fn line_height_scales_total_height() {
    let tight = measure_text(
        &TextStyle {
            line_height: 1.0,
            ..base(50.0)
        },
        "a\nb",
    )
    .unwrap();
    let loose = measure_text(
        &TextStyle {
            line_height: 2.0,
            ..base(50.0)
        },
        "a\nb",
    )
    .unwrap();
    assert!((tight.height - 100.0).abs() < 0.01);
    assert!((loose.height - 200.0).abs() < 0.01);
}

#[test]
fn letter_spacing_widens_by_em_per_glyph() {
    let a = measure_text(&base(100.0), "iiii").unwrap();
    let b = measure_text(
        &TextStyle {
            letter_spacing: 0.5,
            ..base(100.0)
        },
        "iiii",
    )
    .unwrap();
    assert!(
        (b.width - a.width - 4.0 * 50.0).abs() < 1.0,
        "{} -> {}",
        a.width,
        b.width
    );
    let tight = measure_text(
        &TextStyle {
            letter_spacing: -0.1,
            ..base(100.0)
        },
        "iiii",
    )
    .unwrap();
    assert!(tight.width < a.width);
}

#[test]
fn underline_draws_a_bar_below_the_baseline() {
    let plain = render_text_detailed(&base(80.0), "Hi").unwrap();
    let under = render_text_detailed(
        &TextStyle {
            underline: true,
            ..base(80.0)
        },
        "Hi",
    )
    .unwrap();
    assert!(opaque_count(&under.frame) > opaque_count(&plain.frame) + 100);
    let pb = bbox(&plain.frame, 0).unwrap();
    let ub = bbox(&under.frame, 0).unwrap();
    assert!(ub.3 > pb.3, "underline reaches below the glyphs");
    let bar_row = ub.3 - 1;
    let covered = (ub.0..ub.2)
        .filter(|&x| alpha_at(&under.frame, x, bar_row) == 255)
        .count() as u32;
    assert!(covered >= under.metrics.width as u32 - 6, "{covered}");
}

#[test]
fn rtl_text_is_detected_shaped_and_starts_on_the_right() {
    let m = measure_text(&base(50.0), ARABIC).unwrap();
    assert!(m.rtl);
    assert!(m.width > 100.0);
    let r = render_text_detailed(&base(50.0), ARABIC).unwrap();
    assert!(r.ink.is_some());
    assert!(opaque_count(&r.frame) > 500);
    assert!(!measure_text(&base(50.0), "abc").unwrap().rtl);
    // Start alignment on a narrow RTL paragraph hugs the right edge; Left hugs the left.
    let wrapped = |align| {
        let s = TextStyle {
            align,
            max_width: Some(400.0),
            ..base(40.0)
        };
        let f = render_text(&s, "مرحبا").unwrap();
        (bbox(&f, 0).unwrap(), f.width())
    };
    let (start, sw) = wrapped(TextAlign::Start);
    let (left, _) = wrapped(TextAlign::Left);
    assert!(start.2 >= sw - 8, "start-aligned RTL is flush right");
    assert!(left.0 <= 8, "left-aligned is flush left");
}

#[test]
fn mixed_direction_text_renders_both_scripts() {
    let r = render_text_detailed(&base(50.0), "abc مرحبا def").unwrap();
    assert!(r.ink.is_some());
    assert!(r.metrics.lines == 1);
}

#[test]
fn rendering_is_deterministic_and_matches_a_fresh_engine() {
    let style = TextStyle {
        stroke: Some(Stroke {
            width: 3.0,
            color: [0, 0, 0, 255],
        }),
        shadow: Some(Shadow {
            dx: 3.0,
            dy: 3.0,
            blur: 2.0,
            color: [0, 0, 0, 128],
        }),
        ..base(40.0)
    };
    let a = render_text(&style, "Same").unwrap();
    assert_eq!(a, render_text(&style, "Same").unwrap());
    assert_eq!(a, TextEngine::new().render(&style, "Same").unwrap().frame);
}

#[test]
fn threads_do_not_change_the_pixels() {
    let style = TextStyle {
        stroke: Some(Stroke {
            width: 5.0,
            color: [9, 9, 9, 255],
        }),
        ..base(60.0)
    };
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| render_text(&style, "Det").unwrap());
    let four = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap()
        .install(|| render_text(&style, "Det").unwrap());
    assert_eq!(one, four);
}

#[test]
fn hostile_styles_are_rejected_with_typed_errors() {
    let bad = |s: TextStyle| matches!(render_text(&s, "x"), Err(FxError::BadParam { .. }));
    assert!(bad(TextStyle {
        size: 0.0,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        size: f32::NAN,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        size: 5000.0,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        weight: 50,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        weight: 901,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        line_height: 0.0,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        letter_spacing: f32::INFINITY,
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        max_width: Some(0.0),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        font: FontSource::Family("  ".into()),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        stroke: Some(Stroke {
            width: 65.0,
            color: [0; 4]
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        stroke: Some(Stroke {
            width: f32::NAN,
            color: [0; 4]
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        shadow: Some(Shadow {
            dx: 600.0,
            dy: 0.0,
            blur: 0.0,
            color: [0; 4]
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        shadow: Some(Shadow {
            dx: 0.0,
            dy: -600.0,
            blur: 0.0,
            color: [0; 4]
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        shadow: Some(Shadow {
            dx: 0.0,
            dy: 0.0,
            blur: 200.0,
            color: [0; 4]
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        background: Some(Background {
            color: [0; 4],
            padding: -1.0,
            radius: 0.0
        }),
        ..base(10.0)
    }));
    assert!(bad(TextStyle {
        background: Some(Background {
            color: [0; 4],
            padding: 0.0,
            radius: 9999.0
        }),
        ..base(10.0)
    }));
    assert!(matches!(
        measure_text(&base(10.0), &"x".repeat(MAX_TEXT_BYTES + 1)),
        Err(FxError::BadParam { .. })
    ));
}

#[test]
fn oversized_canvases_are_refused_not_allocated() {
    let huge = TextStyle {
        background: Some(Background {
            color: [0, 0, 0, 255],
            padding: 512.0,
            radius: 0.0,
        }),
        ..base(1024.0)
    };
    let long = "W".repeat(400);
    assert!(matches!(
        render_text(&huge, &long),
        Err(FxError::BadParam { .. })
    ));
}

#[test]
fn long_text_within_limits_renders() {
    let s = "abc ".repeat(500);
    let style = TextStyle {
        max_width: Some(800.0),
        ..base(20.0)
    };
    let m = measure_text(&style, &s).unwrap();
    assert!(m.lines > 5);
}

#[test]
fn control_characters_and_exotic_text_never_panic() {
    let samples = [
        "\u{0}\u{1}\u{7f}",
        "\t\t\r\n\r\n",
        "a\u{200d}b\u{feff}",
        "👩‍👩‍👧‍👦 🎬",
        "日本語のテキスト",
        "e\u{301}\u{301}\u{301}",
        "\u{202e}abc\u{202c}",
        "z̷̧̛͓͈̼̪̹͔̱a̸̡l̷g̷o̵",
    ];
    for s in samples {
        let r = render_text_detailed(&base(32.0), s);
        assert!(r.is_ok(), "{s:?}: {r:?}");
        assert!(measure_text(&base(32.0), s).is_ok());
    }
}

#[test]
fn user_fonts_load_from_data_and_files_and_render_by_family() {
    let mut engine = TextEngine::new();
    assert!(engine.families().iter().any(|f| f == BUNDLED_FAMILY));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/fonts/NotoSansArabic-Regular.ttf");
    let family = engine.load_font_file(&path).unwrap();
    assert!(family.contains("Arabic"), "{family}");
    let family2 = engine
        .load_font_data(std::fs::read(&path).unwrap())
        .unwrap();
    assert_eq!(family, family2);
    let style = TextStyle {
        font: FontSource::Family(family),
        ..base(40.0)
    };
    assert!(engine.render(&style, ARABIC).unwrap().ink.is_some());
    assert!(
        engine.families().windows(2).all(|w| w[0] < w[1]),
        "sorted and unique"
    );
}

#[test]
fn bad_font_inputs_are_typed_errors() {
    let mut engine = TextEngine::new();
    assert!(matches!(
        engine.load_font_data(Vec::new()),
        Err(FxError::Font(_))
    ));
    assert!(matches!(
        engine.load_font_data(vec![1, 2, 3, 4, 5, 6, 7, 8]),
        Err(FxError::Font(_))
    ));
    assert!(matches!(
        engine.load_font_data(b"wOFF garbage".to_vec()),
        Err(FxError::Font(_))
    ));
    let missing = std::path::Path::new("/definitely/not/here.ttf");
    assert!(
        matches!(engine.load_font_file(missing), Err(FxError::Font(m)) if m.contains("here.ttf"))
    );
}

#[test]
fn unknown_family_falls_back_to_a_usable_font() {
    let style = TextStyle {
        font: FontSource::Family("No Such Family 123".into()),
        ..base(40.0)
    };
    let r = render_text_detailed(&style, "fallback").unwrap();
    assert!(r.ink.is_some());
}

#[test]
fn system_font_engine_still_renders_with_the_bundled_font() {
    let mut engine = TextEngine::with_system_fonts();
    assert!(engine.families().iter().any(|f| f == BUNDLED_FAMILY));
    let r = engine.render(&base(40.0), "System").unwrap();
    assert!(r.ink.is_some());
}

// ---- animation ----

fn crop(f: &Frame, r: Rect) -> Vec<u8> {
    let mut out = Vec::new();
    for y in r.y..r.y + r.height as i32 {
        for x in r.x..r.x + r.width as i32 {
            out.extend_from_slice(&f.pixel(x as u32, y as u32).unwrap());
        }
    }
    out
}

#[test]
fn animated_canvas_size_is_constant_across_progress() {
    let a = TextAnimation::new(Unit::Character, Effect::Bounce);
    let sizes: Vec<(u32, u32)> = (0..=10)
        .map(|i| {
            let f = render_text_animated(&base(40.0), "Bounce", &a, i as f32 / 10.0).unwrap();
            (f.width(), f.height())
        })
        .collect();
    assert!(sizes.windows(2).all(|w| w[0] == w[1]));
}

#[test]
fn finished_animation_equals_the_static_render() {
    let style = TextStyle {
        stroke: Some(Stroke {
            width: 2.0,
            color: [0, 0, 0, 255],
        }),
        ..base(44.0)
    };
    let stat = render_text_detailed(&style, "Done now").unwrap();
    for effect in Effect::ALL {
        for unit in [Unit::Character, Unit::Word, Unit::Line] {
            let a = TextAnimation {
                unit,
                effect,
                stagger: 0.5,
                seed: 3,
            };
            let anim = TextEngine::new()
                .render_animated(&style, "Done now", &a, 1.0)
                .unwrap();
            assert_eq!(
                anim.ink.unwrap().width,
                stat.ink.unwrap().width,
                "{effect:?} {unit:?}"
            );
            assert_eq!(
                opaque_count(&anim.frame),
                opaque_count(&stat.frame),
                "{effect:?} {unit:?}"
            );
        }
    }
    let _ = crop(&stat.frame, stat.ink.unwrap());
}

#[test]
fn entrance_effects_start_empty() {
    for effect in [Effect::Typewriter, Effect::Fade, Effect::Slide, Effect::Pop] {
        let a = TextAnimation::new(Unit::Character, effect);
        let f = render_text_animated(&base(40.0), "Hidden", &a, 0.0).unwrap();
        assert_eq!(opaque_count(&f), 0, "{effect:?}");
    }
}

#[test]
fn typewriter_reveals_progressively_left_to_right() {
    let a = TextAnimation {
        unit: Unit::Character,
        effect: Effect::Typewriter,
        stagger: 0.0,
        seed: 0,
    };
    let style = base(40.0);
    let counts: Vec<usize> = [0.0, 0.34, 0.67, 1.0]
        .iter()
        .map(|&p| opaque_count(&render_text_animated(&style, "abc", &a, p).unwrap()))
        .collect();
    assert_eq!(counts[0], 0);
    assert!(counts.windows(2).all(|w| w[1] > w[0]), "{counts:?}");
    let half = render_text_animated(&style, "abc", &a, 0.34).unwrap();
    let full = render_text_animated(&style, "abc", &a, 1.0).unwrap();
    let hb = bbox(&half, 0).unwrap();
    let fb = bbox(&full, 0).unwrap();
    assert_eq!(hb.0, fb.0, "the first glyph is where it will stay");
    assert!(hb.2 < fb.2);
}

#[test]
fn pop_scales_words_and_slide_moves_them() {
    let style = base(60.0);
    let pop = TextAnimation {
        unit: Unit::Word,
        effect: Effect::Pop,
        stagger: 0.0,
        seed: 0,
    };
    let small = bbox(
        &render_text_animated(&style, "ab cd", &pop, 0.2).unwrap(),
        0,
    )
    .unwrap();
    let full = bbox(
        &render_text_animated(&style, "ab cd", &pop, 1.0).unwrap(),
        0,
    )
    .unwrap();
    assert!(
        small.2 - small.0 < full.2 - full.0,
        "mid-pop words are smaller"
    );
    let slide = TextAnimation {
        unit: Unit::Line,
        effect: Effect::Slide,
        stagger: 0.0,
        seed: 0,
    };
    let early = bbox(
        &render_text_animated(&style, "slide", &slide, 0.5).unwrap(),
        0,
    )
    .unwrap();
    let done = bbox(
        &render_text_animated(&style, "slide", &slide, 1.0).unwrap(),
        0,
    )
    .unwrap();
    assert!(early.0 < done.0, "slides in from the left");
}

#[test]
fn bounce_and_wave_and_glitch_move_pixels() {
    let style = base(60.0);
    let bounce = TextAnimation {
        unit: Unit::Character,
        effect: Effect::Bounce,
        stagger: 0.0,
        seed: 0,
    };
    let up = bbox(
        &render_text_animated(&style, "Hop", &bounce, 0.05).unwrap(),
        0,
    )
    .unwrap();
    let rest = bbox(
        &render_text_animated(&style, "Hop", &bounce, 1.0).unwrap(),
        0,
    )
    .unwrap();
    assert!(up.1 < rest.1, "starts above");
    let wave = TextAnimation::new(Unit::Character, Effect::Wave);
    let w_mid = render_text_animated(&style, "Wave", &wave, 0.3).unwrap();
    let w_end = render_text_animated(&style, "Wave", &wave, 1.0).unwrap();
    assert_ne!(w_mid, w_end);
    let glitch = TextAnimation {
        unit: Unit::Character,
        effect: Effect::Glitch,
        stagger: 0.0,
        seed: 5,
    };
    let g0 = render_text_animated(&style, "Glitch", &glitch, 0.2).unwrap();
    let g1 = render_text_animated(&style, "Glitch", &glitch, 1.0).unwrap();
    assert_ne!(g0, g1);
    assert_eq!(
        g0,
        render_text_animated(&style, "Glitch", &glitch, 0.2).unwrap(),
        "seeded"
    );
}

#[test]
fn animation_works_with_italic_underline_and_effects() {
    let style = TextStyle {
        italic: true,
        underline: true,
        stroke: Some(Stroke {
            width: 2.0,
            color: [0, 0, 0, 255],
        }),
        shadow: Some(Shadow {
            dx: 2.0,
            dy: 2.0,
            blur: 1.0,
            color: [0, 0, 0, 90],
        }),
        background: Some(Background {
            color: [0, 0, 0, 90],
            padding: 6.0,
            radius: 3.0,
        }),
        ..base(36.0)
    };
    for effect in Effect::ALL {
        let a = TextAnimation::new(Unit::Word, effect);
        for p in [0.0, 0.3, 1.0] {
            assert!(render_text_animated(&style, "two words\nand lines", &a, p).is_ok());
        }
    }
}

#[test]
fn animation_inputs_are_validated() {
    let a = TextAnimation::new(Unit::Character, Effect::Fade);
    for p in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
        assert!(
            matches!(
                render_text_animated(&base(20.0), "x", &a, p),
                Err(FxError::BadParam { .. })
            ),
            "{p}"
        );
    }
    let bad = TextAnimation { stagger: 2.0, ..a };
    assert!(render_text_animated(&base(20.0), "x", &bad, 0.5).is_err());
    assert!(
        render_text_animated(
            &TextStyle {
                size: 0.0,
                ..base(20.0)
            },
            "x",
            &a,
            0.5
        )
        .is_err()
    );
}

#[test]
fn keyword_highlight_changes_only_highlighted_word_pixels() {
    let style = base(52.0);
    let normal = render_text_detailed(&style, "One Two").unwrap().frame;
    let highlighted =
        render_text_highlighted(&style, "One Two", &["Two".to_owned()], [255, 32, 16, 255])
            .unwrap()
            .frame;
    assert_eq!(
        (normal.width(), normal.height()),
        (highlighted.width(), highlighted.height())
    );
    let first_word_end = measure_text(&style, "One ").unwrap().width.ceil() as u32;
    for y in 0..normal.height() {
        for x in 0..normal.width() {
            let before = normal.pixel(x, y).unwrap();
            let after = highlighted.pixel(x, y).unwrap();
            if before != after {
                assert!(x >= first_word_end);
            }
            assert!(after[0] >= after[1] && after[1] >= after[2]);
        }
    }
    assert_ne!(normal, highlighted);
}

mod pieces {
    use reframe_frame::Frame;
    use reframe_fx::text::{
        Edge, Effect, Piece, Pieces, TextAnimation, TextStyle, Unit, element_state,
        render_text_animated_detailed, render_text_detailed, render_text_in_pieces,
    };

    fn style() -> TextStyle {
        TextStyle {
            size: 40.0,
            ..TextStyle::default()
        }
    }

    /// How much of the picture is covered, in the columns from `from` to `to` of the text.
    fn covered(frame: &Frame, from: i64, to: i64) -> f64 {
        let mut sum = 0.0;
        for y in 0..frame.height() {
            for x in from.max(0)..to.min(i64::from(frame.width())) {
                sum += f64::from(frame.pixel(x as u32, y).unwrap()[3]);
            }
        }
        sum
    }

    #[test]
    fn pieces_at_rest_are_the_text_itself() {
        for italic in [false, true] {
            let style = TextStyle { italic, ..style() };
            let plain = render_text_detailed(&style, "Two words").unwrap();
            let rest = |_: usize, _: usize| Piece::REST;
            let layer = Pieces {
                unit: Unit::Word,
                at: &rest,
            };
            let moved = render_text_in_pieces(&style, "Two words", &[layer]).unwrap();
            assert_eq!(moved.text_box, plain.text_box);
            assert_eq!(moved.at_rest, plain.at_rest);
            let pairs = moved.frame.data().iter().zip(plain.frame.data());
            let worst = pairs.map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(1), "{worst:?}");
        }
    }

    #[test]
    fn each_word_moves_alone_and_the_picture_grows_with_it() {
        let second = |i: usize, count: usize| {
            assert_eq!(count, 2);
            Piece {
                offset: [0.0, if i == 1 { 300.0 } else { 0.0 }],
                ..Piece::REST
            }
        };
        let layer = Pieces {
            unit: Unit::Word,
            at: &second,
        };
        let plain = render_text_detailed(&style(), "Two words").unwrap();
        let moved = render_text_in_pieces(&style(), "Two words", &[layer]).unwrap();
        assert!(moved.frame.height() >= plain.frame.height() + 250);
        let sides = |rect: reframe_fx::text::Rect| (rect.width, rect.height);
        assert_eq!(sides(moved.at_rest), sides(plain.at_rest));
        let all = |frame: &Frame| covered(frame, 0, i64::from(frame.width()));
        let (before, after) = (all(&plain.frame), all(&moved.frame));
        assert!((before / after - 1.0).abs() < 0.01, "{before} {after}");
    }

    #[test]
    fn layers_add_up_and_what_is_wiped_away_is_gone() {
        let halves = |_: usize, _: usize| Piece {
            alpha: 0.5,
            ..Piece::REST
        };
        let wipe = |_: usize, _: usize| Piece {
            wipe: Some((Edge::Left, 0.5)),
            ..Piece::REST
        };
        let layers = [
            Pieces {
                unit: Unit::Character,
                at: &halves,
            },
            Pieces {
                unit: Unit::Line,
                at: &wipe,
            },
        ];
        let plain = render_text_detailed(&style(), "HHHHHHHH").unwrap();
        let shown = render_text_in_pieces(&style(), "HHHHHHHH", &layers).unwrap();
        let start = i64::from(shown.text_box.x);
        let middle = start + i64::from(shown.text_box.width) / 2;
        assert_eq!(covered(&shown.frame, middle + 1, i64::MAX), 0.0);
        let left = covered(&shown.frame, start, middle) / covered(&plain.frame, start, middle);
        assert!((left - 0.5).abs() < 0.03, "{left}");
    }

    #[test]
    fn a_character_animation_is_the_same_as_pieces() {
        let animation = TextAnimation::new(Unit::Character, Effect::Pop);
        for progress in [0.2f32, 0.5, 0.8] {
            let old = render_text_animated_detailed(&style(), "Pop", &animation, progress).unwrap();
            let at = |i: usize, n: usize| element_state(&animation, i, n, progress).piece(40.0);
            let layer = Pieces {
                unit: Unit::Character,
                at: &at,
            };
            let new = render_text_in_pieces(&style(), "Pop", &[layer]).unwrap();
            let sums = [&old.frame, &new.frame].map(|f| covered(f, 0, i64::from(f.width())));
            assert!((sums[0] / sums[1] - 1.0).abs() < 0.02, "{sums:?}");
        }
    }

    #[test]
    fn wild_pieces_are_cut_off_and_do_not_fail() {
        for bad in [f32::NAN, f32::INFINITY, 1e30, -1e6] {
            let at = |_: usize, _: usize| Piece {
                offset: [bad, 0.0],
                rotation: bad,
                scale: bad,
                ..Piece::REST
            };
            let layer = Pieces {
                unit: Unit::Character,
                at: &at,
            };
            render_text_in_pieces(&style(), "Wild", &[layer]).unwrap();
        }
    }
}
