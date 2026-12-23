//! Deliberately broken: proves that CI blocks a pull request. Never merged.

#[test]
fn a_failing_test_is_reported() {
    assert_eq!(1 + 1, 3);
}
