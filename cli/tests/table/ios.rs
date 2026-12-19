use super::{finding, finding_sites, run};

#[test]
fn intersect_refusal_points_to_an_admitted_list_edge() {
    let source = r#"component App:
  state count = 10
  action loadMore:
    count = min(count + 10, 50)
  view:
    list virtualized=true height=200 estimated-item-height=44:
      for i in range(min(count, 50)) key=i:
        text `Row ${i}` height=44 intersect=loadMore
"#;
    let (web, _) = run(
        "exact check web",
        &[
            (
                "app.json",
                br#"{"app":{"id":"com.example.feed","name":"Feed"}}"#,
            ),
            ("app.contract", source.as_bytes()),
        ],
    );
    assert_eq!(web.exit_code, 0, "{:?}", web.findings);
    let (ios, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    let key = "handlers.event.intersect";
    assert_eq!(ios.exit_code, 1);
    assert_eq!(finding_sites(&ios, key), [("app.contract", 8)]);
    let error = finding(&ios, key).unwrap();
    let hint = error.expected.as_deref().expect("intersect repair");
    for term in ["`reachend=`", "`list virtualized=true`", "`scroll=`"] {
        assert!(hint.contains(term), "{error:?}");
    }
    let fixed = source
        .replace(" intersect=loadMore", "")
        .replace("list virtualized", "list reachend=loadMore virtualized");
    let offsets = r#"component App:
  state top = 0
  action moved(x: number, y: number):
    top = y
  view:
    scroll height=200 scroll=moved:
      text `Offset ${top}` height=600
"#;
    for repair in [fixed.as_str(), offsets] {
        let (ios, _) = run("exact check ios", &[("app.contract", repair.as_bytes())]);
        assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
    }
}

#[test]
fn module_refusal_names_only_unlinked_calls_and_explains_the_repair() {
    let entry = br#"use PhotoAsset, pickMedia as attach from "@exact/photos"
use scheduleLocal from "@exact/notifications"
use writeText from "@exact/clipboard"
component Recorder:
  mutation saved as shape PhotoAsset[]
  action record:
    writeText(text="Recording")
    send saved = attach()
    scheduleLocal(id="meal", title="Log a meal")
  view:
    button "Record" press=record
"#;
    let manifest = br#"{
      "app": {"id": "com.example.sample", "name": "Sample"},
      "host": {"ios": {}},
      "packages": ["@exact/photos", "@exact/notifications", "@exact/clipboard"],
      "grants": ["notifications.deliver", "clipboard.write"]
    }"#;
    let (out, _) = run(
        "exact check ios",
        &[("app.json", manifest), ("app.contract", entry)],
    );
    assert_eq!(out.exit_code, 1);
    assert_eq!(
        finding_sites(&out, "modules.send"),
        [("app.contract", 8), ("app.contract", 9)]
    );
    let d = finding(&out, "modules.send").unwrap();
    assert_eq!(out.result["errors"], 1);
    let consequences: Vec<_> = d
        .consequences
        .iter()
        .map(|c| c.actual.as_deref().unwrap())
        .collect();
    assert_eq!(
        consequences,
        [
            "command.scheduleLocal",
            "completion.modules",
            "send.modules"
        ]
    );
    for detail in [
        "no linked provider",
        "`pickMedia` from `@exact/photos`",
        "`scheduleLocal` from `@exact/notifications`",
    ] {
        assert!(d.message.contains(detail), "{d:?}");
    }
    assert!(!d.message.contains("clipboard"));
    let repair = d.expected.as_deref().unwrap();
    assert!(repair.contains("exact module new") && repair.contains("modules/<slug>/ios/"));
    let exact_diag::Action::Command { argv } = &d.fixes[0].action else {
        panic!("expected module help in {d:?}");
    };
    assert_eq!(argv, &["exact", "help", "module"]);
}

