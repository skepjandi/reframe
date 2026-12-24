#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::collections::BTreeMap;

use common::*;
use reframe_core::caption::{CaptionStyle, Cue, Word};
use reframe_core::op::{Layout, MAX_BATCH, MAX_BATCH_DEPTH, Patch, TrackPatch};
use reframe_core::project::{Asset, AssetKind, Id, Project, ProjectError, TrackKind};
use reframe_core::template::{Slot, SlotFill, SlotKind, Template, TemplateError, apply_template};
use reframe_core::text::TextContent;
use reframe_core::{ClipKind, OpError, Operation, Ticks, apply};

// ---- compounds ----

#[test]
fn create_compound_on_main_and_ungroup_round_trip() {
    let mut f = fixture();
    let before = starts(&f.project, f.main);
    let applied = ok(
        &mut f.project,
        Operation::CreateCompound {
            clips: vec![f.a, f.b],
        },
    );
    let compound = *applied.created.last().unwrap();
    assert_eq!(starts(&f.project, f.main), vec![(0, 20)]);
    let c = clip(&f.project, compound);
    let ClipKind::Compound { timeline } = &c.kind else {
        panic!("not a compound")
    };
    assert_eq!(timeline.main.clips.len(), 2);
    assert!(!timeline.magnet);
    assert_eq!(f.project.clip_count(), 1, "nested clips are not top-level");
    ok(&mut f.project, Operation::Ungroup { clip: compound });
    assert_eq!(starts(&f.project, f.main), before);
}

#[test]
fn compound_on_an_overlay_track_keeps_gaps_and_offsets() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 2, 3);
    let y = add_media(&mut f.project, overlay, f.video, 8, 2);
    let applied = ok(
        &mut f.project,
        Operation::CreateCompound { clips: vec![y, x] },
    );
    let compound = clip(&f.project, *applied.created.last().unwrap());
    assert_eq!((compound.start, compound.duration), (secs(2), secs(8)));
    let ClipKind::Compound { timeline } = &compound.kind else {
        panic!()
    };
    let nested: Vec<_> = timeline.overlay[0]
        .clips
        .iter()
        .map(|c| (c.id, c.start))
        .collect();
    assert_eq!(nested, vec![(x, Ticks::ZERO), (y, secs(6))]);
    ok(&mut f.project, Operation::Ungroup { clip: compound.id });
    assert_eq!(starts(&f.project, overlay), vec![(2, 3), (8, 2)]);
}

#[test]
fn create_compound_errors() {
    let mut f = fixture();
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 2);
    let y = add_media(&mut f.project, overlay, f.video, 3, 2);
    let z = add_media(&mut f.project, overlay, f.video, 6, 2);
    assert_eq!(
        fails(&mut f.project, Operation::CreateCompound { clips: vec![] }),
        OpError::Invalid("clips")
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::CreateCompound { clips: vec![x, x] }
        ),
        OpError::Invalid("clips")
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::CreateCompound {
                clips: vec![x, f.a]
            }
        ),
        OpError::Invalid("clips")
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::CreateCompound {
                clips: vec![Id(9999)]
            }
        ),
        OpError::MissingClip(Id(9999))
    );
    assert!(
        matches!(fails(&mut f.project, Operation::CreateCompound { clips: vec![x, z] }), OpError::Overlap { other, .. } if other == y)
    );
    let audio = add_track(&mut f.project, TrackKind::Audio);
    let song = add_media(&mut f.project, audio, f.audio, 0, 2);
    assert_eq!(
        fails(
            &mut f.project,
            Operation::CreateCompound { clips: vec![song] }
        ),
        OpError::Invalid("track kind")
    );
}

