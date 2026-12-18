use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: finite and keyed control targets publish"]
fn finite_and_keyed_control_targets_publish() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/web-fixture/dynamic-controls");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    assert!(
        html.contains("aria-controls=") && html.contains("pane-north"),
        "finite control targets are published"
    );
    if let Some(path) = std::env::var_os("EXACT_CONTROLS_PAGE") {
        std::fs::write(path, html).unwrap();
    }
}

#[test]
fn unbounded_control_targets_are_refused_by_name() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/web-fixture/dynamic-controls/app.json"),
    )
    .unwrap();
    let original = include_str!("../../apps/web-fixture/dynamic-controls/app.contract");
    let state = "  state south = false";
    let view = "\n  view:\n    column:\n";
    let reference = "aria-controls=(south ? \"pane-south\" : \"pane-north\")";
    for anchor in [state, view, reference] {
        assert_eq!(original.matches(anchor).count(), 1);
    }
    let source = original
        .replacen(state, "  state south = false\n  state target = \"pane-north\"", 1)
        .replacen(
            view,
            "\n  action aim(value: string):\n    target = value\n  view:\n    column:\n      input aria-label=\"Target ID\" input=aim\n",
            1,
        )
        .replacen(reference, "aria-controls=target", 1);
    std::fs::write(temp.path().join("app.contract"), source).unwrap();
    for development in [false, true] {
        let out = temp
            .path()
            .join(if development { "dev" } else { "release" });
        let result = build(&Build {
            app: temp.path().into(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.message.contains("id reference is not constant")),
            "{:?}",
            result.findings
        );
        assert!(!out.exists());
    }
}

#[test]
fn tab_buttons_reference_unique_panels_in_a_separate_router_loop() {
    let source = r#"routes nav:
  tab home "/"
  tab saved "/saved"
component App:
  action pick(name: string):
    nav = select(nav, name)
  view:
    main navigationKey=`${top(nav).id}`:
      for panel in nav.tabs key=panel.name:
        column role="tabpanel" id=`pane-${panel.name}`:
          for entry in panel.stack key=entry.id:
            column navigationKey=`${entry.id}`:
              text entry.name
      row role="tablist" appearance="none":
        for tab in nav.tabs key=tab.name:
          button tab.name role="tab" aria-controls=`pane-${tab.name}` aria-selected=(nav.tab == tab.name) press=pick(tab.name)
"#;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/web-fixture/dynamic-controls/app.json"),
    )
    .unwrap();
    let publish = |source: &str, out: &str| {
        std::fs::write(app.join("app.contract"), source).unwrap();
        build(&Build {
            app: app.into(),
            out: app.join(out),
            development: false,
            fragment: None,
        })
    };
    let result = publish(source, "site");
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(app.join("site/index.html")).unwrap();
    for name in ["home", "saved"] {
        for attribute in ["aria-controls", "id"] {
            let value = format!(r#" {attribute}="pane-{name}""#);
            assert_eq!(html.matches(&value).count(), 1, "{value}");
        }
    }

    for invalid in [
        source.replace(
            "tab in nav.tabs",
            "tab in nav.tabs.filter(t => t.name == nav.tab)",
        ),
        source.replace(
            "panel in nav.tabs",
            "panel in nav.tabs.filter(t => t.name == nav.tab)",
        ),
        source.replace("key=tab.name", "key=tab.name.toLowerCase()"),
        format!("{source}      text \"Duplicate\" id=\"pane-saved\"\n"),
        format!("{source}      text \"Changing\" id=`pane-${{nav.tab}}`\n"),
    ] {
        let result = publish(&invalid, "refused");
        assert_ne!(result.exit_code, 0, "{invalid}");
        assert!(
            result
                .findings
                .iter()
                .any(|d| d.message.contains("id reference")),
            "{:?}",
            result.findings
        );
        assert!(!app.join("refused").exists());
    }
}
