#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use proptest::prelude::*;
use reframe_core::project::{Project, ProjectError};
use reframe_core::{Operation, apply};

fn valid_json() -> String {
    let mut f = fixture();
    ok(
        &mut f.project,
        Operation::SplitClip {
            clip: f.a,
            at: secs(3),
        },
    );
    ok(
        &mut f.project,
        Operation::AddCue {
            cue: reframe_core::caption::Cue::new(secs(0), secs(1), "hi"),
        },
    );
    f.project.to_json().unwrap()
}

#[test]
fn the_v1_fixture_migrates_and_resaves_byte_stably() {
    let v1 = include_str!("fixtures/project_v1.json");
    let project = Project::from_json(v1).unwrap();
    assert_eq!(project.format_version, reframe_core::FORMAT_VERSION);
    assert!(project.clip_count() > 0, "no clip is dropped");
    let saved = project.to_json().unwrap();
    let again = Project::from_json(&saved).unwrap();
    assert_eq!(again, project);
    assert_eq!(again.to_json().unwrap(), saved, "saving is idempotent");
    // Operations work on a migrated project and undo exactly.
    let mut migrated = project.clone();
    let clip = migrated.timeline.main.clips[0].id;
    let applied = apply(&mut migrated, Operation::SetOpacity { clip, opacity: 0.5 }).unwrap();
    apply(&mut migrated, applied.inverse).unwrap();
    assert_eq!(migrated.to_json().unwrap(), saved);
}

#[test]
fn structurally_hostile_projects_are_rejected_with_typed_errors() {
    let good = valid_json();
    assert!(Project::from_json(&good).is_ok());
    let value: serde_json::Value = serde_json::from_str(&good).unwrap();
    let mutate = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = value.clone();
        f(&mut v);
        Project::from_json(&v.to_string())
    };
    assert!(matches!(
        mutate(&|v| (v["format_version"], v["min_version"]) = (99.into(), 99.into())),
        Err(ProjectError::UnsupportedVersion { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["format_version"] = 0.into()),
        Err(ProjectError::Malformed(_))
    ));
    assert!(matches!(
        mutate(&|v| v["format_version"] = "two".into()),
        Err(ProjectError::Malformed(_))
    ));
    assert!(matches!(
        mutate(&|v| {
            v.as_object_mut().unwrap().remove("format_version");
        }),
        Err(ProjectError::Malformed(_))
    ));
    assert!(matches!(
        mutate(&|v| v["surprise"] = 1.into()),
        Err(ProjectError::Malformed(_))
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["duration"] = (-5).into()),
        Err(ProjectError::EmptyClip(_))
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["start"] = (-5).into()),
        Err(ProjectError::NegativeTime(_))
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][1]["start"] = 0.into()),
        Err(ProjectError::Overlap { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["id"] =
            v["timeline"]["main"]["clips"][1]["id"].clone()),
        Err(ProjectError::DuplicateId(_))
    ));
    assert!(matches!(
        mutate(&|v| v["next_id"] = 2.into()),
        Err(ProjectError::IdBeyondCounter(_))
    ));
    assert!(matches!(
        mutate(&|v| v["assets"][0]["path"] = "../../etc/passwd".into()),
        Err(ProjectError::BadAssetPath(_))
    ));
    assert!(matches!(
        mutate(&|v| v["assets"][0]["path"] = "/abs/path.mp4".into()),
        Err(ProjectError::BadAssetPath(_))
    ));
    assert!(matches!(
        mutate(&|v| v["canvas"]["width"] = 3.into()),
        Err(ProjectError::BadCanvas { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["canvas"]["width"] = 4_000_000_000u64.into()),
        Err(ProjectError::Malformed(_) | ProjectError::BadCanvas { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["name"] = "".into()),
        Err(ProjectError::BadName)
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["kind"]["asset"] = 9999.into()),
        Err(ProjectError::MissingAsset { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["opacity"] = 7.into()),
        Err(ProjectError::InvalidField { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["speed"] =
            serde_json::json!({"rate": {"num": 1, "den": 0}})),
        Err(ProjectError::Malformed(_))
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][0]["duration"] = i64::MAX.into()),
        Err(ProjectError::Overlap { .. })
    ));
    assert!(matches!(
        mutate(&|v| v["timeline"]["main"]["clips"][1]["start"] = i64::MAX.into()),
        Err(ProjectError::Time(_))
    ));
}

#[test]
fn oversized_and_deeply_nested_inputs_are_refused() {
    let big = format!(
        "{{\"pad\":\"{}\"}}",
        "x".repeat(reframe_core::project::MAX_PROJECT_JSON_BYTES)
    );
    assert!(matches!(
        Project::from_json(&big),
        Err(ProjectError::TooLarge(_))
    ));
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(Project::from_json(&deep).is_err());
    assert!(serde_json::from_str::<Operation>(&deep).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400 * std::env::var("PROPTEST_FACTOR").map_or(1, |f| f.parse().unwrap())))]

    #[test]
    fn arbitrary_text_never_panics(text in ".{0,400}") {
        let _ = Project::from_json(&text);
        let _ = serde_json::from_str::<Operation>(&text);
    }

    #[test]
    fn mutated_valid_projects_never_panic_and_stay_valid_when_accepted(
        cuts in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..6),
        truncate in proptest::option::of(any::<usize>()),
    ) {
        let mut bytes = valid_json().into_bytes();
        for (at, byte) in cuts {
            let i = at % bytes.len();
            bytes[i] = byte;
        }
        if let Some(t) = truncate {
            bytes.truncate(t % (bytes.len() + 1));
        }
        if let Ok(text) = String::from_utf8(bytes)
            && let Ok(project) = Project::from_json(&text)
        {
            prop_assert!(project.validate().is_ok());
            let round = Project::from_json(&project.to_json().unwrap()).unwrap();
            prop_assert_eq!(round, project);
        }
    }

    #[test]
    fn mutated_operations_never_panic_when_applied(
        cuts in proptest::collection::vec((any::<usize>(), any::<u8>()), 1..4),
    ) {
        let f = fixture();
        let op = Operation::Batch { ops: vec![
            Operation::SplitClip { clip: f.a, at: secs(3) },
            Operation::SetOpacity { clip: f.b, opacity: 0.5 },
            Operation::AddMarker { time: secs(2), label: "m".into(), color: reframe_core::Rgba::GREEN, follow: false },
        ] };
        let mut bytes = serde_json::to_vec(&op).unwrap();
        for (at, byte) in cuts {
            let i = at % bytes.len();
            bytes[i] = byte;
        }
        if let Ok(text) = String::from_utf8(bytes)
            && let Ok(mutated) = serde_json::from_str::<Operation>(&text)
        {
            let mut project = f.project.clone();
            let before = project.to_json().unwrap();
            match apply(&mut project, mutated) {
                Ok(_) => prop_assert!(project.validate().is_ok()),
                Err(_) => prop_assert_eq!(project.to_json().unwrap(), before),
            }
        }
    }
}