#[test]
fn ungroup_errors_and_nested_tracks() {
    let mut f = fixture();
    assert_eq!(
        fails(&mut f.project, Operation::Ungroup { clip: f.a }),
        OpError::Invalid("clip kind")
    );
    let overlay = add_track(&mut f.project, TrackKind::Overlay);
    let x = add_media(&mut f.project, overlay, f.video, 0, 4);
    let c = *ok(&mut f.project, Operation::CreateCompound { clips: vec![x] })
        .created
        .last()
        .unwrap();
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: c,
            rate: r(2, 1),
        },
    );
    assert_eq!(
        fails(&mut f.project, Operation::Ungroup { clip: c }),
        OpError::Invalid("compound speed")
    );
}

#[test]
fn compounds_cannot_nest_forever() {
    let mut f = fixture();
    let mut current = vec![f.a];
    for _ in 0..4 {
        let id = *ok(
            &mut f.project,
            Operation::CreateCompound {
                clips: current.clone(),
            },
        )
        .created
        .last()
        .unwrap();
        current = vec![id];
    }
    assert!(matches!(
        fails(&mut f.project, Operation::CreateCompound { clips: current }),
        OpError::Project(ProjectError::NestingTooDeep)
    ));
}

// ---- captions ----

fn cue(start: i64, end: i64, text: &str) -> Cue {
    Cue::new(secs(start), secs(end), text)
}

fn cue_ids(p: &Project) -> Vec<Id> {
    p.captions.cues.iter().map(|c| c.id).collect()
}

#[test]
fn caption_cues_add_update_remove_sorted() {
    let mut f = fixture();
    let late = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(5, 6, "late"),
        },
    )
    .created[0];
    let early = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(1, 2, "early"),
        },
    )
    .created[0];
    assert_eq!(cue_ids(&f.project), vec![early, late]);
    let mut changed = cue(8, 9, "moved");
    changed.id = early;
    ok(&mut f.project, Operation::UpdateCue { cue: changed });
    assert_eq!(cue_ids(&f.project), vec![late, early]);
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::AddCue {
                cue: cue(3, 3, "empty")
            }
        ),
        OpError::Project(_)
    ));
    assert!(matches!(
        fails(&mut f.project, Operation::AddCue { cue: cue(1, 2, "") }),
        OpError::Project(_)
    ));
    let mut ghost = cue(1, 2, "x");
    ghost.id = Id(9999);
    assert_eq!(
        fails(&mut f.project, Operation::UpdateCue { cue: ghost }),
        OpError::MissingCue(Id(9999))
    );
    ok(&mut f.project, Operation::RemoveCue { cue: late });
    assert_eq!(
        fails(&mut f.project, Operation::RemoveCue { cue: late }),
        OpError::MissingCue(late)
    );
}

#[test]
fn import_captions_replace_or_append() {
    let mut f = fixture();
    let first = ok(
        &mut f.project,
        Operation::ImportCaptions {
            cues: vec![cue(0, 1, "a"), cue(2, 3, "b")],
            replace: false,
        },
    );
    assert_eq!(first.created.len(), 2);
    ok(
        &mut f.project,
        Operation::ImportCaptions {
            cues: vec![cue(1, 2, "c")],
            replace: false,
        },
    );
    assert_eq!(
        f.project
            .captions
            .cues
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "c", "b"]
    );
    ok(
        &mut f.project,
        Operation::ImportCaptions {
            cues: vec![cue(0, 1, "only")],
            replace: true,
        },
    );
    assert_eq!(f.project.captions.cues.len(), 1);
    ok(
        &mut f.project,
        Operation::ImportCaptions {
            cues: vec![],
            replace: true,
        },
    );
    assert!(f.project.captions.is_empty());
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::ImportCaptions {
                cues: vec![cue(0, 1, "ok"), cue(2, 1, "bad")],
                replace: false
            }
        ),
        OpError::Project(_)
    ));
}

