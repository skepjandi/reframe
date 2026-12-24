#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Linked clips, groups and followers: what each edit does to the others. That linked clips stay in
//! sync through any sequence of edits is checked in `proptest_ops.rs`.

mod common;

use common::*;
use reframe_core::op::{Edge, TrackSwitch};
use reframe_core::pin::{Area, Pin};
use reframe_core::project::{Id, Project, TrackKind};
use reframe_core::text::TextContent;
use reframe_core::{ClipKind, OpError, Operation, Rgba, Ticks};

/// The fixture (pictures 0 to 10 s and 10 to 20 s) with the sound of both separated.
fn separated() -> (Fixture, Id, Id) {
    let mut f = fixture();
    let mut extract = |clip| {
        let extract = Operation::ExtractAudio { clip, track: None };
        let made = ok(&mut f.project, extract).created;
        let is_clip = |id: &&Id| f.project.clip(**id).is_some();
        *made.iter().find(is_clip).unwrap()
    };
    let (a, b) = (extract(f.a), extract(f.b));
    (f, a, b)
}

/// Start and duration of a clip in seconds.
fn span(p: &Project, id: Id) -> (i64, i64) {
    let clip = clip(p, id);
    (clip.start.0 / SEC, clip.duration.0 / SEC)
}

fn alone(op: Operation) -> Operation {
    Operation::Alone { ops: vec![op] }
}

fn trim(clip: Id, edge: Edge, by: i64) -> Operation {
    Operation::TrimClip {
        clip,
        edge,
        delta: secs(by),
        ripple: false,
    }
}

fn delete(clip: Id) -> Operation {
    let ripple = false;
    Operation::DeleteClip { clip, ripple }
}

#[test]
fn inserting_trimming_and_deleting_keep_separated_sound_with_its_picture() {
    let (mut f, sound_a, sound_b) = separated();
    let p = &mut f.project;
    let (main, video) = (f.main, f.video);
    add_media(p, main, video, 0, 3);
    assert_eq!((span(p, sound_a), span(p, sound_b)), ((3, 10), (13, 10)));
    // Either one can be trimmed.
    ok(p, trim(f.a, Edge::Tail, -4));
    ok(p, trim(sound_a, Edge::Head, 2));
    assert_eq!((span(p, f.a), span(p, sound_a)), ((3, 4), (3, 4)));
    assert_eq!(clip(p, f.a).trim_in, clip(p, sound_a).trim_in);
    assert_eq!((span(p, f.b), span(p, sound_b)), ((7, 10), (7, 10)));
    ok(p, delete(sound_a));
    assert!(p.clip(f.a).is_none(), "the picture goes with its sound");
    assert_eq!((span(p, f.b), span(p, sound_b)), ((3, 10), (3, 10)));
}

#[test]
fn a_split_gives_each_half_its_own_partner() {
    let (mut f, sound, _) = separated();
    let p = &mut f.project;
    let at = secs(4);
    let right = ok(p, Operation::SplitClip { clip: sound, at }).created[0];
    let picture = p.linked_with(right);
    assert_eq!(picture.len(), 1);
    assert_eq!((span(p, right), span(p, picture[0])), ((4, 6), (4, 6)));
    assert_eq!(p.linked_with(sound), [f.a]);
    // Slowing one half down moves the other pair, sound and picture alike.
    let rate = r(1, 2);
    ok(p, Operation::SetSpeed { clip: f.a, rate });
    assert_eq!((span(p, f.a), span(p, sound)), ((0, 8), (0, 8)));
    assert_eq!((span(p, right), span(p, picture[0])), ((8, 6), (8, 6)));
}

#[test]
fn a_frozen_frame_opens_the_same_gap_in_the_sound() {
    let (mut f, sound, next) = separated();
    let p = &mut f.project;
    let (clip, at, duration) = (f.a, secs(4), secs(2));
    ok(p, Operation::Freeze { clip, at, duration });
    let track = p.timeline.audio[0].id;
    assert_eq!(starts(p, track), [(0, 4), (6, 6), (12, 10)]);
    assert_eq!(p.linked_with(sound), [f.a]);
    assert_eq!(span(p, next), (12, 10));
}

