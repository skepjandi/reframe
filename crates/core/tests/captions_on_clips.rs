#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Captions that belong to clips: what each edit of the timeline does to them. That every word is
//! shown exactly while it is heard, whatever the edits, is checked in `proptest_ops.rs`.

mod common;

use common::*;
use reframe_core::caption::{Cue, Word};
use reframe_core::op::Edge;
use reframe_core::project::{Id, Project, TrackKind};
use reframe_core::{OpError, Operation, Ticks};

/// "one two" at 1 s to 3 s and "three" at 5 s to 6 s of the source.
fn cues() -> Vec<Cue> {
    let word = |from: i64, to: i64, text: &str| Word {
        start: secs(from),
        end: secs(to),
        text: text.to_owned(),
    };
    let mut first = Cue::new(secs(1), secs(3), "One, two!");
    first.words = vec![word(1, 2, "One"), word(2, 3, "two")];
    vec![first, Cue::new(secs(5), secs(6), "three")]
}

/// The fixture with captions on its first clip (0 to 10 s) and the magnet on.
fn captioned() -> Fixture {
    let mut f = fixture();
    caption(&mut f.project, &[f.a], cues());
    f
}

fn caption(p: &mut Project, clips: &[Id], cues: Vec<Cue>) {
    let clips = clips.to_vec();
    ok(p, Operation::CaptionClips { clips, cues });
}

/// The shown captions as (start, end, text), times in tenths of a second.
fn shown(p: &Project) -> Vec<(i64, i64, String)> {
    let tenths = |t: Ticks| t.0 * 10 / SEC;
    let cues = p.placed_captions().cues;
    cues.into_iter()
        .map(|c| (tenths(c.start), tenths(c.end), c.text))
        .collect()
}

fn row(start: i64, end: i64, text: &str) -> (i64, i64, String) {
    (start, end, text.to_owned())
}

#[test]
fn deleting_an_earlier_clip_moves_the_captions_with_their_clip() {
    let mut f = fixture();
    caption(&mut f.project, &[f.b], cues());
    assert_eq!(
        shown(&f.project),
        [row(110, 130, "One, two!"), row(150, 160, "three")]
    );
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: f.a,
            ripple: true,
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(10, 30, "One, two!"), row(50, 60, "three")]
    );
}

#[test]
fn a_cut_leaves_each_half_its_words_and_a_trim_hides_them_only() {
    let mut f = captioned();
    let right = ok(
        &mut f.project,
        Operation::SplitClip {
            clip: f.a,
            at: secs(2),
        },
    )
    .created[0];
    assert_eq!(
        shown(&f.project),
        [
            row(10, 20, "One,"),
            row(20, 30, "two!"),
            row(50, 60, "three")
        ]
    );
    let trim = |delta| Operation::TrimClip {
        clip: right,
        edge: Edge::Tail,
        delta,
        ripple: false,
    };
    ok(&mut f.project, trim(secs(-6)));
    assert_eq!(
        shown(&f.project),
        [row(10, 20, "One,"), row(20, 30, "two!")]
    );
    ok(&mut f.project, trim(secs(6)));
    assert_eq!(
        shown(&f.project).len(),
        3,
        "the words were hidden, not lost"
    );
}

#[test]
fn captions_follow_speed_reverse_compounds_and_other_tracks() {
    let mut f = captioned();
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: f.a,
            rate: r(2, 1),
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(5, 15, "One, two!"), row(25, 30, "three")]
    );
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: true,
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(20, 25, "three"), row(35, 45, "One, two!")]
    );
    ok(
        &mut f.project,
        Operation::Reverse {
            clip: f.a,
            reverse: false,
        },
    );

    let compound = ok(
        &mut f.project,
        Operation::CreateCompound { clips: vec![f.a] },
    );
    assert_eq!(
        shown(&f.project),
        [row(5, 15, "One, two!"), row(25, 30, "three")]
    );
    let compound = *compound.created.last().unwrap();
    let compound = f
        .project
        .timeline
        .clip(compound)
        .map_or_else(|| f.project.timeline.main.clips[0].id, |clip| clip.id);
    ok(
        &mut f.project,
        Operation::SetSpeed {
            clip: compound,
            rate: r(1, 2),
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(10, 30, "One, two!"), row(50, 60, "three")]
    );
    let track = add_track(&mut f.project, TrackKind::Overlay);
    ok(
        &mut f.project,
        Operation::MoveClip {
            clip: compound,
            track,
            start: secs(30),
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(310, 330, "One, two!"), row(350, 360, "three")]
    );
}

