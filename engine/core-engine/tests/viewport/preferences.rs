use super::*;
use exact_engine_api::InsetViewport;

#[test]
fn preferences_change_without_a_resize_and_survive_geometry_only_updates() {
    let plan = compile(
        r#"
type Prefs = {
  prefersColorScheme: string,
  prefersReducedMotion: bool,
  prefersReducedTransparency: bool,
  prefersContrast: string,
}
component App:
  resource p = exactViewport() as shape Prefs
  view:
    text `${p.prefersColorScheme}:${p.prefersReducedMotion}:${p.prefersReducedTransparency}:${p.prefersContrast}` testId="facts"
"#,
    );
    let mut sample = sample_at(390., 844.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    // The host samples preferences before the first revision.
    sample.preferences = 16 | 1;
    assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(
        node_text(&mut engine, &scene, "facts"),
        "dark:true:false:no-preference"
    );
    assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
    for (bits, expected) in [
        (2 | 4, "light:false:true:more"),
        (16 | 8, "dark:false:false:less"),
        (1 | 2 | 4 | 8, "light:true:true:custom"),
        (0, "light:false:false:no-preference"),
    ] {
        sample.preferences = bits;
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "facts"), expected);
        assert_eq!(engine.viewport_sample(), sample);
        assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
        sample.safe_area.top += 1.;
        let _ = engine.resize_with_insets(sample.viewport(), sample.safe_area);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "facts"), expected);
        assert_eq!(engine.viewport_sample().preferences, bits);
    }
}

#[test]
fn arrangement_availability_follows_the_linked_host_across_preference_changes() {
    let plan = compile(
        r#"
type Viewport = { arrangementAvailable: bool, prefersReducedMotion: bool }
component App:
  resource p = exactViewport() as shape Viewport
  view:
    text `${p.arrangementAvailable}:${p.prefersReducedMotion}` testId="available"
"#,
    );
    let mut sample = sample_at(951., 669.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (bits, expected) in [
        (0, "false:false"),
        (1 << 31, "true:false"),
        (1 << 31 | 1, "true:true"),
        (1, "false:true"),
    ] {
        sample.preferences = bits;
        let _ = engine.resize_with_sample(sample);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "available"), expected);
        assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
    }
}

#[test]
fn screen_reader_tracks_host_changes_without_a_resize() {
    let plan = compile(
        r#"
type Prefs = { screenReader: string }
component App:
  resource p = exactViewport() as shape Prefs
  view:
    text p.screenReader testId="reader"
"#,
    );
    let mut sample = sample_at(390., 844.);
    let mut engine = CoreEngine::new(&plan, 1, host(sample.viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "reader"), "unknown");
    for (bits, expected) in [(1 << 17, "off"), (3 << 17, "on"), (1 << 17, "off")] {
        sample.preferences = bits;
        assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_text(&mut engine, &scene, "reader"), expected);
        assert_eq!(engine.resize_with_sample(sample), Verdict::Idle);
    }
}