#[test]
fn names_the_refused_touch_action_and_admits_each_literal_repair() {
    let source = r#"component App:
  view:
    row touch-action="pan-left pan-y":
      text "Entry"
"#;
    let files = [("app.contract", source.as_bytes())];
    let (out, _) = run("exact check ios", &files);
    assert_eq!(out.exit_code, 1);
    let [error] = out.findings.as_slice() else {
        panic!("{:?}", out.findings)
    };
    let range = error.range.as_ref().unwrap();
    assert_eq!(
        (range.file.as_str(), range.line, range.column),
        ("app.contract", 3, 9)
    );
    assert_eq!(&source[range.start..range.end], "touch-action");
    assert_eq!(
        error.actual.as_deref(),
        Some("host.ios.node.0.style.touch_action")
    );
    assert!(
        error.message.contains(r#"touch-action="pan-left pan-y""#),
        "{error:?}"
    );
    let repair = error.expected.as_deref().unwrap();
    for value in ["auto", "none", "pan-x", "pan-y"] {
        assert!(repair.contains(value), "{repair}");
        let fixed = source.replace("pan-left pan-y", value);
        let (out, _) = run("exact check ios", &[("app.contract", fixed.as_bytes())]);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    }
    let (plan, _) = run("exact build ios --plan", &files);
    let reasons = plan.result["native_reasons"].as_array().unwrap();
    let reason = reasons
        .iter()
        .find(|r| r["kind"] == "uikit_style_unsupported")
        .unwrap();
    let detail = reason["detail"].as_str().unwrap();
    assert!(detail.contains("app.contract:3:9"), "{detail}");
    assert!(
        detail.contains(&error.message) && detail.contains(repair),
        "{detail}"
    );
}

#[test]
fn refused_touch_action_keeps_the_controls_own_error() {
    let app = br#"component App:
  view:
    input type="time" step="30" touch-action="pan-left pan-y" aria-label="Time"
"#;
    let (out, _) = run("exact check ios", &[("app.contract", app)]);
    assert!(finding(&out, "host.ios.node.0.style.touch_action").is_some());
    assert!(finding(&out, "host.ios.time-precision").is_some());
}

#[test]
fn distinguishes_computed_touch_action_from_other_computed_styles() {
    let source = r#"component App:
  state active = false
  state custom = "visible"
  view:
    column:
      row touch-action=(active ? "auto" : "pan-left pan-y")
      row touch-action="pan-y"
"#;
    let overflow = r#"      row overflow-x=(active ? "hidden" : custom)"#;
    let mixed = format!("{source}{overflow}\n");
    let (out, _) = run("exact check ios", &[("app.contract", mixed.as_bytes())]);
    let key = "host.ios.node.1.style.touch_action";
    let refusal = finding(&out, key).unwrap();
    for choice in ["auto", "pan-left pan-y"] {
        assert!(refusal.message.contains(choice), "{refusal:?}");
    }
    assert!(refusal.expected.as_deref().unwrap().contains("literal"));
    assert_eq!(finding_sites(&out, key), [("app.contract", 6)]);
    assert_eq!(
        finding_sites(&out, "style-binding.computed"),
        [("app.contract", 8)]
    );
    assert_eq!(out.result["errors"], 2);
    let (single, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    assert_eq!(single.result["errors"], 1);
    assert!(finding(&single, key).is_some());
}

#[test]
fn stateless_fetch_grant_is_one_warning_for_checks_and_mobile_builds() {
    let contract = b"component App:\n  resource answer = probe() as shape string else empty()\n  view:\n    text answer\n";
    let entry = br#"export function probe() { return typeof fetch; }
export const grants = "net.fetch https://api.example.test";"#;
    let files: super::Files = &[("app.contract", contract), ("app.ts", entry)];
    for cmd in [
        "exact check",
        "exact check ios",
        "exact check android",
        "exact build ios --plan",
        "exact build android --plan",
    ] {
        let (out, _) = run(cmd, files);
        assert_eq!(out.exit_code, 0, "{cmd}: {:?}", out.findings);
        assert_eq!(out.findings.len(), 1, "{cmd}: {:?}", out.findings);
        assert_eq!(out.findings[0].id, "check.warning");
        assert_eq!(
            finding_sites(&out, "[grant-stateless-fetch]"),
            [("app.ts", 2)]
        );
    }
    let (strict, _) = run("exact build ios --plan --strict", files);
    assert_eq!(strict.exit_code, 1);
    assert_eq!(strict.findings[0].id, "check.warning");
    let plain = b"component App:\n  view:\n    text \"Ready\"\n";
    let (out, _) = run("exact check ios", &[("app.contract", plain), files[1]]);
    assert!(out.findings.is_empty(), "{:?}", out.findings);
}