#[test]
fn sound_can_lead_or_trail_its_picture() {
    let (mut f, sound_a, sound_b) = separated();
    let p = &mut f.project;
    // The picture alone starts two seconds later: its sound is heard before it (a J cut).
    let other = add_track(p, TrackKind::Audio);
    let (clip, track, start) = (sound_b, other, secs(10));
    ok(p, Operation::MoveClip { clip, track, start });
    ok(p, alone(trim(f.b, Edge::Head, 2)));
    assert_eq!((span(p, f.b), span(p, sound_b)), ((10, 8), (8, 10)));
    assert_eq!(p.out_of_sync(sound_b), None);
    // Edges that do not lie together are trimmed one by one, and nothing drifts.
    ok(p, trim(f.a, Edge::Head, 3));
    assert_eq!((span(p, f.a), span(p, sound_a)), ((0, 7), (0, 7)));
    assert_eq!((span(p, f.b), span(p, sound_b)), ((7, 8), (5, 10)));
    // At the very start there is no room for a lead: what would begin before zero is cut.
    ok(p, alone(trim(f.a, Edge::Head, 1)));
    assert_eq!((span(p, f.a), span(p, sound_a)), ((0, 6), (0, 6)));
}

#[test]
fn a_speed_curve_needs_linked_clips_that_play_the_same_part() {
    use reframe_core::speed::{SpeedCurve, SpeedPoint};
    let (mut f, _, sound) = separated();
    let p = &mut f.project;
    let ramp = |clip| Operation::SetSpeedCurve {
        clip,
        curve: Some(SpeedCurve {
            points: vec![
                SpeedPoint::new(Ticks::ZERO, r(1, 1)),
                SpeedPoint::new(secs(4), r(2, 1)),
            ],
        }),
    };
    let mut same = p.clone();
    ok(&mut same, ramp(f.b));
    assert_eq!(span(&same, sound), span(&same, f.b));
    assert_eq!(same.out_of_sync(sound), None);

    // Both are eight seconds long, but the sound begins two seconds before its picture.
    ok(p, alone(trim(sound, Edge::Tail, -2)));
    ok(p, alone(trim(f.b, Edge::Head, 2)));
    assert_eq!((span(p, f.b).1, span(p, sound).1), (8, 8));
    assert_eq!(p.out_of_sync(sound), None);
    for clip in [f.b, sound] {
        let error = fails(p, ramp(clip));
        assert!(matches!(error, OpError::Invalid(_)), "{error}");
    }
}

#[test]
fn moving_one_clip_alone_puts_it_out_of_sync_until_it_is_synced() {
    let (mut f, sound, _) = separated();
    let p = &mut f.project;
    let track = add_track(p, TrackKind::Audio);
    let start = Ticks(SEC / 5);
    let shift = Operation::MoveClip {
        clip: sound,
        track,
        start,
    };
    let error = fails(p, shift.clone());
    assert_eq!(
        error,
        OpError::HeldByMain(f.a),
        "the magnet holds the picture"
    );
    ok(p, alone(shift));
    assert_eq!(p.out_of_sync(sound), Some(start));
    assert_eq!(p.out_of_sync(f.a), None, "the picture is the reference");
    // The distance stays through other edits.
    let (main, video) = (f.main, f.video);
    add_media(p, main, video, 0, 3);
    assert_eq!(p.out_of_sync(sound), Some(start));
    ok(p, Operation::SyncLink { clip: f.a });
    assert_eq!(p.out_of_sync(sound), None);
    assert_eq!(clip(p, sound).start, clip(p, f.a).start);
}

#[test]
fn a_locked_partner_refuses_the_edit() {
    let (mut f, _, _) = separated();
    let p = &mut f.project;
    let track = p.timeline.audio[0].id;
    let (switch, on) = (TrackSwitch::Locked, true);
    ok(p, Operation::SetTrackSwitch { track, switch, on });
    for op in [
        trim(f.a, Edge::Tail, -1),
        delete(f.a),
        // The second picture would move, and its sound cannot.
        alone(trim(f.a, Edge::Tail, -1)),
    ] {
        assert_eq!(fails(p, op), OpError::TrackLocked(track));
    }
    ok(p, alone(trim(f.b, Edge::Tail, -1)));
}