#[test]
fn split_and_merge_cues() {
    let mut f = fixture();
    let id = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(0, 4, "one two three four"),
        },
    )
    .created[0];
    let applied = ok(
        &mut f.project,
        Operation::SplitCue {
            cue: id,
            at: secs(1),
        },
    );
    let second = applied.created[0];
    let texts: Vec<_> = f
        .project
        .captions
        .cues
        .iter()
        .map(|c| (c.text.clone(), c.start, c.end))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("one".into(), secs(0), secs(1)),
            ("two three four".into(), secs(1), secs(4))
        ]
    );
    ok(&mut f.project, Operation::MergeCues { first: id, second });
    assert_eq!(f.project.captions.cues.len(), 1);
    assert_eq!(f.project.captions.cues[0].text, "one two three four");
    assert_eq!(
        (
            f.project.captions.cues[0].start,
            f.project.captions.cues[0].end
        ),
        (secs(0), secs(4))
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::MergeCues {
                first: id,
                second: id
            }
        ),
        OpError::Invalid("cue merge")
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::MergeCues {
                first: id,
                second: Id(9999)
            }
        ),
        OpError::MissingCue(Id(9999))
    );
    for at in [0, 4, 9] {
        assert_eq!(
            fails(
                &mut f.project,
                Operation::SplitCue {
                    cue: id,
                    at: secs(at)
                }
            ),
            OpError::Invalid("split point")
        );
    }
    let single = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(10, 12, "solo"),
        },
    )
    .created[0];
    assert_eq!(
        fails(
            &mut f.project,
            Operation::SplitCue {
                cue: single,
                at: secs(11)
            }
        ),
        OpError::Invalid("cue split")
    );
    assert_eq!(
        fails(
            &mut f.project,
            Operation::SplitCue {
                cue: Id(9999),
                at: secs(11)
            }
        ),
        OpError::MissingCue(Id(9999))
    );
}

#[test]
fn split_and_merge_cues_with_word_timings() {
    let mut f = fixture();
    let mut c = cue(0, 4, "alpha beta gamma");
    c.words = vec![
        Word {
            start: secs(0),
            end: secs(1),
            text: "alpha".into(),
        },
        Word {
            start: secs(1),
            end: secs(3),
            text: "beta".into(),
        },
        Word {
            start: secs(3),
            end: secs(4),
            text: "gamma".into(),
        },
    ];
    let id = ok(&mut f.project, Operation::AddCue { cue: c }).created[0];
    let second = ok(
        &mut f.project,
        Operation::SplitCue {
            cue: id,
            at: secs(2),
        },
    )
    .created[0];
    let left = f.project.captions.cues[0].clone();
    let right = f.project.captions.cues[1].clone();
    assert_eq!(left.text, "alpha beta");
    assert_eq!(left.words[1].end, secs(2), "a straddling word is clamped");
    assert_eq!(right.text, "gamma");
    assert_eq!(right.id, second);
    ok(&mut f.project, Operation::MergeCues { first: id, second });
    assert_eq!(f.project.captions.cues[0].words.len(), 3);
    // Words all on one side cannot be split.
    assert_eq!(
        fails(
            &mut f.project,
            Operation::SplitCue {
                cue: id,
                at: Ticks(3 * SEC + 1)
            }
        ),
        OpError::Invalid("cue split")
    );
    // Merging a cue without words drops word timings.
    let plain = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(5, 6, "plain"),
        },
    )
    .created[0];
    ok(
        &mut f.project,
        Operation::MergeCues {
            first: plain,
            second: id,
        },
    );
    let merged = f
        .project
        .captions
        .cues
        .iter()
        .find(|c| c.id == plain)
        .unwrap();
    assert!(merged.words.is_empty());
    assert_eq!((merged.start, merged.end), (secs(0), secs(6)));
    assert_eq!(merged.text, "alpha beta gamma plain");
}

