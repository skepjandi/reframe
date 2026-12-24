#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::fs;
use std::path::Path;

use common::*;
use reframe_core::journal::{self, crc32};
use reframe_core::origin::Origin;
use reframe_core::project::{AssetKind, Project};
use reframe_core::store::{
    AUTOSAVE_DIR, JOURNAL_FILE, LOCK_FILE, MissingMedia, PROJECT_FILE, ProjectStore, StoreError,
    StoreLimits,
};
use reframe_core::{Operation, Ticks};
use tempfile::TempDir;

fn new_store(dir: &TempDir) -> ProjectStore {
    ProjectStore::create(&dir.path().join("p"), Project::untitled()).unwrap()
}

fn write_media(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn crc32_matches_the_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn create_open_and_save_round_trip() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    {
        let mut store = ProjectStore::create(&folder, Project::untitled()).unwrap();
        assert!(!store.is_dirty());
        assert!(folder.join(PROJECT_FILE).is_file() && folder.join("media").is_dir());
        store
            .apply(
                Operation::RenameProject {
                    name: "Edited".into(),
                },
                None,
            )
            .unwrap();
        assert!(store.is_dirty());
        store.save().unwrap();
        assert!(!store.is_dirty());
        assert!(
            !folder.join("project.json.part").exists(),
            "no partial file is left behind"
        );
        assert_eq!(store.folder(), folder);
    }
    let (store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(store.project().name, "Edited");
    assert_eq!(report, Default::default());
    assert!(matches!(
        ProjectStore::create(&folder, Project::untitled()),
        Err(StoreError::AlreadyExists(_)) | Err(StoreError::Locked)
    ));
}

#[test]
fn create_refuses_to_overwrite() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    drop(ProjectStore::create(&folder, Project::untitled()).unwrap());
    assert!(matches!(
        ProjectStore::create(&folder, Project::untitled()),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn open_rejects_non_projects_and_garbage() {
    let dir = TempDir::new().unwrap();
    assert!(matches!(
        ProjectStore::open(dir.path()),
        Err(StoreError::NotAProject(_))
    ));
    assert!(matches!(
        ProjectStore::open(&dir.path().join("nope")),
        Err(StoreError::NotAProject(_))
    ));
    for garbage in [
        "",
        "{",
        "[]",
        "null",
        "{\"format_version\":99}",
        "{\"format_version\":2}",
        "\u{0}\u{1}",
    ] {
        let folder = dir.path().join("g");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(PROJECT_FILE), garbage).unwrap();
        assert!(
            matches!(ProjectStore::open(&folder), Err(StoreError::Project(_))),
            "{garbage:?}"
        );
    }
    let folder = dir.path().join("bin");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(PROJECT_FILE), [0xff, 0xfe, 0xfd]).unwrap();
    assert!(matches!(
        ProjectStore::open(&folder),
        Err(StoreError::Project(_))
    ));
    let folder = dir.path().join("big");
    fs::create_dir_all(&folder).unwrap();
    let file = fs::File::create(folder.join(PROJECT_FILE)).unwrap();
    file.set_len(reframe_core::project::MAX_PROJECT_JSON_BYTES as u64 + 1)
        .unwrap();
    assert!(matches!(
        ProjectStore::open(&folder),
        Err(StoreError::Project(
            reframe_core::project::ProjectError::TooLarge(_)
        ))
    ));
}

#[test]
fn missing_media_is_reported_and_clips_are_kept() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let f = fixture();
    {
        let mut store = ProjectStore::create(&folder, f.project.clone()).unwrap();
        // Only one of the five assets has a file.
        fs::write(folder.join("media/a.mp4"), b"x").unwrap();
        store.save().unwrap();
    }
    let (store, report) = ProjectStore::open(&folder).unwrap();
    let missing: Vec<&str> = report
        .missing_media
        .iter()
        .map(|m| m.path.as_str())
        .collect();
    assert_eq!(
        missing,
        vec![
            "media/b.mov",
            "media/song.wav",
            "media/pic.png",
            "media/warm.cube"
        ]
    );
    assert!(matches!(report.missing_media[0], MissingMedia { .. }));
    assert_eq!(
        store.project().clip_count(),
        2,
        "clips using missing media are never dropped"
    );
}

