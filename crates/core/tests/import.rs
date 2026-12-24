#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use reframe_core::import::{BLOCK_BYTES, ImportError, Imported, Step};
use reframe_core::project::Project;
use reframe_core::store::{ProjectStore, StoreError, StoreLimits};
use tempfile::TempDir;

fn new_store(dir: &TempDir) -> ProjectStore {
    ProjectStore::create(&dir.path().join("p"), Project::untitled()).unwrap()
}

fn write_media(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn media_dir(folder: &Path) -> PathBuf {
    folder.join("media")
}

fn media_entries(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(media_dir(folder))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[cfg(target_os = "macos")]
fn cloned(imported: &Imported) -> bool {
    match imported {
        Imported::New { cloned, .. } => *cloned,
        Imported::Existing(_) => false,
    }
}

#[test]
fn progress_starts_at_zero_and_ends_at_the_full_size() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let bytes = vec![7u8; BLOCK_BYTES * 2 + 1];
    let source = write_media(&dir.path().join("src"), "long.mp4", &bytes);
    let size = bytes.len() as u64;

    let plan = store.plan_import(&source, None).unwrap();
    let mut seen = Vec::new();
    let imported = plan
        .run(&mut |done, total| {
            seen.push((done, total));
            Step::Continue
        })
        .unwrap();
    store.finish_import(imported).unwrap();

    assert_eq!(seen.first(), Some(&(0, size)));
    assert_eq!(seen.last(), Some(&(size, size)));
    assert!(
        seen.iter()
            .all(|&(done, total)| total == size && done <= size)
    );
}

#[test]
fn cancel_on_the_first_report_leaves_nothing_behind() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    let folder = dir.path().join("p");
    let source = write_media(&dir.path().join("src"), "clip.mp4", b"cancel me");

    let plan = store.plan_import(&source, None).unwrap();
    let error = plan.run(&mut |_, _| Step::Stop).unwrap_err();

    assert!(matches!(error, ImportError::Cancelled));
    assert!(media_entries(&folder).is_empty());
    assert!(store.project().assets.is_empty());
}

#[test]
fn cancel_at_the_final_report_leaves_no_file_and_no_asset() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    let folder = dir.path().join("p");
    let source = write_media(&dir.path().join("src"), "clip.mp4", b"almost done");
    let size = b"almost done".len() as u64;

    let plan = store.plan_import(&source, None).unwrap();
    let error = plan
        .run(&mut |done, _| {
            if done == size {
                Step::Stop
            } else {
                Step::Continue
            }
        })
        .unwrap_err();

    assert!(matches!(error, ImportError::Cancelled));
    assert!(media_entries(&folder).is_empty());
    assert!(store.project().assets.is_empty());
    assert!(!store.is_dirty());
}

#[test]
fn identical_bytes_under_another_name_reuse_the_asset() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let folder = dir.path().join("p");
    let first = write_media(&dir.path().join("one"), "a.mp4", b"same bytes");
    let second = write_media(&dir.path().join("two"), "b.mp4", b"same bytes");

    let id = store.import_media(&first).unwrap();
    let undo_before = store.history().undo_len();

    let plan = store.plan_import(&second, None).unwrap();
    let imported = plan.run(&mut |_, _| Step::Continue).unwrap();
    assert_eq!(imported, Imported::Existing(id));
    assert_eq!(store.finish_import(imported).unwrap(), id);

    assert_eq!(store.project().assets.len(), 1);
    assert_eq!(store.history().undo_len(), undo_before);
    assert_eq!(media_entries(&folder), vec!["a.mp4".to_owned()]);
}

#[test]
fn same_length_different_bytes_are_two_assets() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let folder = dir.path().join("p");
    let first = write_media(&dir.path().join("one"), "x.mp4", b"aaaa");
    let second = write_media(&dir.path().join("two"), "y.mp4", b"bbbb");

    let id_first = store.import_media(&first).unwrap();
    let plan = store.plan_import(&second, None).unwrap();
    let imported = plan.run(&mut |_, _| Step::Continue).unwrap();
    assert!(matches!(&imported, Imported::New { name, .. } if name == "y.mp4"));
    let id_second = store.finish_import(imported).unwrap();

    assert_ne!(id_first, id_second);
    assert_eq!(store.project().assets.len(), 2);
    assert_eq!(fs::read(media_dir(&folder).join("y.mp4")).unwrap(), b"bbbb");
}

#[test]
fn a_second_file_with_the_same_name_gets_a_new_name() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let folder = dir.path().join("p");
    let first = write_media(&dir.path().join("one"), "clip.mp4", b"first");
    let second = write_media(&dir.path().join("two"), "clip.mp4", b"second");

    store.import_media(&first).unwrap();
    store.import_media(&second).unwrap();

    assert_eq!(
        fs::read(media_dir(&folder).join("clip.mp4")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read(media_dir(&folder).join("clip-1.mp4")).unwrap(),
        b"second"
    );
    assert_eq!(store.project().assets.len(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn import_clones_on_the_same_volume() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    let source = write_media(&dir.path().join("src"), "clip.mp4", b"cloned bytes");

    let plan = store.plan_import(&source, None).unwrap();
    let imported = plan.run(&mut |_, _| Step::Continue).unwrap();

    assert!(cloned(&imported));
}

#[test]
fn stale_parts_are_removed_on_open_and_other_files_are_kept() {
    let dir = TempDir::new().unwrap();
    let folder = dir.path().join("p");
    drop(new_store(&dir));
    fs::write(media_dir(&folder).join(".import-999-0.part"), b"partial").unwrap();
    fs::write(media_dir(&folder).join("keep.mp4"), b"kept").unwrap();

    let (_store, _) = ProjectStore::open(&folder).unwrap();

    assert_eq!(media_entries(&folder), vec!["keep.mp4".to_owned()]);
}

#[test]
fn too_large_input_is_refused_before_any_bytes_move() {
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let folder = dir.path().join("p");
    let source = write_media(&dir.path().join("src"), "big.mp4", b"four");
    store.set_limits(StoreLimits {
        max_import_bytes: 3,
        ..StoreLimits::default()
    });

    let error = store.plan_import(&source, None).unwrap_err();

    assert!(matches!(error, StoreError::TooLarge { .. }));
    assert!(media_entries(&folder).is_empty());
}

#[cfg(unix)]
#[test]
fn a_media_folder_linked_outside_the_project_is_refused() {
    let dir = TempDir::new().unwrap();
    let store = new_store(&dir);
    let folder = dir.path().join("p");
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::remove_dir(media_dir(&folder)).unwrap();
    std::os::unix::fs::symlink(&outside, media_dir(&folder)).unwrap();
    let source = write_media(&dir.path().join("src"), "clip.mp4", b"bytes");

    let error = store.plan_import(&source, None).unwrap_err();

    assert!(matches!(error, StoreError::PathEscape(_)));
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
}

/// Recordings from a camera card are often write-protected.
#[cfg(unix)]
#[test]
fn a_read_only_file_is_imported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let mut store = new_store(&dir);
    let source = write_media(&dir.path().join("src"), "card.mp4", b"protected");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o444)).unwrap();
    store.import_media(&source).unwrap();
    assert_eq!(media_entries(&dir.path().join("p")), ["card.mp4"]);
}
