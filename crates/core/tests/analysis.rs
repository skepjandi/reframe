#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;

use reframe_core::analysis::{
    self, AnalysisKey, Brightness, CameraPath, Method, StabilizeSample, content_id,
};
use reframe_core::{Clip, Id, Stabilization, Ticks};

fn key(method: Method) -> AnalysisKey {
    AnalysisKey {
        method,
        version: 1,
        content: 0xff,
        from: Ticks(100),
        to: Ticks(200),
        step: Ticks(10),
    }
}

fn path(count: usize) -> CameraPath {
    let sample = |i| StabilizeSample {
        translate_x: i as f64 * 0.1,
        translate_y: -1.0,
        rotation: 0.02,
        scale: 1.1,
    };
    CameraPath {
        samples: (0..count).map(sample).collect(),
        zoom: 1.2,
    }
}

#[test]
fn names_are_read_back_and_nothing_else_is() {
    let name = "stabilize-1-00000000000000ff-100-200-10";
    let key = key(Method::Stabilize);
    assert_eq!(key.to_string(), name);
    assert_eq!(name.parse(), Ok(key));
    for wrong in [
        "",
        "stabilize",
        "../../etc/passwd",
        "stabilize-1-ff-100-200-10",
        "stabilize-1-00000000000000FF-100-200-10",
        "stabilize-01-00000000000000ff-100-200-10",
        "stabilize-1-00000000000000ff-200-100-10",
        "stabilize-1-00000000000000ff-100-200-0",
        "stabilize-1-00000000000000ff-100-200-10-1",
        "track-1-00000000000000ff-100-200-10",
    ] {
        assert!(wrong.parse::<AnalysisKey>().is_err(), "{wrong}");
    }
}

#[test]
fn values_come_back_exactly_and_damage_is_noticed() {
    let dir = tempfile::tempdir().unwrap();
    let stabilize = key(Method::Stabilize);
    assert_eq!(analysis::load::<CameraPath>(dir.path(), &stabilize), None);
    analysis::store(dir.path(), &stabilize, &path(10)).unwrap();
    assert_eq!(analysis::load(dir.path(), &stabilize), Some(path(10)));
    assert_eq!(analysis::load::<Brightness>(dir.path(), &stabilize), None);

    let file = dir.path().join("analysis").join(format!("{stabilize}.bin"));
    let whole = fs::read(&file).unwrap();
    for at in 0..whole.len() {
        let mut bent = whole.clone();
        bent[at] ^= 1;
        fs::write(&file, &bent).unwrap();
        assert_eq!(analysis::load::<CameraPath>(dir.path(), &stabilize), None);
        fs::write(&file, &whole[..at]).unwrap();
        assert_eq!(analysis::load::<CameraPath>(dir.path(), &stabilize), None);
    }
}

#[test]
fn values_are_looked_up_by_the_source_time_of_the_picture() {
    let key = key(Method::Deflicker);
    let light = Brightness {
        gains: vec![0.5, 1.0, 2.0],
    };
    for (at, gain) in [
        (0, 0.5),
        (100, 0.5),
        (109, 0.5),
        (110, 1.0),
        (120, 2.0),
        (900, 2.0),
    ] {
        assert_eq!(light.at(&key, Ticks(at)), Some(gain), "{at}");
    }
}

#[test]
fn strength_goes_from_the_picture_as_taken_to_the_whole_correction() {
    let key = key(Method::Stabilize);
    let at = |strength| path(3).at(&key, Ticks(120), strength).unwrap();
    assert_eq!(at(1.0), (path(3).samples[2], 1.2));
    let (none, zoom) = at(0.0);
    assert_eq!(
        (none.translate_x, none.rotation, none.scale, zoom),
        (0.0, 0.0, 1.0, 1.0)
    );
    let (half, zoom) = at(0.5);
    assert!((half.scale - 1.05).abs() < 1e-12 && (zoom - 1.1).abs() < 1e-12);
}

#[test]
fn a_measurement_is_found_for_any_part_it_covers() {
    let dir = tempfile::tempdir().unwrap();
    let stored = key(Method::Stabilize);
    analysis::store(dir.path(), &stored, &path(10)).unwrap();
    let find = |method, content, from, to| {
        analysis::find(dir.path(), method, content, (Ticks(from), Ticks(to)))
    };
    assert_eq!(find(Method::Stabilize, 0xff, 120, 180), Some(stored));
    assert_eq!(find(Method::Stabilize, 0xff, 100, 201), None);
    assert_eq!(find(Method::Stabilize, 0xfe, 120, 180), None);
    assert_eq!(find(Method::Deflicker, 0xff, 120, 180), None);
}

#[cfg(unix)]
#[test]
fn a_linked_analysis_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("analysis")).unwrap();
    assert!(analysis::store(dir.path(), &key(Method::Stabilize), &path(1)).is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn a_file_is_recognised_wherever_it_is_and_a_changed_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    let mut bytes = vec![7_u8; 3 << 20];
    fs::write(&a, &bytes).unwrap();
    fs::write(&b, &bytes).unwrap();
    assert_eq!(content_id(&a).unwrap(), content_id(&b).unwrap());
    *bytes.last_mut().unwrap() = 8;
    fs::write(&b, &bytes).unwrap();
    assert_ne!(content_id(&a).unwrap(), content_id(&b).unwrap());
    fs::write(&b, "").unwrap();
    assert!(content_id(&b).is_ok());
}

/// An hour of stabilized video costs the project file less than a kilobyte.
#[test]
fn an_hour_adds_next_to_nothing_to_the_project() {
    let hour = Ticks(3600 * reframe_core::TICKS_PER_SECOND);
    let mut clip = Clip::media(Id(2), Id(1), Ticks::ZERO, hour, Ticks::ZERO);
    let plain = serde_json::to_string_pretty(&clip).unwrap().len();
    clip.stabilization = Some(Stabilization {
        strength: 0.6,
        analysis: Some(AnalysisKey {
            to: hour,
            step: Ticks(11_772_000),
            ..key(Method::Stabilize)
        }),
    });
    assert!(serde_json::to_string_pretty(&clip).unwrap().len() < plain + 1024);
}