#[test]
fn v1_projects_open_report_the_migration_and_resave() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("old");
    fs::create_dir_all(folder.join("media")).unwrap();
    let v1 = include_str!("fixtures/project_v1.json");
    fs::write(folder.join(PROJECT_FILE), v1).unwrap();
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.migrated_from, Some(1));
    store
        .apply(
            Operation::RenameProject {
                name: "Upgraded".into(),
            },
            None,
        )
        .unwrap();
    store.save().unwrap();
    drop(store);
    let (store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.migrated_from, None);
    assert_eq!(store.project().name, "Upgraded");
    assert!(
        fs::read_to_string(folder.join(PROJECT_FILE))
            .unwrap()
            .contains(&format!(
                "\"format_version\": {}",
                reframe_core::FORMAT_VERSION
            ))
    );
}

#[test]
fn a_second_open_is_refused_while_the_first_is_alive() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    let folder = store.folder().to_path_buf();
    assert!(matches!(
        ProjectStore::open(&folder),
        Err(StoreError::Locked)
    ));
    assert!(folder.join(LOCK_FILE).exists());
    drop(store);
    assert!(ProjectStore::open(&folder).is_ok());
}

#[test]
fn import_media_copies_safely_and_names_collisions() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let clip = write_media(&src, "My Holiday (1).MP4", b"video-bytes");
    let first = store.import_media(&clip).unwrap();
    let other_dir = dir.path().join("other");
    fs::create_dir_all(&other_dir).unwrap();
    let other = write_media(&other_dir, "My Holiday (1).MP4", b"other-bytes");
    let second = store.import_media(&other).unwrap();
    let paths: Vec<&str> = store
        .project()
        .assets
        .iter()
        .map(|a| a.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec!["media/My Holiday (1).mp4", "media/My Holiday (1)-1.mp4"]
    );
    assert_ne!(first, second);
    assert_eq!(
        fs::read(store.folder().join(paths[1])).unwrap(),
        b"other-bytes"
    );
    assert_eq!(
        fs::read(&clip).unwrap(),
        b"video-bytes",
        "the source is untouched"
    );
    assert_eq!(store.project().assets[0].kind, AssetKind::Video);

    for (name, kind) in [
        ("s.WAV", AssetKind::Audio),
        ("p.jpeg", AssetKind::Image),
        ("l.cube", AssetKind::Lut),
        ("v.webm", AssetKind::Video),
    ] {
        store.import_media(&write_media(&src, name, b"x")).unwrap();
        assert_eq!(store.project().assets.last().unwrap().kind, kind);
    }
    // Hostile names are neutralised.
    let weird = write_media(&src, "..hidden name.png", b"hidden");
    store.import_media(&weird).unwrap();
    assert_eq!(
        store.project().assets.last().unwrap().path,
        "media/hidden name.png"
    );
    // Other scripts keep their names.
    let accented = write_media(&src, "spaß & ünï 日本.png", b"accented");
    store.import_media(&accented).unwrap();
    assert_eq!(
        store.project().assets.last().unwrap().path,
        "media/spaß & ünï 日本.png"
    );
    store.undo().unwrap();
    // Importing is undoable (the file stays: user media is never deleted).
    let count = store.project().assets.len();
    store.undo().unwrap();
    assert_eq!(store.project().assets.len(), count - 1);
    assert!(store.folder().join("media/hidden name.png").exists());
}

#[test]
fn import_media_errors() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let src = dir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    assert!(matches!(
        store.import_media(&src),
        Err(StoreError::NotAFile(_))
    ));
    assert!(matches!(
        store.import_media(&src.join("none.mp4")),
        Err(StoreError::Io { .. })
    ));
    assert!(matches!(
        store.import_media(&write_media(&src, "notes.txt", b"x")),
        Err(StoreError::UnknownMediaType(_))
    ));
    assert!(matches!(
        store.import_media(&write_media(&src, "noext", b"x")),
        Err(StoreError::UnknownMediaType(_))
    ));
    store.set_limits(StoreLimits {
        max_import_bytes: 4,
        ..StoreLimits::default()
    });
    assert!(matches!(
        store.import_media(&write_media(&src, "big.mp4", b"12345")),
        Err(StoreError::TooLarge {
            size: 5,
            limit: 4,
            ..
        })
    ));
    assert!(
        store
            .import_media(&write_media(&src, "ok.mp4", b"1234"))
            .is_ok()
    );
    assert!(store.project().assets.len() == 1);
    assert!(!store.folder().join("media/big.mp4").exists());
}