#[test]
fn separated_sound_takes_the_captions_along_and_the_last_user_drops_them() {
    let mut f = captioned();
    ok(
        &mut f.project,
        Operation::ExtractAudio {
            clip: f.a,
            track: None,
        },
    );
    assert_eq!(shown(&f.project).len(), 2, "shown once, not twice");
    let copy = Operation::DuplicateClip {
        clip: f.a,
        track: None,
        start: None,
    };
    ok(&mut f.project, copy);
    let sound = f
        .project
        .timeline
        .audio
        .iter()
        .find_map(|t| t.clips.first())
        .unwrap()
        .id;
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: sound,
            ripple: false,
        },
    );
    assert!(
        f.project.captions.is_empty(),
        "nothing keeps unused captions"
    );
}

#[test]
fn a_translation_joins_and_an_edit_reaches_every_part_of_the_recording() {
    let mut f = captioned();
    let right = ok(
        &mut f.project,
        Operation::SplitClip {
            clip: f.a,
            at: secs(4),
        },
    )
    .created[0];
    let mut french = Cue::new(secs(5), secs(6), "trois");
    french.lane = 1;
    caption(&mut f.project, &[f.a, right], vec![french]);
    let texts = |p: &Project| shown(p).into_iter().map(|row| row.2).collect::<Vec<_>>();
    assert_eq!(texts(&f.project), ["One, two!", "three", "trois"]);
    assert_eq!(
        f.project.captions.sets.len(),
        1,
        "both halves share one set"
    );

    // Editing the stored cue: as many words keep their times, another number has none.
    let mut cue = f.project.captions.sets[0].cues[0].clone();
    cue.set_text("Uno due");
    assert_eq!(cue.words[1].text, "due");
    ok(&mut f.project, Operation::UpdateCue { cue: cue.clone() });
    assert_eq!(texts(&f.project)[0], "Uno due");
    cue.set_text("Hello");
    assert!(cue.words.is_empty());

    let id = cue.id;
    ok(
        &mut f.project,
        Operation::SplitCue {
            cue: id,
            at: secs(2),
        },
    );
    assert_eq!(texts(&f.project)[..2], ["Uno", "due"]);
    let second = f.project.captions.sets[0].cues[1].id;
    ok(&mut f.project, Operation::MergeCues { first: id, second });
    assert_eq!(texts(&f.project)[0], "Uno due");
}

#[test]
fn timeline_captions_can_be_attached_and_released() {
    let mut f = fixture();
    let cue = |from, to, text: &str| Operation::AddCue {
        cue: Cue::new(secs(from), secs(to), text),
    };
    let inside = ok(&mut f.project, cue(12, 14, "inside")).created[0];
    let outside = ok(&mut f.project, cue(40, 41, "outside")).created[0];
    let before = shown(&f.project);
    let attach = |cues| Operation::AttachCues { clip: f.b, cues };
    assert_eq!(
        fails(&mut f.project, attach(vec![outside])),
        OpError::Invalid("cue outside the clip")
    );
    assert_eq!(
        fails(&mut f.project, attach(vec![Id(999)])),
        OpError::MissingCue(Id(999))
    );
    ok(&mut f.project, attach(vec![inside]));
    assert_eq!(shown(&f.project), before, "attaching moves nothing");
    ok(
        &mut f.project,
        Operation::DeleteClip {
            clip: f.a,
            ripple: true,
        },
    );
    assert_eq!(
        shown(&f.project),
        [row(20, 40, "inside"), row(400, 410, "outside")]
    );
    ok(&mut f.project, Operation::ReleaseCaptions { clip: f.b });
    assert_eq!(f.project.captions.cues.len(), 2);
    assert!(f.project.captions.sets.is_empty());
    assert_eq!(
        shown(&f.project),
        [row(20, 40, "inside"), row(400, 410, "outside")]
    );
}

#[test]
fn bad_requests_and_files_are_refused() {
    let mut f = captioned();
    let other = import(
        &mut f.project,
        reframe_core::AssetKind::Video,
        "media/other.mp4",
    );
    let track = add_track(&mut f.project, TrackKind::Overlay);
    let other = add_media(&mut f.project, track, other, 0, 5);
    let caption = |clips| Operation::CaptionClips {
        clips,
        cues: cues(),
    };
    assert_eq!(
        fails(&mut f.project, caption(vec![f.a, other])),
        OpError::Invalid("clips")
    );
    assert_eq!(
        fails(&mut f.project, caption(vec![])),
        OpError::Invalid("clips")
    );
    let none = Operation::ReleaseCaptions { clip: other };
    assert_eq!(
        fails(&mut f.project, none),
        OpError::Invalid("clip without captions")
    );

    let good: serde_json::Value = serde_json::from_str(&f.project.to_json().unwrap()).unwrap();
    for (at, value) in [
        ("/timeline/main/clips/0/captions", serde_json::json!(9_999)),
        ("/captions/sets/0/cues/0/start", serde_json::json!(-1)),
        ("/captions/sets/0/id", serde_json::json!(1)),
    ] {
        let mut bad = good.clone();
        *bad.pointer_mut(at).unwrap() = value;
        assert!(Project::from_json(&bad.to_string()).is_err(), "{at}");
    }
}
