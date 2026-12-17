//! `expect refusal` steps must stop differential delivery explicitly rather than
//! executing as plain accepted `tap` or `type` steps.

use contract_difftest::script::scripted;

const APP: &str = r#"component App:
  state n = 0
  state name = "old"
  action bump:
    n = n + 1
  action rename(v: string):
    name = v
  view:
    column:
      button "Bump" press=bump testId="bump"
      input value=name input=rename aria-label="Name" testId="name"
"#;

#[test]
fn expect_refusal_steps_stop_differential_delivery_instead_of_delivering_plain_events() {
    for (step, kind) in [
        ("tap \"bump\" expect refusal", "tap refusal"),
        ("tap \"bump\" contextmenu expect refusal", "tap refusal"),
        ("type \"name\" \"new\" expect refusal", "type refusal"),
        (
            "type \"name\" \"new\" append expect refusal",
            "type refusal",
        ),
    ] {
        let source = format!("{APP}\ntest \"refusal\"\n  {step}\n  tap \"bump\"\n");
        let s = scripted("test", &source, None).unwrap().remove(0);
        assert_eq!(s.delivery.taken, 0, "{step}");
        assert!(s.case.events.is_empty(), "{step}");
        let stopped = s
            .delivery
            .stopped
            .as_ref()
            .unwrap_or_else(|| panic!("{step} must stop delivery, not report WHOLE"));
        assert_eq!(stopped.1, kind, "{step}");
        assert!(
            stopped
                .2
                .contains("not delivered by the synchronous oracle"),
            "{step}: {:?}",
            stopped
        );
    }
}