#[cfg(unix)]
#[test]
fn path_escapes_through_symlinks_are_refused() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new().unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.mp4"), b"s").unwrap();
    let mut store = new_store(&dir);
    let folder = store.folder().to_path_buf();
    symlink(outside.join("secret.mp4"), folder.join("media/link.mp4")).unwrap();
    symlink(
        dir.path().join("nowhere.mp4"),
        folder.join("media/dangling.mp4"),
    )
    .unwrap();
    symlink(&outside, folder.join("media/dir")).unwrap();
    for escape in [
        "media/link.mp4",
        "media/dangling.mp4",
        "media/dir/secret.mp4",
    ] {
        assert!(
            matches!(store.resolve_media(escape), Err(StoreError::PathEscape(_))),
            "{escape}"
        );
    }
    for syntax in ["../x.mp4", "media/../../x", "/etc/passwd", "media", "x"] {
        assert!(
            matches!(store.resolve_media(syntax), Err(StoreError::PathEscape(_))),
            "{syntax}"
        );
    }
    fs::write(folder.join("media/real.mp4"), b"r").unwrap();
    assert!(store.resolve_media("media/real.mp4").unwrap().is_some());
    assert!(store.resolve_media("media/absent.mp4").unwrap().is_none());
    // A hostile project that names an escaping asset does not open.
    store
        .apply(
            Operation::ImportAsset {
                kind: AssetKind::Video,
                path: "media/link.mp4".into(),
                made: None,
            },
            None,
        )
        .unwrap();
    store.save().unwrap();
    drop(store);
    assert!(matches!(
        ProjectStore::open(&folder),
        Err(StoreError::PathEscape(_))
    ));
}

#[cfg(unix)]
#[test]
fn a_media_folder_that_is_a_symlink_out_of_the_project_is_refused() {
    use std::os::unix::fs::symlink;
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let folder = store.folder().to_path_buf();
    let outside = dir.path().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    fs::remove_dir(folder.join("media")).unwrap();
    symlink(&outside, folder.join("media")).unwrap();
    assert!(matches!(
        store.resolve_media("media/a.mp4"),
        Err(StoreError::PathEscape(_))
    ));
    let src = write_media(dir.path(), "a.mp4", b"x");
    assert!(matches!(
        store.import_media(&src),
        Err(StoreError::PathEscape(_))
    ));
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
}

#[test]
fn a_missing_media_directory_means_missing_files() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    fs::remove_dir(store.folder().join("media")).unwrap();
    assert!(store.resolve_media("media/a.mp4").unwrap().is_none());
}

#[test]
fn crash_recovery_replays_the_journal() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let expected;
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        let f = fixture();
        store
            .apply(
                Operation::SetOpacity {
                    clip: f.a,
                    opacity: 0.5,
                },
                None,
            )
            .unwrap();
        store
            .apply(
                Operation::SplitClip {
                    clip: f.b,
                    at: secs(15),
                },
                None,
            )
            .unwrap();
        store.undo().unwrap();
        store.redo().unwrap();
        store
            .apply(
                Operation::RenameProject {
                    name: "Unsaved".into(),
                },
                None,
            )
            .unwrap();
        expected = store.project().to_json().unwrap();
        // The process "crashes": no save, the store is just dropped.
    }
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 5);
    assert!(!report.journal_damaged);
    assert_eq!(
        store.project().name,
        "Untitled",
        "open shows the last saved state"
    );
    assert!(matches!(
        store.apply(Operation::RenameProject { name: "x".into() }, None),
        Err(StoreError::RecoveryPending)
    ));
    assert!(matches!(store.save(), Err(StoreError::RecoveryPending)));
    let recovery = store.recover().unwrap();
    assert_eq!(
        (
            recovery.applied,
            recovery.stopped_early,
            recovery.journal_damaged
        ),
        (5, false, false)
    );
    assert_eq!(store.project().to_json().unwrap(), expected);
    assert!(store.is_dirty());
    // Further edits append to the same journal and survive a second crash.
    store
        .apply(
            Operation::RenameProject {
                name: "More".into(),
            },
            None,
        )
        .unwrap();
    let expected2 = store.project().to_json().unwrap();
    drop(store);
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 6);
    store.recover().unwrap();
    assert_eq!(store.project().to_json().unwrap(), expected2);
    store.save().unwrap();
    drop(store);
    let (_, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 0, "a save starts a fresh journal");
}

