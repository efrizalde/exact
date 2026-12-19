use super::{build_app, fs, probe_texts, release_in, run_with_probe, workspace_root};
use exact_macos::{build::select_for_plan, MacosAppConfig};

#[test]
#[ignore = "builds and launches a release AppKit observer window"]
fn callbacks_reach_the_displayed_window() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("app.contract"),
        r#"component Geometry:
  state size = ""
  state visibility = ""
  state hidden = ""
  action measure(w: number, h: number):
    setPageZoom(1.25)
    size = `${w}x${h}`
  action see(e: IntersectionObserverEntry):
    visibility = e.isIntersecting ? `inside ${e.intersectionRatio}` : "outside"
  action checkHidden(e: IntersectionObserverEntry):
    hidden = e.isIntersecting ? "inside" : `outside ${e.intersectionRatio}`
  view:
    column:
      view width=120 height=32 box-sizing="border-box" padding=4 resize=measure intersect=see
      view display="none" width=120 height=32 intersect=checkHidden
      text `${size} ${visibility} ${hidden}`
"#,
    )
    .unwrap();
    let options = release_in(workspace_root().join("target/macos-geometry"));
    let app = build_app(root, &options).unwrap();
    let probe = run_with_probe(&app.executable, &root.join("geometry.json"));
    assert_eq!(probe_texts(&probe), ["112x24 inside 1 outside 0"]);
}

#[test]
#[ignore = "builds and launches a release AppKit list window"]
fn probe_waits_for_visible_and_clipped_rows_on_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = r#"component ListGeometry:
  state rows = range(80)
  state size = ""
  state inside = ""
  state outside = ""
  action measure(w: number, h: number):
    size = `${w}x${h}`
  action see(i: number, e: IntersectionObserverEntry):
    if i == 0:
      inside = e.isIntersecting ? `in ${e.intersectionRatio}` : "out"
    if i == 6:
      outside = e.isIntersecting ? "in" : "out"
  view:
    column width="100%" height="100%":
      view width=120 height=32 box-sizing="border-box" padding=4 resize=measure
      text `${size} ${inside} ${outside}`
      list virtualized=true width="100%" height=200 estimated-item-height=40:
        for i in rows key=i:
          row height=40 width="100%" intersect=see(i):
            text `Row ${i}`
"#;
    fs::write(root.join("app.contract"), source).unwrap();
    let plan = contract::compile(source).unwrap();
    let selected = select_for_plan(&plan, &MacosAppConfig::load(root).unwrap(), true);
    assert!(selected.worker_engine);
    let options = release_in(workspace_root().join("target/macos-list-geometry"));
    let app = build_app(root, &options).unwrap();
    let probe = run_with_probe(&app.executable, &root.join("geometry.json"));
    assert_eq!(probe_texts(&probe)[0], "112x24 in 1 out");
}