#[test]
fn without_the_magnet_either_clip_moves_both() {
    let (mut f, sound, _) = separated();
    let p = &mut f.project;
    ok(p, Operation::SetMagnet { on: false });
    let track = p.timeline.audio[0].id;
    let start = secs(25);
    let clip = sound;
    ok(p, Operation::MoveClip { clip, track, start });
    assert_eq!((span(p, f.a), span(p, sound)), ((25, 10), (25, 10)));
    // There is something in the way of the picture.
    let start = secs(12);
    let error = fails(p, Operation::MoveClip { clip, track, start });
    assert!(matches!(error, OpError::Overlap { .. }), "{error}");
}

#[test]
fn a_copy_takes_its_sound_along_with_a_link_of_its_own() {
    let (mut f, sound, next) = separated();
    let p = &mut f.project;
    let copy = Operation::DuplicateClip {
        clip: f.a,
        track: None,
        start: None,
    };
    let copy = ok(p, copy).created[0];
    let copied = p.linked_with(copy);
    assert_eq!((copied.len(), span(p, copied[0])), (1, (10, 10)));
    assert_eq!(p.linked_with(f.a), [sound]);
    assert_eq!(span(p, next), (20, 10));
    // Copying the sound copies the pair as well.
    let copy = Operation::DuplicateClip {
        clip: sound,
        track: None,
        start: None,
    };
    ok(p, copy);
    let main = p.timeline.main.id;
    assert_eq!(starts(p, main), [(0, 10), (10, 10), (20, 10), (30, 10)]);
    assert_eq!(span(p, next), (30, 10));
}

#[test]
fn a_compound_takes_the_place_of_its_clip_in_the_link() {
    let (mut f, _, sound) = separated();
    let p = &mut f.project;
    ok(p, trim(f.b, Edge::Head, 1));
    let clips = vec![f.a, f.b];
    ok(p, Operation::CreateCompound { clips });
    let compound = p.timeline.main.clips[0].id;
    assert_eq!(p.linked_with(compound).len(), 1, "one clip has one link");
    let (main, video) = (f.main, f.video);
    add_media(p, main, video, 0, 3);
    assert_eq!(p.out_of_sync(p.linked_with(compound)[0]), None);
    ok(p, Operation::Ungroup { clip: compound });
    let linked = p.linked_with(f.a);
    assert_eq!(linked.len(), 1);
    assert_eq!(span(p, linked[0]), span(p, f.a));
    assert!(p.clip(sound).is_some());
}

#[test]
fn links_are_checked() {
    let (mut f, sound, _) = separated();
    let p = &mut f.project;
    let link = |clips: Vec<Id>| Operation::LinkClips { clips };
    let far = Err(OpError::CannotLink(f.b));
    assert_eq!(Err::<(), _>(fails(p, link(vec![f.a, f.b]))), far);
    assert!(matches!(fails(p, link(vec![f.a])), OpError::Invalid(_)));
    assert!(matches!(
        fails(p, link(vec![f.a, f.a])),
        OpError::Invalid(_)
    ));
    fails(p, link(vec![f.a, Id(999)]));
    let clips = vec![sound];
    ok(p, Operation::UnlinkClips { clips });
    assert_eq!(clip(p, f.a).link, None, "a link needs two clips");
    // Another recording is linked as it lies now.
    let (track, song) = (add_track(p, TrackKind::Audio), f.audio);
    let song = add_media(p, track, song, 2, 5);
    ok(p, link(vec![f.a, song]));
    assert_eq!(p.out_of_sync(song), None);
    ok(p, trim(f.a, Edge::Head, 1));
    assert_eq!((span(p, f.a), span(p, song)), ((0, 9), (1, 5)));

    let mut json: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
    json["timeline"]["main"]["clips"][1]["link"] =
        json["timeline"]["main"]["clips"][0]["link"].clone();
    Project::from_json(&json.to_string()).expect_err("two main clips in one link");
}

fn title(p: &mut Project, track: Id, start: i64, duration: i64) -> Id {
    let add = Operation::AddText {
        track,
        content: TextContent::new("hi"),
        start: secs(start),
        duration: secs(duration),
    };
    ok(p, add).created[0]
}

