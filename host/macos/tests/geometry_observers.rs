use exact_macos::{
    admit::admit_plan,
    build::{emit_links, preview_recipe_args},
    MacosAppConfig,
};

fn geometry_plan(attrs: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        r#"component App:
  state value = 0
  action measure(w: number, h: number):
    value = w + h
  action see(e: IntersectionObserverEntry):
    value = e.intersectionRatio
  view:
    column width=200 height=60 {attrs}
"#
    ))
    .unwrap()
}

#[test]
fn seeded_geometry_links_follow_handlers_only() {
    let app = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("geometry");
    for (attrs, observed) in [
        ("", false),
        ("resize=measure", true),
        ("intersect=see", true),
        ("resize=measure intersect=see", true),
    ] {
        let plan = geometry_plan(attrs);
        admit_plan(&plan, app.path(), false).unwrap();
        let (mut selected, args) = preview_recipe_args(&plan, &config, true).unwrap();
        assert_eq!(
            args.iter().any(|a| a.contains("exact_geometry_observers")),
            observed
        );
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("final class MacGeometryObservers"), observed);
        assert_eq!(links.contains("let geometryObservers ="), observed);
        assert_eq!(links.contains("func geometryCanDefer("), observed);
        if observed {
            selected.worker_engine = false;
            selected.archive_plan.geometry_observers = false;
            let (_, disabled) = emit_links(&selected);
            assert!(!disabled.contains("EXACT_GEOMETRY_"));
            selected.archive_plan.geometry_observers = true;
            selected.worker_engine = true;
            let (_, worker) = emit_links(&selected);
            assert!(worker.contains(
                "geometryCanDefer(_ scene: Snapshot) -> Bool { scene.authority != nil }"
            ));
            selected.worker_engine = false;
            selected.origin = true;
            let (_, origin) = emit_links(&selected);
            assert!(origin.contains("geometryCanDefer(_ scene: Snapshot) -> Bool { false }"));
        }
        assert_eq!(
            links.contains("typealias SessionViewBase = NSView"),
            !observed
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_samples_only_live_mounts_and_owning_clips() {
    let plan = geometry_plan("resize=measure intersect=see");
    let mut config = MacosAppConfig::defaults_for("geometry");
    config.worker_engine = false;
    let selected = exact_macos::build::select_for_plan(&plan, &config, true);
    let (_, links) = emit_links(&selected);
    let bridge = [
        "private func postShownInput(",
        "func postAppNativeEvent(",
        "func postAppNativeEventWithRequest(",
    ]
    .into_iter()
    .map(|name| {
        let start = links.find(name).unwrap();
        links[start..].split_inclusive("\n}").next().unwrap()
    })
    .collect::<Vec<_>>()
    .join("\n");
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    let header = dir.path().join("Scene.h");
    std::fs::write(
        &header,
        format!(
            "#define EXACT_GEOMETRY_OBSERVERS 1\n{}",
            exact_scene::NATIVE_C_HEADER
        ),
    )
    .unwrap();
    std::fs::write(
        &source,
        [
            include_str!("../swift/GeometryObservers.swift"),
            &bridge,
            include_str!("GeometryObservers.swift"),
        ]
        .join("\n"),
    )
    .unwrap();
    let result = std::process::Command::new("xcrun")
        .args(["swift", "-import-objc-header"])
        .arg(header)
        .arg(source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