#[test]
fn a_journal_truncated_mid_record_recovers_the_complete_prefix() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        for name in ["one", "two", "three"] {
            store
                .apply(Operation::RenameProject { name: name.into() }, None)
                .unwrap();
        }
    }
    let path = folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE);
    let bytes = fs::read(&path).unwrap();
    // Cut every possible number of bytes off the end: recovery always yields a consistent prefix.
    let full = bytes.len();
    let mut outcomes = std::collections::BTreeSet::new();
    for cut in 1..full.min(300) {
        fs::write(&path, &bytes[..full - cut]).unwrap();
        let (mut store, report) = ProjectStore::open(&folder).unwrap();
        if report.recoverable_ops > 0 {
            let recovery = store.recover().unwrap();
            assert_eq!(recovery.applied, report.recoverable_ops);
            outcomes.insert(store.project().name.clone());
        } else {
            assert_eq!(store.project().name, "Untitled");
        }
    }
    assert!(outcomes.contains("three") || outcomes.contains("two"));
    assert!(
        outcomes
            .iter()
            .all(|n| ["one", "two", "three"].contains(&n.as_str()))
    );
    // The damaged flag is raised.
    fs::write(&path, &bytes[..full - 3]).unwrap();
    let (_, report) = ProjectStore::open(&folder).unwrap();
    assert!(report.journal_damaged);
    assert_eq!(report.recoverable_ops, 2);
}

#[test]
fn a_corrupt_record_stops_replay() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        for name in ["one", "two", "three"] {
            store
                .apply(Operation::RenameProject { name: name.into() }, None)
                .unwrap();
        }
    }
    let path = folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let corrupted = text.replacen("\"two\"", "\"tXo\"", 1);
    assert_ne!(corrupted, text);
    fs::write(&path, corrupted).unwrap();
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert!(report.journal_damaged);
    assert_eq!(report.recoverable_ops, 1);
    store.recover().unwrap();
    assert_eq!(store.project().name, "one");
}

#[test]
fn a_stale_journal_from_before_a_save_is_ignored() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let journal_path = folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE);
    let stale;
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        store
            .apply(
                Operation::RenameProject {
                    name: "Saved".into(),
                },
                None,
            )
            .unwrap();
        stale = fs::read(&journal_path).unwrap();
        store.save().unwrap();
    }
    // Simulate a crash between the project rename and the journal reset.
    fs::write(&journal_path, stale).unwrap();
    let (store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 0);
    assert_eq!(store.project().name, "Saved");
}

#[test]
fn discarding_recovery_removes_the_journal() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        store
            .apply(
                Operation::RenameProject {
                    name: "Lost".into(),
                },
                None,
            )
            .unwrap();
    }
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 1);
    store.discard_recovery().unwrap();
    store.discard_recovery().unwrap();
    assert_eq!(store.project().name, "Untitled");
    store
        .apply(
            Operation::RenameProject {
                name: "Fresh".into(),
            },
            None,
        )
        .unwrap();
    store.save().unwrap();
}

#[test]
fn recover_without_pending_ops_is_a_no_op() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    assert_eq!(store.recover().unwrap(), Default::default());
}

#[test]
fn replay_stops_at_an_operation_that_no_longer_applies() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    {
        let mut store = ProjectStore::create(&folder, fixture().project).unwrap();
        store
            .apply(Operation::RenameProject { name: "One".into() }, None)
            .unwrap();
        store
            .apply(
                Operation::SetOpacity {
                    clip: fixture().a,
                    opacity: 0.5,
                },
                None,
            )
            .unwrap();
    }
    // Hand-edit the saved project so the second operation's clip is gone, keeping the journal
    // base valid by rewriting the journal header.
    let project_path = folder.join(PROJECT_FILE);
    let mut project = Project::from_json(&fs::read_to_string(&project_path).unwrap()).unwrap();
    project.timeline.main.clips.remove(0);
    let json = project.to_json().unwrap();
    fs::write(&project_path, &json).unwrap();
    let journal_path = folder.join(AUTOSAVE_DIR).join(JOURNAL_FILE);
    let contents = journal::read(&journal_path).unwrap();
    let mut fresh = journal::Journal::create(&journal_path, crc32(json.as_bytes())).unwrap();
    for op in &contents.ops {
        fresh.append(&op.op, &op.origin).unwrap();
    }
    drop(fresh);
    let (mut store, report) = ProjectStore::open(&folder).unwrap();
    assert_eq!(report.recoverable_ops, 2);
    let recovery = store.recover().unwrap();
    assert_eq!((recovery.applied, recovery.stopped_early), (1, true));
    assert_eq!(store.project().name, "One");
}

