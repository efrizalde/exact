use exact_static_web::{build_with_cold_entries, Build, ColdEntries};
use std::path::PathBuf;

const REGION_VIEW: &str = r#"routes nav:
  catalogue "/" render=build
  item "/items/:id" render=request
component App:
  state marks = 0
  action mark:
    marks = marks + 1
  view:
    column:
      button press=mark testId="mark":
        text "Mark"
      text marks.toString() testId="marked"
"#;
const REGION_LINK: &str = r#"      if top(nav).name == "catalogue":
        link href=path("item", "one") testId="open":
          text "Open item"
      else:
        text "Item" testId="item"
"#;

#[test]
fn cold_scroll_publications() {
    let source = include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract");
    let covered = "            if visit.name == \"other\" && marks != 0:\n";
    assert_eq!(source.matches(covered).count(), 1);
    let (small, _) = source.split_once(covered).unwrap();
    let anchor = "      link href=\"/other\" testId=\"away\"";
    assert_eq!(source.matches(anchor).count(), 1);
    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var_os("EXACT_COLD_SCROLL_OUTPUT")
        .map_or_else(|| temp.path().join("published"), PathBuf::from);
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/web-fixture/delivery-turn/startup/app.json"),
    )
    .unwrap();
    for (target, view) in [
        (
            "pane",
            concat!(
                "      scroll height=80 width=\"100%\" overflow-y=\"auto\" testId=\"scroll-port\":\n",
                "        box height=320 flex-shrink=0 background-color=\"red\"\n",
                "        box height=900 flex-shrink=0 background-color=\"blue\"\n",
            ),
        ),
        (
            "window",
            concat!(
                "      box height=320 flex-shrink=0 background-color=\"red\" testId=\"scroll-port\"\n",
                "      box height=900 flex-shrink=0 background-color=\"blue\"\n",
            ),
        ),
    ] {
        for (shape, authored) in [("inline", small), ("deferred", source)] {
            std::fs::write(app.join("app.contract"), authored.replacen(anchor, &(view.to_owned() + anchor), 1))
                .unwrap();
            let dest = out.join(target).join(shape);
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: dest.clone(),
                development: false,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{target} {shape}: {:?}", result.findings);
            let html = std::fs::read_to_string(dest.join("index.html")).unwrap();
            assert_eq!(html.contains("function startupBoundary("), shape == "deferred");
            assert_eq!(html.contains("function routeScrollRestore("), target == "pane");
        }
        std::fs::write(app.join("app.contract"), format!("{REGION_VIEW}{view}{REGION_LINK}"))
            .unwrap();
        for (shape, policy) in [
            ("region-full", ColdEntries::Full),
            ("region-deferred", ColdEntries::Automatic),
        ] {
            let dest = out.join(target).join(shape);
            let result = build_with_cold_entries(
                &Build {
                    app: app.clone(),
                    out: dest.clone(),
                    development: false,
                    fragment: None,
                },
                policy,
            );
            assert_eq!(result.exit_code, 0, "{target} {shape}: {:?}", result.findings);
            let continuation = &result.result["regions"]["continuation"];
            assert_eq!(continuation.is_string(), shape == "region-deferred");
            let html = std::fs::read_to_string(dest.join("index.html")).unwrap();
            assert_eq!(html.contains("function routeScrollRestore("), target == "pane" && shape == "region-full");
            if let Some(path) = continuation.as_str() {
                assert!(html.contains(path));
                assert_eq!(
                    std::fs::read_to_string(dest.join(&path[1..]))
                        .unwrap()
                        .contains("function routeScrollRestore("),
                    target == "pane"
                );
            }
        }
    }
}
