use super::{finding, finding_sites, run};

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
