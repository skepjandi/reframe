#[test]
fn qt_test_binary_links_the_vendored_ffmpeg() {
    let info = reframe_media::build_info();
    assert!(info.license.starts_with("LGPL"), "{}", info.license);
}