#[test]
fn a_group_moves_together_and_is_trimmed_one_by_one() {
    let mut f = fixture();
    let p = &mut f.project;
    let (low, high) = (
        add_track(p, TrackKind::Overlay),
        add_track(p, TrackKind::Overlay),
    );
    let (back, text) = (title(p, low, 1, 4), title(p, high, 2, 2));
    let name = Some("Title".to_owned());
    let clips = vec![back, text];
    let inner = ok(p, Operation::GroupClips { clips, name }).created[0];
    let move_to = |clip, track, start| Operation::MoveClip {
        clip,
        track,
        start: secs(start),
    };
    ok(p, move_to(text, high, 7));
    assert_eq!((span(p, back), span(p, text)), ((6, 4), (7, 2)));
    ok(p, trim(back, Edge::Head, 1));
    assert_eq!((span(p, back), span(p, text)), ((7, 3), (7, 2)));
    ok(p, alone(move_to(text, high, 8)));
    assert_eq!(span(p, back), (7, 3));

    // A group in a group, and no deeper.
    let sticker = title(p, high, 12, 1);
    let clips = vec![back, text, sticker];
    let outer = ok(p, Operation::GroupClips { clips, name: None }).created[0];
    assert_eq!(p.outermost(inner), outer);
    assert_eq!(p.grouped_with(back).len(), 3);
    ok(p, move_to(sticker, high, 14));
    assert_eq!((span(p, back), span(p, text)), ((9, 3), (10, 2)));
    let far = title(p, high, 18, 1);
    let clips = vec![back, text, sticker, far];
    fails(p, Operation::GroupClips { clips, name: None });
    // Copying all of it copies the groups, and copying a part does not.
    let mut copied = p.clone();
    let copy = |by: i64| {
        let p = p.clone();
        move |id| Operation::DuplicateClip {
            clip: id,
            track: None,
            start: Some(Ticks(clip(&p, id).start.0 + by * SEC)),
        }
    };
    let ops = [back, text, sticker].map(copy(20)).to_vec();
    let made = ok(&mut copied, Operation::Batch { ops }).created;
    assert_eq!(copied.groups.len(), 4);
    assert_eq!(copied.grouped_with(made[0]).len(), 3);
    assert_ne!(copied.outermost(copied.groups[2].id), outer);
    let ops = [back, sticker].map(copy(40)).to_vec();
    let made = ok(&mut copied, Operation::Batch { ops }).created;
    assert!(copied.grouped_with(made[0]).is_empty());

    ok(p, Operation::ReleaseGroup { group: outer });
    assert_eq!(p.grouped_with(back).len(), 2);
    assert!(p.clip(sticker).unwrap().group.is_none());
    ok(p, delete(text));
    assert!(p.groups.is_empty(), "a group needs two members");
    assert_eq!(p.clip(back).unwrap().group, None);
}

#[test]
fn followers_hold_on_to_the_clip_under_them() {
    let mut f = fixture();
    let p = &mut f.project;
    let track = add_track(p, TrackKind::Overlay);
    let (held, fixed) = (title(p, track, 12, 2), title(p, track, 15, 2));
    let marker = Operation::AddMarker {
        time: secs(13),
        label: "m".into(),
        color: Rgba::GREEN,
        follow: false,
    };
    let marker = ok(p, marker).created[0];
    for item in [held, marker] {
        ok(p, Operation::SetFollow { item, on: true });
    }
    let at = |p: &Project| (span(p, held).0, p.markers[0].time.0 / SEC, span(p, fixed).0);
    let (main, video) = (f.main, f.video);
    add_media(p, main, video, 0, 3);
    // It takes a new track, because the title that stays is in the way.
    assert_eq!(at(p), (15, 16, 15));
    assert_eq!(p.timeline.overlay.len(), 2);
    // What the clip shows under the title stays the same.
    ok(p, trim(f.b, Edge::Head, 1));
    assert_eq!(at(p), (14, 15, 15));
    let rate = r(1, 2);
    ok(p, Operation::SetSpeed { clip: f.b, rate });
    assert_eq!(at(p), (15, 17, 15));
    // The cut lies before both, so they go with the new half.
    let at_cut = Ticks(14 * SEC);
    let right = ok(
        p,
        Operation::SplitClip {
            clip: f.b,
            at: at_cut,
        },
    )
    .created[0];
    ok(p, delete(f.b));
    assert_eq!(at(p), (14, 16, 15));
    // Without its clip an item stays where it is, and holds on to what is there next.
    ok(p, delete(right));
    assert_eq!(at(p), (14, 16, 15));

    fails(
        p,
        Operation::SetFollow {
            item: f.a,
            on: true,
        },
    );
}

