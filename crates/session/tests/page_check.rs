//! The check looks over scenes in HTML as it does over graphics: one that is wrong for each mistake,
//! and the ones that come with reframe, which have none.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;

use reframe_media::CancelToken;
use reframe_session::audio_engine::silent_factory;
use reframe_session::check::{Code, Finding, Target};
use reframe_session::page::ready::READY;
use reframe_session::state::EditorState;

/// What is about the scene itself, and not about an edit that holds nothing else.
const OF_SCENES: [Code; 11] = [
    Code::TextCutOff,
    Code::TextOutsideSafeArea,
    Code::TextTooSmall,
    Code::TextTooBrief,
    Code::TextOverlap,
    Code::TextLowContrast,
    Code::LeavesPicture,
    Code::PartsCollide,
    Code::EndsElsewhere,
    Code::TooMuchAtOnce,
    Code::AlmostTogether,
];

fn found(add: impl FnOnce(&mut EditorState)) -> Vec<Finding> {
    let mut state = EditorState::with_audio(silent_factory());
    add(&mut state);
    let check = state.check(Target::default(), None).unwrap();
    let report = check.run(&CancelToken::new()).unwrap();
    let findings = report.findings.into_iter();
    findings
        .filter(|finding| OF_SCENES.contains(&finding.code))
        .collect()
}

fn codes(html: &str) -> BTreeSet<Code> {
    told(found(|state| {
        state.add_page(html, None, false, None, None).unwrap();
    }))
}

fn told(found: Vec<Finding>) -> BTreeSet<Code> {
    for finding in &found {
        println!(
            "{:?} {:?}: {}",
            finding.code,
            (finding.from, finding.to),
            finding.message
        );
        assert!(
            finding.nodes.is_empty(),
            "layers of a page are nothing to choose"
        );
        assert!(!finding.message.contains("(part"), "{}", finding.message);
    }
    found.into_iter().map(|finding| finding.code).collect()
}

/// A page of four seconds with these styles and this body.
fn page(styles: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta name="size" content="1000x1000"><style>
        @keyframes in {{ from {{ opacity: 0; transform: translateY(120px); }} to {{ opacity: 1; transform: none; }} }}
        @keyframes end {{ from {{ width: 1px; }} to {{ width: 2px; }} }}
        body {{ margin: 0; background: #101820; color: #ffffff; font: 60px/1.2 Inter; }}
        div {{ position: absolute; }}
        #clock {{ width: 1px; height: 1px; animation: end 4s linear both; }}
        {styles}</style></head><body><div id="clock"></div>{body}</body></html>"#
    )
}

#[test]
fn scenes_that_come_with_reframe_have_no_mistakes() {
    for ready in READY {
        println!("{}", ready.id);
        // Added as a person does it, who also gets the time to read it.
        let found = found(|state| {
            state.add_ready_page(ready.id, None).unwrap();
        });
        assert_eq!(told(found), BTreeSet::new(), "{}", ready.id);
    }
}

#[test]
fn a_scene_that_is_right_has_no_findings() {
    let good = page(
        "#a { left: 100px; top: 200px; animation: in 0.6s ease-out both; }
         #b { left: 100px; top: 400px; animation: in 0.6s ease-out 0.3s both; }",
        r#"<div id="a">Good morning</div><div id="b">Coffee is ready</div>"#,
    );
    assert_eq!(codes(&good), BTreeSet::new());
}

#[test]
fn every_mistake_is_found() {
    let cases: [(Code, String); 8] = [
        (
            Code::TextOverlap,
            page(
                "#a { left: 100px; top: 200px; } #b { left: 120px; top: 220px; }",
                r#"<div id="a">One over</div><div id="b">The other</div>"#,
            ),
        ),
        (
            Code::TextCutOff,
            page(
                "#a { left: 85%; top: 200px; white-space: nowrap; }",
                r#"<div id="a">This runs out of it</div>"#,
            ),
        ),
        (
            Code::TextCutOff,
            page(
                "#a { left: 100px; top: 200px; width: 200px; height: 80px; overflow: hidden; white-space: nowrap; }",
                r#"<div id="a">Too long for its box</div>"#,
            ),
        ),
        (
            Code::TextTooSmall,
            page(
                "#a { left: 100px; top: 200px; font-size: 9px; }",
                r#"<div id="a">Small print</div>"#,
            ),
        ),
        (
            Code::TextTooBrief,
            page(
                "#a { left: 100px; top: 200px; animation: in 0.3s linear 3.6s both; }",
                r#"<div id="a">It comes too late</div>"#,
            ),
        ),
        (
            Code::TextLowContrast,
            page(
                "#a { left: 100px; top: 200px; color: #18222c; }",
                r#"<div id="a">Dark on dark</div>"#,
            ),
        ),
        (
            Code::TooMuchAtOnce,
            page(
                "body { padding-top: 200px; } p { margin: 20px 100px; animation: in 0.6s ease-out both; }",
                "<p>One</p><p>Two</p><p>Three</p><p>Four</p><p>Five</p><p>Six</p><p>Seven</p>",
            ),
        ),
        (
            Code::TextOutsideSafeArea,
            page(
                "#a { left: 4px; top: 300px; }",
                r#"<div id="a">At the edge</div>"#,
            ),
        ),
    ];
    for (code, html) in cases {
        println!("{code:?}");
        assert_eq!(codes(&html), BTreeSet::from([code]));
    }
}
