//! Authored pointer inputs that require a host.

#[test]
fn drag_targets_receive_distinct_offers_and_refusal_expectations() {
    let cases = contract::tests(r#"test "transfer"
  tap "row" dragenter item "x-exact/card" "42"
  tap "row" drop file "A.jpg" text "Fuji" url "https://example.org" item "x-exact/card" "42" item "x-exact/card" "43" refused
  tap "row" drop text "Fuji"
"#).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&cases)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op":"tap","target":"row","form":"dragenter","files":[],"items":[{"type":"x-exact/card","data":"42"}],"line":2},
            {"op":"tap","target":"row","form":"drop","files":["A.jpg"],"items":[{"type":"x-exact/card","data":"42"},{"type":"x-exact/card","data":"43"}],"url":"https://example.org","text":"Fuji","refused":true,"line":3},
            {"op":"tap","target":"row","form":"drop","files":[],"text":"Fuji","line":4}
        ])
    );
    for bad in [
        "drop",
        "drop refused",
        "drop file \"\"",
        "dragenter item \"a\"",
        "dragenter text \"A\" refused",
        "drop text \"A\" text \"B\"",
    ] {
        assert!(
            contract::tests(&format!("test \"bad\"\n  tap \"row\" {bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn drag_path_checks_each_position_before_releasing() {
    let cases = contract::tests(r#"test "reverse"
  tap "card" drag 20 0 mouse over 40 during "state" "expect state gap == \"a\"" then -30 0 hold 25 during "expect tree has \"b\"" then 10 0 over 50
"#).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&cases)).unwrap();
    let drag = &json[0]["steps"][0];
    assert_eq!(
        drag["during"],
        serde_json::json!(["state",{"op":"expect-state","name":"gap","comparison":"equal","value":"a","line":2}])
    );
    assert_eq!(
        drag["path"],
        serde_json::json!([
            {"dx":-30,"dy":0,"hold":25,"during":[{"op":"expect-tree","target":"b","present":true,"line":2}]},
            {"dx":10,"dy":0,"over":50}
        ])
    );
    for bad in [
        "then",
        "then 1 2 press 5",
        "then 1 2 over 5 over 6",
        "during \"expect state n == 1 tap a\"",
        "during \"expect state n == 1\\ntap a\"",
    ] {
        assert!(
            contract::tests(&format!("test \"bad\"\n  tap \"card\" drag 1 2 {bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn press_at_preserves_the_point_inside_the_target() {
    let cases = contract::tests("test \"back\" on ios\n  tap \"app\" at 903 148\n").unwrap();
    assert!(matches!(
        &cases[0].steps[0],
        contract_syntax::Step::Tap {
            form: contract_syntax::TapForm::PressAt(..),
            ..
        }
    ));
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&cases)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op":"tap","target":"app","form":"press","at":[903,148],"line":2})
    );
    for bad in ["at 903", "at 903 148 at 1 2", "modifiers \"Shift\" at 1 2"] {
        assert!(
            contract::tests(&format!("test \"bad\"\n  tap \"app\" {bad}\n")).is_err(),
            "{bad}"
        );
    }
}
