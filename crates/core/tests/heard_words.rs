#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! When the words of a recording are heard on the timeline, to the tick.

mod common;

use common::*;
use proptest::prelude::*;
use reframe_core::caption::Word;
use reframe_core::op::{Edge, TrackSwitch};
use reframe_core::placed::HeardWord;
use reframe_core::project::{Id, Project, TrackKind};
use reframe_core::{Operation, Ticks};

/// "w1" from 1 s to 2 s of the source, up to "w8".
fn words() -> Vec<Word> {
    let word = |n: i64| Word {
        start: secs(n),
        end: secs(n + 1),
        text: format!("w{n}"),
    };
    (1..9).map(word).collect()
}

/// Only the video of clip `a` speaks.
fn heard(project: &Project, media: Id) -> Vec<HeardWord> {
    let words = words();
    project.heard_words(&|asked| (asked == media).then_some(words.as_slice()))
}

fn row(heard: &[HeardWord], text: &str) -> (Ticks, Ticks, i64) {
    let word = heard.iter().find(|word| word.text == text);
    let word = word.unwrap_or_else(|| panic!("{text} is not heard: {heard:?}"));
    (word.start, word.end, word.lost.0)
}

#[test]
fn trim_speed_and_reverse_are_exact() {
    let mut f = fixture();
    let all = heard(&f.project, f.video);
    assert_eq!(all.len(), 8);
    assert_eq!(row(&all, "w3"), (secs(3), secs(4), 0));

    // The clip begins at 2.25 s of its source: "w2" loses a quarter, "w1" is gone.
    let trim = Operation::TrimClip {
        clip: f.a,
        edge: Edge::Head,
        delta: Ticks(9 * SEC / 4),
        ripple: false,
    };
    ok(&mut f.project, trim);
    let start = clip(&f.project, f.a).start;
    let at = |ticks: i64| Ticks(start.0 + ticks);
    let trimmed = heard(&f.project, f.video);
    assert_eq!(trimmed.len(), 7);
    assert_eq!(row(&trimmed, "w2"), (at(0), at(3 * SEC / 4), SEC / 4));
    assert_eq!(row(&trimmed, "w3"), (at(3 * SEC / 4), at(7 * SEC / 4), 0));

    let rate = r(3, 1);
    ok(&mut f.project, Operation::SetSpeed { clip: f.a, rate });
    let start = clip(&f.project, f.a).start;
    let at = |ticks: i64| Ticks(start.0 + ticks);
    let fast = heard(&f.project, f.video);
    assert_eq!(row(&fast, "w3"), (at(SEC / 4), at(7 * SEC / 12), 0));

    let reverse = true;
    ok(&mut f.project, Operation::Reverse { clip: f.a, reverse });
    // The source ends at 10 s, so "w3" (3 to 4) begins 6 s of source later, at triple speed.
    let back = heard(&f.project, f.video);
    assert_eq!(row(&back, "w3"), (at(2 * SEC), at(7 * SEC / 3), 0));
    assert_eq!(back.first().map(|word| word.text.as_str()), Some("w8"));
}

#[test]
fn only_what_sounds_is_heard() {
    let mut f = fixture();
    assert_eq!(f.project.heard_media(), [f.video, f.video2]);
    let compound = Operation::CreateCompound { clips: vec![f.a] };
    ok(&mut f.project, compound);
    let inside = heard(&f.project, f.video);
    assert_eq!(row(&inside, "w3"), (secs(3), secs(4), 0));
    assert_ne!(inside[0].clip, f.a, "the clip of the timeline is named");
    assert_eq!(f.project.heard_media(), [f.video, f.video2]);

    let track = add_track(&mut f.project, TrackKind::Audio);
    let other = add_track(&mut f.project, TrackKind::Audio);
    add_media(&mut f.project, track, f.audio, 0, 10);
    let switch = |track, switch, on| Operation::SetTrackSwitch { track, switch, on };
    ok(&mut f.project, switch(other, TrackSwitch::Solo, true));
    assert_eq!(f.project.heard_media(), [f.video, f.video2]);
    ok(&mut f.project, switch(other, TrackSwitch::Solo, false));
    assert_eq!(f.project.heard_media().len(), 3);
    ok(&mut f.project, switch(f.main, TrackSwitch::Muted, true));
    assert_eq!(f.project.heard_media(), [f.audio]);
    assert!(heard(&f.project, f.video).is_empty());
}

proptest! {
    #[test]
    fn a_cut_leaves_every_word_to_one_half(at in 1..(10 * SEC - 1), gap in 1..SEC) {
        let mut f = fixture();
        let before = heard(&f.project, f.video);
        let at = Ticks(at);
        let right = ok(&mut f.project, Operation::SplitClip { clip: f.a, at }).created[0];
        // Nothing was taken away yet, so nobody hears the cut.
        let after = heard(&f.project, f.video);
        prop_assert_eq!(after.len(), before.len());
        for (one, whole) in after.iter().zip(&before) {
            prop_assert_eq!(&one.text, &whole.text);
            prop_assert_eq!(one.lost, Ticks::ZERO);
            if whole.end <= at || whole.start >= at {
                prop_assert_eq!((one.start, one.end), (whole.start, whole.end));
            }
        }
        // Now something is missing between the halves.
        prop_assume!(at.0 + gap < 10 * SEC);
        let trim = Operation::TrimClip {
            clip: right,
            edge: Edge::Head,
            delta: Ticks(gap),
            ripple: false,
        };
        ok(&mut f.project, trim);
        for word in heard(&f.project, f.video) {
            let whole = before.iter().find(|whole| whole.text == word.text).unwrap();
            // In the time of the source, which was the time of the timeline.
            let expected = match word.clip == right {
                true => at.0 + gap - whole.start.0,
                false => whole.end.0 - at.0,
            };
            prop_assert_eq!(word.lost.0, expected.max(0), "{:?}", word);
        }
    }
}

#[test]
fn scraps_of_words_are_cut_words_and_a_hair_is_not() {
    let words = words();
    let said = |project: &Project, media: Id| {
        let cut = project.cut_words(&|asked| (asked == media).then_some(words.as_slice()));
        cut.into_iter().map(|word| word.text).collect::<Vec<_>>()
    };
    let shorten = |by: Ticks| {
        let mut f = fixture();
        let trim = Operation::TrimClip {
            clip: f.a,
            edge: Edge::Tail,
            delta: Ticks(-by.0),
            ripple: false,
        };
        ok(&mut f.project, trim);
        (heard(&f.project, f.video).len(), said(&f.project, f.video))
    };
    // The clip ends at 8.2 s: a fifth of "w8" is left, which nobody understands.
    assert_eq!(shorten(Ticks(9 * SEC / 5)), (7, vec!["w8".to_owned()]));
    // At 8.98 s it only loses its last breath.
    assert_eq!(shorten(Ticks(51 * SEC / 50)), (8, vec![]));
    assert_eq!(shorten(secs(1)), (8, vec![]));
}