#[test]
fn journal_reading_edge_cases() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("j.log");
    fs::write(&path, b"").unwrap();
    let empty = journal::read(&path).unwrap();
    assert_eq!(
        (empty.base_crc, empty.ops.len(), empty.damaged),
        (None, 0, false)
    );
    fs::write(&path, b"garbage").unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    fs::write(&path, b"garbage\n").unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    fs::write(&path, [0xff, b'\n']).unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    fs::write(&path, b"zzzzzzzz {}\n").unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    // An op record before the header is not trusted.
    let mut j = journal::Journal::create(&path, 1).unwrap();
    let rename = Operation::RenameProject { name: "x".into() };
    j.append(&rename, &Origin::default()).unwrap();
    drop(j);
    let good = fs::read_to_string(&path).unwrap();
    let mut lines = good.lines();
    let (header, op) = (lines.next().unwrap(), lines.next().unwrap());
    fs::write(&path, format!("{op}\n{header}\n")).unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    fs::write(&path, format!("{header}\n{header}\n")).unwrap();
    assert!(journal::read(&path).unwrap().damaged);
    fs::write(&path, &good).unwrap();
    let ok = journal::read(&path).unwrap();
    assert_eq!((ok.base_crc, ok.ops.len(), ok.damaged), (Some(1), 1, false));
    assert!(journal::Journal::append_to(&dir.path().join("missing.log")).is_err());
    assert!(journal::read(&dir.path().join("missing.log")).is_err());
    let _ = Ticks::ZERO;
}

#[test]
fn undo_and_redo_are_journaled_so_recovery_matches() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    let f = fixture();
    let expected;
    {
        let mut store = ProjectStore::create(&folder, f.project.clone()).unwrap();
        store
            .apply(
                Operation::DeleteClip {
                    clip: f.a,
                    ripple: false,
                },
                None,
            )
            .unwrap();
        store.undo().unwrap();
        expected = store.project().to_json().unwrap();
        assert!(store.undo().unwrap().is_none());
        assert!(store.redo().unwrap().is_some());
        store.undo().unwrap();
        assert_eq!(store.history().redo_len(), 1);
    }
    let (mut store, _) = ProjectStore::open(&folder).unwrap();
    store.recover().unwrap();
    assert_eq!(store.project().to_json().unwrap(), expected);
}

#[test]
fn projects_can_be_listed_duplicated_and_deleted() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("project");
    let media = write_media(dir.path(), "source.wav", b"generated audio bytes");
    {
        let mut store = ProjectStore::create(&folder, Project::untitled()).unwrap();
        store.import_media(&media).unwrap();
        store.save().unwrap();
    }
    let duplicate = dir.path().join("copy");
    ProjectStore::duplicate_project(&folder, &duplicate).unwrap();
    assert_eq!(
        ProjectStore::list_projects(dir.path()).unwrap(),
        vec![duplicate.clone(), folder.clone()]
    );
    let (copy, _) = ProjectStore::open(&duplicate).unwrap();
    let asset = &copy.project().assets[0];
    let copied_media = duplicate.join(&asset.path);
    assert_eq!(fs::read(copied_media).unwrap(), b"generated audio bytes");
    drop(copy);
    assert!(matches!(
        ProjectStore::duplicate_project(&folder, &duplicate),
        Err(StoreError::AlreadyExists(_))
    ));
    ProjectStore::delete_project(&duplicate).unwrap();
    assert!(!duplicate.exists());
    assert_eq!(
        ProjectStore::list_projects(dir.path()).unwrap(),
        vec![folder]
    );
}

#[test]
fn the_licence_of_a_font_is_read_from_its_file() {
    use reframe_core::font::{Embedding, embedding};
    let read = |file: &str| {
        let folder = env!("CARGO_MANIFEST_DIR");
        std::fs::read(format!("{folder}/../fx/tests/fonts/{file}")).unwrap()
    };
    let mut font = read("tamil.ttf");
    assert_eq!(embedding(&font), Some(Embedding::Allowed));
    let table = font.windows(4).position(|tag| tag == b"OS/2").unwrap();
    let at = u32::from_be_bytes(font[table + 8..table + 12].try_into().unwrap()) as usize;
    font[at + 9] = 2;
    assert_eq!(embedding(&font), Some(Embedding::Forbidden));
    for bad in [
        &b""[..],
        b"OS/2",
        b"ttcf\0\0\0\0",
        &font[..20],
        &read("README.md"),
    ] {
        assert_eq!(embedding(bad), None);
    }
}