#[test]
fn style_cues() {
    let mut f = fixture();
    let a = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(0, 1, "a"),
        },
    )
    .created[0];
    let b = ok(
        &mut f.project,
        Operation::AddCue {
            cue: cue(1, 2, "b"),
        },
    )
    .created[0];
    let style = CaptionStyle {
        size: 80.0,
        bold: true,
        ..CaptionStyle::default()
    };
    ok(
        &mut f.project,
        Operation::StyleCues {
            cues: vec![a, b],
            style: Some(style.clone()),
        },
    );
    assert!(
        f.project
            .captions
            .cues
            .iter()
            .all(|c| c.style.as_ref() == Some(&style))
    );
    assert!(matches!(
        fails(
            &mut f.project,
            Operation::StyleCues {
                cues: vec![a],
                style: Some(CaptionStyle {
                    size: 0.0,
                    ..CaptionStyle::default()
                })
            }
        ),
        OpError::Project(_)
    ));
    assert_eq!(
        fails(
            &mut f.project,
            Operation::StyleCues {
                cues: vec![a, Id(9999)],
                style: None
            }
        ),
        OpError::MissingCue(Id(9999))
    );
    ok(
        &mut f.project,
        Operation::StyleCues {
            cues: vec![a],
            style: None,
        },
    );
    assert!(
        f.project
            .captions
            .cues
            .iter()
            .find(|c| c.id == a)
            .unwrap()
            .style
            .is_none()
    );
}

// ---- batch and restore ----

#[test]
fn batch_is_atomic_and_one_step() {
    let mut f = fixture();
    let before = f.project.to_json().unwrap();
    let ops = vec![
        Operation::SetOpacity {
            clip: f.a,
            opacity: 0.5,
        },
        Operation::SplitClip {
            clip: f.a,
            at: secs(5),
        },
        Operation::DeleteClip {
            clip: f.b,
            ripple: false,
        },
    ];
    let applied = ok(&mut f.project, Operation::Batch { ops });
    assert_eq!(f.project.clip_count(), 2);
    assert_eq!(applied.created.len(), 1);
    ok(&mut f.project, applied.inverse);
    assert_eq!(f.project.to_json().unwrap(), before);

    let failing = Operation::Batch {
        ops: vec![
            Operation::SetOpacity {
                clip: f.a,
                opacity: 0.5,
            },
            Operation::SetOpacity {
                clip: Id(9999),
                opacity: 0.5,
            },
        ],
    };
    assert_eq!(
        fails(&mut f.project, failing),
        OpError::MissingClip(Id(9999))
    );
    ok(&mut f.project, Operation::Batch { ops: vec![] });
}

#[test]
fn a_batch_can_use_ids_its_earlier_steps_created() {
    let mut f = fixture();
    let next = f.project.next_id();
    let applied = ok(
        &mut f.project,
        Operation::Batch {
            ops: vec![
                Operation::AddTrack {
                    kind: TrackKind::Overlay,
                    index: None,
                },
                Operation::AddText {
                    track: Id(next),
                    content: TextContent::new("hi"),
                    start: Ticks::ZERO,
                    duration: secs(2),
                },
            ],
        },
    );
    assert_eq!(applied.created, vec![Id(next), Id(next + 1)]);
    assert_eq!(f.project.clip(Id(next + 1)).unwrap().start, Ticks::ZERO);
}

#[test]
fn batch_limits() {
    let mut f = fixture();
    let op = Operation::RenameProject { name: "x".into() };
    let too_many = Operation::Batch {
        ops: vec![op.clone(); MAX_BATCH + 1],
    };
    assert_eq!(fails(&mut f.project, too_many), OpError::BatchTooLarge);
    let mut nested = op;
    for _ in 0..=MAX_BATCH_DEPTH {
        nested = Operation::Batch { ops: vec![nested] };
    }
    assert_eq!(fails(&mut f.project, nested), OpError::BatchTooLarge);
}

