//! Bundled video playback, controls and row retirement on AppKit.
use super::exercise_list_fixture;

#[test]
#[ignore = "plays and retires bundled video in a worker list"]
fn list_video_on_appkit() {
    exercise_list_video(true);
}

#[test]
#[ignore = "plays and retires bundled video with the worker disabled"]
fn list_video_on_main() {
    exercise_list_video(false);
}

fn exercise_list_video(worker: bool) {
    exercise_list_fixture(
        worker,
        "Video",
        include_str!("video.contract"),
        include_str!("VideoWindow.swift"),
    );
}

#[test]
#[ignore = "shows, toggles and retires AVKit playback controls on bundled video"]
fn video_controls_on_appkit() {
    exercise_list_fixture(
        true,
        "VideoControls",
        include_str!("video_controls.contract"),
        include_str!("VideoControlsWindow.swift"),
    );
}
