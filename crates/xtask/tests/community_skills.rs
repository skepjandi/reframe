#![allow(clippy::unwrap_used)]

//! The app contains the packed file; people read the folder. Both have to say the same.

#[test]
fn the_packed_skills_are_those_in_the_folder() {
    let root = reframe_xtask::repo_root();
    let packed = reframe_xtask::skills::packed(&root).unwrap();
    assert_eq!(
        packed,
        reframe_xtask::skills::from_folder(&root).unwrap(),
        "run `cargo xtask skills --offline`"
    );
}