#[test]
fn restore_patches_are_validated() {
    let mut f = fixture();
    let main = f.main;
    let bogus_track = |track: Option<reframe_core::project::Track>,
                       layout: Option<Layout>,
                       next| Operation::Restore {
        patch: Box::new(Patch {
            name: None,
            canvas: None,
            assets: None,
            markers: None,
            pins: None,
            captions: None,
            groups: None,
            teleprompter: None,
            brief: None,
            brand: None,
            magnet: None,
            layout,
            tracks: vec![TrackPatch { id: Id(555), track }],
            next_id: next,
        }),
    };
    assert_eq!(
        fails(&mut f.project, bogus_track(None, None, 0)),
        OpError::BadPatch
    );
    // Layout naming a track nobody holds.
    let missing = Layout {
        overlay: vec![Id(555)],
        audio: vec![],
    };
    assert_eq!(
        fails(&mut f.project, bogus_track(None, Some(missing), 100)),
        OpError::BadPatch
    );
    // A track present in the project but missing from the layout.
    let extra = ok(
        &mut f.project,
        Operation::AddTrack {
            kind: TrackKind::Overlay,
            index: None,
        },
    )
    .created[0];
    let layout = Layout {
        overlay: vec![],
        audio: vec![],
    };
    assert_eq!(
        fails(&mut f.project, bogus_track(None, Some(layout), 100)),
        OpError::BadPatch
    );
    let _ = extra;
    // Removing the main track is not possible.
    let removes_main = Operation::Restore {
        patch: Box::new(Patch {
            name: None,
            canvas: None,
            assets: None,
            markers: None,
            pins: None,
            captions: None,
            groups: None,
            teleprompter: None,
            brief: None,
            brand: None,
            magnet: None,
            layout: None,
            tracks: vec![TrackPatch {
                id: main,
                track: None,
            }],
            next_id: 100,
        }),
    };
    assert_eq!(fails(&mut f.project, removes_main), OpError::BadPatch);
    // A patch producing an invalid project is refused.
    let invalid = Operation::Restore {
        patch: Box::new(Patch {
            name: Some(String::new()),
            canvas: None,
            assets: None,
            markers: None,
            pins: None,
            captions: None,
            groups: None,
            teleprompter: None,
            brief: None,
            brand: None,
            magnet: None,
            layout: None,
            tracks: vec![],
            next_id: 100,
        }),
    };
    assert!(matches!(
        fails(&mut f.project, invalid),
        OpError::Project(ProjectError::BadName)
    ));
}

