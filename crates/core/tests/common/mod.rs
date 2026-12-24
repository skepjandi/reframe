#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared fixtures and helpers for the operation tests.

use reframe_core::project::{AssetKind, Id, TrackKind};
use reframe_core::rational::Rational;
use reframe_core::{
    Applied, ClipKind, OpError, Operation, Project, TICKS_PER_SECOND, Ticks, apply,
};

pub const SEC: i64 = TICKS_PER_SECOND;

pub fn secs(n: i64) -> Ticks {
    Ticks(n * SEC)
}

pub fn r(n: i64, d: i64) -> Rational {
    Rational::new(n, d).unwrap()
}

pub fn ok(project: &mut Project, op: Operation) -> Applied {
    apply(project, op).unwrap_or_else(|e| panic!("operation failed: {e}"))
}

/// Applying `op` must fail and leave the project byte-identical.
pub fn fails(project: &mut Project, op: Operation) -> OpError {
    let before = project.to_json().unwrap();
    let next = project.next_id();
    let error = apply(project, op).expect_err("operation should fail");
    assert_eq!(
        project.to_json().unwrap(),
        before,
        "a failed op changed the project"
    );
    assert_eq!(project.next_id(), next);
    error
}

pub struct Fixture {
    pub project: Project,
    pub video: Id,
    pub video2: Id,
    pub audio: Id,
    pub image: Id,
    pub lut: Id,
    pub main: Id,
    /// 0..10s on main
    pub a: Id,
    /// 10..20s on main
    pub b: Id,
}

pub fn import(project: &mut Project, kind: AssetKind, path: &str) -> Id {
    ok(
        project,
        Operation::ImportAsset {
            kind,
            path: path.into(),
            made: None,
        },
    )
    .created[0]
}

pub fn add_track(project: &mut Project, kind: TrackKind) -> Id {
    ok(project, Operation::AddTrack { kind, index: None }).created[0]
}

pub fn add_media(project: &mut Project, track: Id, asset: Id, start: i64, dur: i64) -> Id {
    ok(
        project,
        Operation::AddClip {
            track,
            kind: ClipKind::Media { asset },
            start: secs(start),
            duration: secs(dur),
            trim_in: Ticks::ZERO,
        },
    )
    .created[0]
}

pub fn fixture() -> Fixture {
    let mut project = Project::untitled();
    let video = import(&mut project, AssetKind::Video, "media/a.mp4");
    let video2 = import(&mut project, AssetKind::Video, "media/b.mov");
    let audio = import(&mut project, AssetKind::Audio, "media/song.wav");
    let image = import(&mut project, AssetKind::Image, "media/pic.png");
    let lut = import(&mut project, AssetKind::Lut, "media/warm.cube");
    let main = project.timeline.main.id;
    let a = add_media(&mut project, main, video, 0, 10);
    let b = add_media(&mut project, main, video2, 10, 10);
    Fixture {
        project,
        video,
        video2,
        audio,
        image,
        lut,
        main,
        a,
        b,
    }
}

pub fn clip(project: &Project, id: Id) -> reframe_core::Clip {
    project
        .clip(id)
        .unwrap_or_else(|| panic!("no clip {id:?}"))
        .clone()
}

pub fn starts(project: &Project, track: Id) -> Vec<(i64, i64)> {
    let (track, _) = project.timeline.track(track).unwrap();
    track
        .clips
        .iter()
        .map(|c| (c.start.0 / SEC, c.duration.0 / SEC))
        .collect()
}