#[test]
fn a_note_stays_with_the_picture_it_is_about() {
    let mut f = fixture();
    let p = &mut f.project;
    let pin = |text: &str, from: i64, to: i64| Operation::AddPin {
        pin: Box::new(Pin {
            id: Id(0),
            text: text.into(),
            from: secs(from),
            to: secs(to),
            area: Some(Area {
                x: 0.5,
                y: 0.5,
                width: 0.5,
                height: 0.0,
            }),
            clips: vec![f.a],
            answer: None,
        }),
    };
    let before = p.clone();
    let made = ok(p, pin("bigger", 12, 14));
    let id = made.created[0];
    ok(p, pin("on nothing", 100, 100));
    let place = |p: &Project| (p.pins[0].from.0 / SEC, p.pins[0].to.0 / SEC);
    // Three seconds more before it, then four less.
    let (main, video) = (f.main, f.video);
    add_media(p, main, video, 0, 3);
    assert_eq!(place(p), (15, 17));
    ok(p, trim(f.a, Edge::Tail, -4));
    assert_eq!(place(p), (11, 13));
    // Without its clip it stays where it was, and still says what it was about.
    ok(p, delete(f.b));
    assert_eq!(place(p), (11, 13));
    assert_eq!(
        (p.pins[0].clips.as_slice(), p.pins[1].from),
        (&[f.a][..], secs(100))
    );

    let mut done = p.pins[0].clone();
    done.answer = Some("made it bigger".into());
    let undo = ok(
        p,
        Operation::SetPin {
            pin: Box::new(done.clone()),
        },
    )
    .inverse;
    assert!(!p.pins[0].is_open());
    ok(p, undo);
    assert!(p.pins[0].is_open());
    ok(p, Operation::RemovePin { pin: id });
    let gone = Operation::SetPin {
        pin: Box::new(done),
    };
    assert_eq!(fails(p, gone), OpError::MissingPin(id));

    let mut fresh = before.clone();
    ok(&mut fresh, made.inverse);
    let text = serde_json::to_string(&before).unwrap();
    assert!(
        !text.contains("pins"),
        "a project without notes stays as it was"
    );
}

#[test]
fn a_note_has_limits() {
    let good = Pin {
        id: Id(1),
        text: "é".repeat(1_000),
        from: Ticks(0),
        to: Ticks(0),
        area: None,
        clips: Vec::new(),
        answer: Some(String::new()),
    };
    assert_eq!(good.validate(), Ok(()));
    let area = |x, width| {
        let (y, height) = (0.0, 1.0);
        Some(Area {
            x,
            y,
            width,
            height,
        })
    };
    let change = |change: &dyn Fn(&mut Pin)| {
        let mut pin = good.clone();
        change(&mut pin);
        pin.validate().unwrap_err()
    };
    assert_eq!(change(&|pin| pin.text = " \n".into()), "pin.text");
    assert_eq!(change(&|pin| pin.text.push('a')), "pin.text");
    assert_eq!(change(&|pin| pin.from = Ticks(1)), "pin.time");
    assert_eq!(change(&|pin| pin.area = area(0.6, 0.5)), "pin.area");
    assert_eq!(change(&|pin| pin.area = area(f64::NAN, 0.0)), "pin.area");
    assert_eq!(change(&|pin| pin.clips = vec![Id(2); 21]), "pin.clips");
    assert_eq!(change(&|pin| pin.answer = Some("\0".into())), "pin.answer");
}

#[test]
fn templates_and_files_keep_the_relations() {
    let (mut f, sound, _) = separated();
    let p = &mut f.project;
    let clips = vec![f.a, f.b];
    ok(p, Operation::GroupClips { clips, name: None });
    let back = Project::from_json(&p.to_json().unwrap()).unwrap();
    assert_eq!(back.linked_with(f.a), [sound]);
    let template = Box::new(reframe_core::template::Template {
        name: "T".into(),
        project: p.clone(),
        slots: Vec::new(),
    });
    let fills = Default::default();
    let mut other = fixture().project;
    ok(&mut other, Operation::ApplyTemplate { template, fills });
    let (first, second) = (&other.timeline.main.clips[0], &other.timeline.main.clips[1]);
    assert_eq!(other.linked_with(first.id).len(), 1);
    assert_eq!(first.group, second.group);
    assert_eq!(other.groups.len(), 1);
    assert!(matches!(first.kind, ClipKind::Media { .. }));
}
