use super::android_open_url;
use std::path::Path;

#[test]
fn origins_and_canvas_elements_cannot_request_the_hybrid_url_bridge() {
    let source = r#"component App:
  action go:
    openURL("app-settings:")
  view:
    column:
      button press=go:
        text "Settings"
"#;
    let plan = contract::compile(source).unwrap();
    let canvas = contract::compile(&format!(
        "{source}      canvas surface=rectangle(20) width=40 height=32\n"
    ))
    .unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello");
    assert_eq!(android_open_url(&plan, &app, false).unwrap(), Some(vec![]));
    assert_eq!(
        android_open_url(&plan, &app, true).unwrap_err().0,
        "command.openURL"
    );
    assert_eq!(
        android_open_url(&canvas, &app, false).unwrap_err().0,
        "command.openURL"
    );
}

#[test]
fn android_canvas_links_refuse_open_url_without_the_bridge() {
    let canvas = Some(super::NativeTarget {
        host: exact_core_plan::AdmissionHost::AndroidCanvas,
        scene_admission: None,
    });
    let emit = |body: &str| {
        let plan = contract::compile(&format!(
            "component App:\n  state n = 0\n  action go:\n    {body}\n  view:\n    button press=go:\n      text \"Open\"\n"
        ))
        .unwrap();
        super::emit_for(&plan, false, false, false, canvas, false, false).map(|(links, _)| links)
    };
    // The same button and action without openURL emits, so only the command decides.
    let drain = |links: &str| {
        let mask = links
            .lines()
            .find_map(|line| line.trim().strip_prefix("property_mask: "))
            .unwrap()
            .trim_end_matches(',')
            .parse::<u32>()
            .unwrap();
        mask & exact_core_plan::HOST_COMMANDS != 0
    };
    assert!(!drain(&emit("n = n + 1").unwrap()));
    let open = emit("openURL(\"https://example.com\")");
    if exact_core_plan::ANDROID_URL_BRIDGE {
        assert!(drain(&open.unwrap()));
    } else {
        let reason = open.unwrap_err();
        assert!(reason.contains("openURL"), "{reason}");
    }
}
