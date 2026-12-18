use super::*;

#[test]
fn state_literals_check_list_order_and_explicit_options() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state items = ["bar", "baz"]
  state x: number? = some(5)
  state plain = 5
  state empty: number? = none
  state scores = [some(-2), some(3)]
  view:
    text "Test"
"#,
    )
    .unwrap();
    let file = "app.test.contract";
    let script = r#"test "literals":
  expect state items == ["bar", "baz"]
  expect state x == some(5)
  expect state x == 5
  expect state scores == [some(-2), some(3)]
  expect state items in [] ["bar", "baz"]
  expect state x in none some(5)
  expect state x in some(1) 5
"#;
    std::fs::write(dir.0.join(file), script).unwrap();
    let outcome = exact_test(&dir.0, file);
    assert_eq!(outcome.text, "1 tests, 0 failed", "{:?}", outcome.findings);

    let wrong = [
        r#"items == ["baz", "bar"]"#,
        r#"items == ["bar"]"#,
        r#"items == ["bar", "baz", "extra"]"#,
        "plain == some(5)",
        "empty == some(5)",
        "x == some(4)",
        "scores == [-2, some(3)]",
        "scores == [some(-2), none]",
        "items in [] [true]",
        "plain in none some(5)",
    ];
    let mut source = String::from("test \"mismatches\":\n");
    for condition in wrong {
        source.push_str(&format!("  expect state {condition}\n"));
    }
    std::fs::write(dir.0.join(file), source).unwrap();
    let failed = failures(&exact_test(&dir.0, file));
    assert_eq!(failed[0].1.len(), wrong.len(), "{failed:?}");
    let messages = &failed[0].1;
    assert!(
        messages[0].contains(r#"index 0: expected "baz", got "bar""#),
        "{messages:?}"
    );
    assert!(messages[1].contains("got a list of length 2"));
    assert!(messages[3].contains("expected == some(5), got 5"));
    assert!(messages[5].contains("expected == some(4), got some(5)"));
    assert!(messages[6].contains("index 0: expected -2, got some(-2)"));
}
