//! Native playback controls enter only a standalone AppKit product whose plan can show them
//! (`LLP 1042`, `P9`).

use exact_core_plan::{AdmissionHost, StyleColumn};
use exact_macos::{
    admit_plan,
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

const REFUSAL: &str = "host.macos.video-controls";

fn app(body: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  state shown = false\n  action stop:\n    shown = false\n  view:\n{body}"
    ))
    .unwrap()
}

fn video(props: &str) -> exact_plan::Plan {
    app(&format!(
        "    video src=\"https://media.example/clip.mp4\" {props} width=320 height=180\n"
    ))
}

/// The keys `exact check` reports as missing on `host`.
fn missing(host: AdmissionHost, plan: &exact_plan::Plan) -> Vec<String> {
    exact_core_link::dynamic_images(StyleColumn::Web)
        .admit_on(host, plan, |_, _| {})
        .unwrap()
        .missing
        .into_keys()
        .collect()
}

#[test]
fn seeded_appkit_admits_video_controls_and_nothing_else_with_them() {
    let dir = tempfile::tempdir().unwrap();
    for (props, requested) in [
        ("", false),
        ("controls=false", false),
        ("controls=true", true),
        ("controls=shown", true),
    ] {
        let plan = video(props);
        let refuses = |host| missing(host, &plan).contains(&"value.prop.controls".to_owned());
        assert!(!refuses(AdmissionHost::AppKit), "{props}");
        assert_eq!(refuses(AdmissionHost::Portable), requested, "{props}");
        assert_eq!(refuses(AdmissionHost::Gtk), requested, "{props}");
        // The build admits through the same AppKit rules as the check.
        admit_plan(&plan, dir.path(), false)
            .unwrap_or_else(|refusals| panic!("{props}: {refusals:?}"));
    }

    // Media events answer as they did before controls were admitted.
    for event in ["ended", "enterpictureinpicture"] {
        let with = video(&format!("controls=true {event}=stop"));
        let without = video(&format!("controls=false {event}=stop"));
        let keys = missing(AdmissionHost::AppKit, &with);
        assert!(
            keys.iter().any(|key| key.starts_with("handlers.event.")),
            "{event}: {keys:?}"
        );
        assert_eq!(keys, missing(AdmissionHost::AppKit, &without), "{event}");
        assert!(admit_plan(&with, dir.path(), false).is_err(), "{event}");
    }

    let audio = app("    audio \"https://media.example/clip.mp3\" controls=true\n");
    assert!(!exact_core_link::plan_uses_video_controls(&audio));
    let keys = missing(AdmissionHost::AppKit, &audio);
    assert!(keys.contains(&"node.Audio".to_owned()), "{keys:?}");
}

#[test]
fn seeded_avkit_is_linked_only_for_a_plan_that_can_show_controls() {
    let config = MacosAppConfig::defaults_for("Clips");
    let stub = "func presentMacVideoControls(_ view: SceneVideoView, _ shown: Bool) {}";
    for (plan, has_video, controls) in [
        (app("    text \"Hello\"\n"), false, false),
        (video(""), true, false),
        (video("controls=false"), true, false),
        (video("controls=true"), true, true),
        (video("controls=shown"), true, true),
    ] {
        for release in [false, true] {
            let selected = select_for_plan(&plan, &config, release);
            let linked = (selected.video, selected.video_controls);
            assert_eq!(linked, (has_video, controls));
            let (header, links) = emit_links(&selected);
            assert_eq!(links.contains("presentPlaybackControls"), controls);
            assert_eq!(links.contains(stub), has_video && !controls);
            // Hello and every other plan without a video name none of the player.
            assert_eq!(links.contains("SceneVideoView"), has_video);
            assert!(!header.contains("AVKit") && !links.contains("AVKit"));
        }
    }

    // A video without controls compiles no reference to AVKit.
    let player = include_str!("../swift/VideoView.swift");
    assert!(!player.contains("import AVKit") && !player.contains("AVPlayerView"));
    assert!(include_str!("../swift/VideoControls.swift").contains("import AVKit"));
}

#[test]
fn seeded_origin_products_refuse_video_controls_at_their_bindings() {
    let dir = tempfile::tempdir().unwrap();
    for (props, requested) in [
        ("", false),
        ("controls=false", false),
        ("controls=true", true),
        ("controls=shown", true),
    ] {
        let mixed = app(&format!(
            r#"    column:
      audio "https://media.example/clip.mp3" controls=true
      video "https://media.example/clip.mp4" {props} width=320 height=180
"#
        ));
        for (plan, has_audio) in [(video(props), false), (mixed, true)] {
            assert_eq!(
                exact_core_link::plan_uses_video_controls(&plan),
                requested,
                "{props}"
            );
            let refusals = admit_plan(&plan, dir.path(), true)
                .err()
                .unwrap_or_default();
            assert_eq!(
                refusals
                    .iter()
                    .any(|r| r.key.as_deref() == Some("node.Audio")),
                has_audio,
                "{props}: {refusals:?}"
            );
            let refusal = refusals.iter().find(|r| r.key.as_deref() == Some(REFUSAL));
            assert_eq!(refusal.is_some(), requested, "{props}: {refusals:?}");
            if let Some(refusal) = refusal {
                assert_eq!(refusal.sites.len(), 1, "{props}");
                assert!(refusal
                    .guidance
                    .as_deref()
                    .unwrap()
                    .contains("controls=false"));
            }
            // Standalone products have no Origin restriction, even when audio is refused.
            let standalone = admit_plan(&plan, dir.path(), false)
                .err()
                .unwrap_or_default();
            assert!(standalone.iter().all(|r| r.key.as_deref() != Some(REFUSAL)));
        }
    }
}
