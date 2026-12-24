//! Keeps the registry tables in `docs/wiki/fx-crate.md` identical to the registries.
//!
//! The page has `<!-- BEGIN GENERATED:name -->` / `<!-- END GENERATED:name -->` blocks. This test
//! regenerates them and fails on any difference; run with `REFRAME_UPDATE_DOCS=1` to rewrite the
//! file instead.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::path::PathBuf;

use reframe_fx::adjust::ADJUSTMENT_PARAMS;
use reframe_fx::effects::{self, ParamSpec};
use reframe_fx::filters;
use reframe_fx::hsl::BAND_NAMES;
use reframe_fx::text::{self, Effect, presets};

fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

fn adjustments() -> String {
    let mut s = String::from("| Parameter | Range | Neutral | Meaning |\n|---|---|---|---|\n");
    for p in ADJUSTMENT_PARAMS {
        let _ = writeln!(
            s,
            "| `{}` | {} to {} | {} | {} |",
            p.name,
            num(f64::from(p.min)),
            num(f64::from(p.max)),
            num(f64::from(p.neutral)),
            p.doc
        );
    }
    let _ = writeln!(
        s,
        "\nHSL qualifier bands: {}.",
        BAND_NAMES
            .iter()
            .map(|b| format!("`{b}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    s
}

fn params(specs: &[ParamSpec]) -> String {
    if specs.is_empty() {
        return "none".to_owned();
    }
    specs
        .iter()
        .map(|p| {
            format!(
                "`{}` {} {}..{} ({})",
                p.name,
                p.kind.label(),
                num(p.min),
                num(p.max),
                num(p.default)
            )
        })
        .collect::<Vec<_>>()
        .join("<br>")
}

fn effect_table() -> String {
    let mut s = format!(
        "{} effects.\n\n| Id | Name | Category | Light | Parameters: kind min..max (default) |\n|---|---|---|---|---|\n",
        effects::all().len()
    );
    for e in effects::all() {
        let _ = writeln!(
            s,
            "| `{}` | {} | {} | {:?} | {} |",
            e.id,
            e.name,
            e.category.label(),
            e.light,
            params(e.params)
        );
    }
    s
}

fn filter_table() -> String {
    let mut s = format!(
        "{} filters.\n\n| Id | Name | Category | Non-neutral settings |\n|---|---|---|---|\n",
        filters::all().len()
    );
    for f in filters::all() {
        let mut parts: Vec<String> = ADJUSTMENT_PARAMS
            .iter()
            .filter_map(|p| {
                let v = f.look.adjustments.get(p.name)?;
                (v != p.neutral).then(|| format!("{} {}", p.name, num(f64::from(v))))
            })
            .collect();
        if !f.look.curves.is_identity() {
            parts.push("curves".to_owned());
        }
        if !f.look.balance.is_neutral() {
            parts.push("colour balance".to_owned());
        }
        if !f.look.hsl.is_neutral() {
            parts.push("HSL".to_owned());
        }
        if f.look.lut.is_some() {
            parts.push("generated LUT".to_owned());
        }
        let _ = writeln!(
            s,
            "| `{}` | {} | {} | {} |",
            f.id,
            f.name,
            f.category.label(),
            parts.join(", ")
        );
    }
    s
}

fn text_table() -> String {
    let mut s = format!(
        "{} presets.\n\n| Id | Name | Category | Size/weight | Decorations | Animation |\n|---|---|---|---|---|---|\n",
        presets::all().len()
    );
    for p in presets::all() {
        let mut deco = Vec::new();
        if p.style.italic {
            deco.push("italic".to_owned());
        }
        if p.style.underline {
            deco.push("underline".to_owned());
        }
        if let Some(st) = p.style.stroke {
            deco.push(format!("stroke {}", num(f64::from(st.width))));
        }
        if let Some(sh) = p.style.shadow {
            deco.push(format!(
                "shadow {},{} blur {}",
                num(f64::from(sh.dx)),
                num(f64::from(sh.dy)),
                num(f64::from(sh.blur))
            ));
        }
        if let Some(b) = p.style.background {
            deco.push(format!(
                "box pad {} radius {}",
                num(f64::from(b.padding)),
                num(f64::from(b.radius))
            ));
        }
        let anim = p.animation.map_or("-".to_owned(), |a| {
            format!(
                "{:?} by {:?}, stagger {}",
                a.effect,
                a.unit,
                num(f64::from(a.stagger))
            )
        });
        let _ = writeln!(
            s,
            "| `{}` | {} | {} | {}px / {} | {} | {} |",
            p.id,
            p.name,
            p.category.label(),
            num(f64::from(p.style.size)),
            p.style.weight,
            if deco.is_empty() {
                "-".to_owned()
            } else {
                deco.join(", ")
            },
            anim
        );
    }
    let _ = write!(
        s,
        "\nAnimation effects: {}.\n",
        Effect::ALL
            .iter()
            .map(|e| format!("`{}`", e.label()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    s
}

fn blocks() -> Vec<(&'static str, String)> {
    let _ = text::MAX_TEXT_BYTES;
    vec![
        ("adjustments", adjustments()),
        ("effects", effect_table()),
        ("filters", filter_table()),
        ("text-presets", text_table()),
    ]
}

fn page() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/wiki/fx-crate.md")
}

fn splice(doc: &str, name: &str, body: &str) -> Option<String> {
    let begin = format!("<!-- BEGIN GENERATED:{name} -->\n");
    let end = format!("<!-- END GENERATED:{name} -->");
    let a = doc.find(&begin)? + begin.len();
    let b = a + doc[a..].find(&end)?;
    Some(format!("{}{}\n{}", &doc[..a], body.trim_end(), &doc[b..]))
}

#[test]
fn wiki_tables_match_the_registries() {
    let mut doc = std::fs::read_to_string(page()).expect("docs/wiki/fx-crate.md exists");
    let update = std::env::var_os("REFRAME_UPDATE_DOCS").is_some();
    for (name, body) in blocks() {
        let next =
            splice(&doc, name, &body).unwrap_or_else(|| panic!("missing GENERATED:{name} block"));
        if next != doc && !update {
            panic!("docs/wiki/fx-crate.md `{name}` table is stale; run with REFRAME_UPDATE_DOCS=1");
        }
        doc = next;
    }
    if update {
        std::fs::write(page(), doc).expect("write wiki page");
    }
}

#[test]
fn splice_replaces_only_the_block() {
    let doc = "a\n<!-- BEGIN GENERATED:x -->\nold\n<!-- END GENERATED:x -->\nz";
    assert_eq!(
        splice(doc, "x", "new\n").unwrap(),
        "a\n<!-- BEGIN GENERATED:x -->\nnew\n<!-- END GENERATED:x -->\nz"
    );
    assert!(splice(doc, "y", "n").is_none());
}