#[test]
fn operations_round_trip_through_json() {
    let mut f = fixture();
    let ops = vec![
        Operation::SetOpacity {
            clip: f.a,
            opacity: 0.25,
        },
        Operation::SplitClip {
            clip: f.a,
            at: secs(3),
        },
        Operation::SetSpeed {
            clip: f.b,
            rate: r(3, 2),
        },
        Operation::AddMarker {
            time: secs(1),
            label: "x".into(),
            color: reframe_core::Rgba::WHITE,
            follow: false,
        },
    ];
    for op in ops {
        let json = serde_json::to_string(&op).unwrap();
        let back: Operation = serde_json::from_str(&json).unwrap();
        assert_eq!(back, op);
        assert_eq!(
            op.name(),
            serde_json::to_value(&op).unwrap()["op"].as_str().unwrap()
        );
        ok(&mut f.project, back);
    }
    let applied = ok(
        &mut f.project,
        Operation::SetOpacity {
            clip: f.b,
            opacity: 0.1,
        },
    );
    let json = serde_json::to_string(&applied.inverse).unwrap();
    assert_eq!(
        serde_json::from_str::<Operation>(&json).unwrap(),
        applied.inverse
    );
    assert!(
        serde_json::from_str::<Operation>(r#"{"op":"set_opacity","clip":1,"opacity":1,"extra":1}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<Operation>(r#"{"op":"no_such_op"}"#).is_err());
    assert!(serde_json::from_str::<Operation>(r#"{"clip":1}"#).is_err());
}

// ---- templates ----

fn template() -> (Template, Id, Id) {
    let mut p = Project::untitled();
    let bg = p.alloc_id();
    p.assets.push(Asset::new(
        bg,
        AssetKind::Image,
        "media/template_bg.png".into(),
    ));
    let main = p.timeline.main.id;
    let c1 = p.alloc_id();
    p.timeline.main.clips.push(reframe_core::Clip::media(
        c1,
        bg,
        Ticks::ZERO,
        secs(3),
        Ticks::ZERO,
    ));
    let overlay_id = p.alloc_id();
    let text_id = p.alloc_id();
    p.timeline.overlay.push(reframe_core::project::Track {
        id: overlay_id,
        clips: vec![reframe_core::Clip::new(
            text_id,
            ClipKind::Text(Box::new(TextContent::new("Title"))),
            Ticks::ZERO,
            secs(2),
            Ticks::ZERO,
        )],
        ..reframe_core::project::Track::new(overlay_id)
    });
    let mid = p.alloc_id();
    p.markers.push(reframe_core::project::Marker {
        id: mid,
        time: secs(1),
        label: "beat".into(),
        color: reframe_core::Rgba::GREEN,
        follow: false,
    });
    let cid = p.alloc_id();
    p.captions.cues.push(cue(0, 1, "hello"));
    p.captions.cues[0].id = cid;
    p.validate().unwrap();
    let _ = main;
    let t = Template {
        name: "Intro".into(),
        project: p,
        slots: vec![
            Slot {
                name: "hero".into(),
                clip: c1,
                kind: SlotKind::Media,
            },
            Slot {
                name: "title".into(),
                clip: text_id,
                kind: SlotKind::Text,
            },
        ],
    };
    t.validate().unwrap();
    (t, c1, text_id)
}

#[test]
fn applying_a_template_replaces_the_timeline_with_fresh_ids() {
    let mut f = fixture();
    let (t, _, _) = template();
    let op = apply_template(&f.project, &t, BTreeMap::new()).unwrap();
    let applied = ok(&mut f.project, op);
    assert_eq!(
        f.project.timeline.main.id, f.main,
        "the main track id is stable"
    );
    assert_eq!(f.project.clip_count(), 2);
    assert_eq!(f.project.canvas, t.project.canvas);
    assert_eq!(f.project.markers.len(), 1);
    assert_eq!(f.project.captions.cues.len(), 1);
    assert!(
        f.project
            .assets
            .iter()
            .any(|a| a.path == "media/template_bg.png")
    );
    assert!(
        f.project.assets.iter().any(|a| a.path == "media/a.mp4"),
        "the project's own assets stay"
    );
    assert!(f.project.clip(f.a).is_none());
    f.project.validate().unwrap();
    assert_eq!(
        applied.created.len() as u64,
        f.project.next_id() - fixture().project.next_id()
    );
    // Undo restores everything.
    let before_apply = fixture().project.to_json().unwrap();
    ok(&mut f.project, applied.inverse);
    assert_eq!(f.project.to_json().unwrap(), before_apply);
}

#[test]
fn template_slots_take_media_and_text() {
    let mut f = fixture();
    let (t, _, _) = template();
    let fills: BTreeMap<_, _> = [
        ("hero".to_owned(), SlotFill::Asset { asset: f.video2 }),
        (
            "title".to_owned(),
            SlotFill::Text {
                text: "My trip".into(),
            },
        ),
    ]
    .into();
    let op = apply_template(&f.project, &t, fills).unwrap();
    ok(&mut f.project, op);
    let hero = &f.project.timeline.main.clips[0];
    assert_eq!(hero.asset(), Some(f.video2));
    let ClipKind::Text(text) = &f.project.timeline.overlay[0].clips[0].kind else {
        panic!()
    };
    assert_eq!(text.text, "My trip");
}

#[test]
fn template_fill_errors() {
    let f = fixture();
    let (t, _, _) = template();
    let try_fill = |name: &str, fill: SlotFill| {
        apply_template(&f.project, &t, [(name.to_owned(), fill)].into()).unwrap_err()
    };
    assert!(matches!(
        try_fill("nope", SlotFill::Text { text: "x".into() }),
        OpError::Template(TemplateError::UnknownSlot(_))
    ));
    assert!(matches!(
        try_fill("hero", SlotFill::Text { text: "x".into() }),
        OpError::Template(TemplateError::WrongFill(_))
    ));
    assert!(matches!(
        try_fill("title", SlotFill::Asset { asset: f.video }),
        OpError::Template(TemplateError::WrongFill(_))
    ));
    assert!(matches!(
        try_fill("hero", SlotFill::Asset { asset: Id(9999) }),
        OpError::Template(TemplateError::BadFillAsset { .. })
    ));
    assert!(matches!(
        try_fill("hero", SlotFill::Asset { asset: f.audio }),
        OpError::Template(TemplateError::BadFillAsset { .. })
    ));
    assert!(matches!(
        try_fill(
            "title",
            SlotFill::Text {
                text: "x".repeat(10_001)
            }
        ),
        OpError::Template(TemplateError::FillTooLong(_))
    ));
}

#[test]
fn template_validation() {
    let (mut t, c1, text) = template();
    t.slots.push(Slot {
        name: "hero".into(),
        clip: c1,
        kind: SlotKind::Media,
    });
    assert!(matches!(t.validate(), Err(TemplateError::BadSlotName(_))));
    t.slots.pop();
    t.slots[0].name = String::new();
    assert!(matches!(t.validate(), Err(TemplateError::BadSlotName(_))));
    t.slots[0].name = "x".repeat(65);
    assert!(matches!(t.validate(), Err(TemplateError::BadSlotName(_))));
    t.slots[0].name = "hero".into();
    t.slots[1].clip = c1;
    assert!(matches!(t.validate(), Err(TemplateError::BadSlotClip(_))));
    t.slots[1].clip = Id(9999);
    assert!(matches!(t.validate(), Err(TemplateError::BadSlotClip(_))));
    t.slots[1].clip = text;
    t.slots = (0..257)
        .map(|i| Slot {
            name: format!("s{i}"),
            clip: text,
            kind: SlotKind::Text,
        })
        .collect();
    assert_eq!(t.validate(), Err(TemplateError::TooManySlots));
    t.slots.clear();
    t.project.name = String::new();
    assert!(matches!(t.validate(), Err(TemplateError::Project(_))));
    let mut f = fixture();
    assert!(matches!(
        apply(
            &mut f.project,
            Operation::ApplyTemplate {
                template: Box::new(t),
                fills: BTreeMap::new()
            }
        ),
        Err(OpError::Template(_))
    ));
}

#[test]
fn template_with_extracted_audio_and_lut_remaps_references() {
    let mut p = Project::untitled();
    let v = p.alloc_id();
    let lut = p.alloc_id();
    p.assets
        .push(Asset::new(v, AssetKind::Video, "media/v.mp4".into()));
    p.assets
        .push(Asset::new(lut, AssetKind::Lut, "media/l.cube".into()));
    let c = p.alloc_id();
    let mut video = reframe_core::Clip::media(c, v, Ticks::ZERO, secs(2), Ticks::ZERO);
    video.lut = Some(lut);
    p.timeline.main.clips.push(video);
    let at = p.alloc_id();
    let aid = p.alloc_id();
    let mut audio = reframe_core::Clip::media(aid, v, Ticks::ZERO, secs(2), Ticks::ZERO);
    audio.audio.extracted_from = Some(c);
    p.timeline.audio.push(reframe_core::project::Track {
        id: at,
        clips: vec![audio],
        ..reframe_core::project::Track::new(at)
    });
    p.validate().unwrap();
    let t = Template {
        name: "T".into(),
        project: p,
        slots: vec![],
    };
    let mut target = fixture().project;
    ok(
        &mut target,
        Operation::ApplyTemplate {
            template: Box::new(t),
            fills: BTreeMap::new(),
        },
    );
    let video = &target.timeline.main.clips[0];
    let audio = &target.timeline.audio[0].clips[0];
    assert_eq!(audio.audio.extracted_from, Some(video.id));
    assert!(target.asset(video.lut.unwrap()).is_some());
    target.validate().unwrap();
}
