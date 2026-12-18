//! LLP 1017 P7: `test` blocks parse to the agent's steps and print as JSON
//! the driver reads (`scripts/agent.mjs --test`).

use contract_syntax::{Expr, Step, TapForm};

#[test]
fn a_test_block_parses_to_the_eight_operations_and_expects() {
    let src = "test \"login\"\n  tap \"title\"\n  type \"who\" \"guest\"\n  type \"password\" key \"Enter\"\n  clock settle\n  clock +500\n  clock +250 real\n  screenshot \"after.png\"\n  expect tree has \"login-error\"\n  expect tree missing \"signed-in\"\n  expect text \"login-error\" == \"Wrong password\"\n  expect state password == \"\"\n  expect state attempt == 1\n  expect state ok == false\n  expect state picked == none\n  expect state tags == []\n";
    let tests = contract::tests(src).unwrap();
    assert_eq!(tests.len(), 1);
    let t = &tests[0];
    assert_eq!(t.name, "login");
    assert_eq!(t.steps.len(), 15);
    assert!(
        matches!(&t.steps[0], Step::Tap { target, form: TapForm::Press, .. } if target == "title")
    );
    assert!(matches!(&t.steps[2], Step::Key { key, .. } if key == "Enter"));
    assert!(matches!(&t.steps[4], Step::Clock { arg, .. } if arg == "+500"));
    assert!(matches!(&t.steps[5], Step::Clock { arg, .. } if arg == "+250 real"));
    assert!(matches!(
        &t.steps[8],
        Step::ExpectTree { present: false, .. }
    ));
    assert!(matches!(&t.steps[9], Step::ExpectText { .. }));
    let json = contract::tests_json(&tests);
    assert!(json.starts_with("[{\"name\":\"login\",\"steps\":[{\"op\":\"tap\",\"target\":\"title\",\"form\":\"press\",\"line\":2}"), "{json}");
    assert!(
        json.contains("{\"op\":\"expect-state\",\"name\":\"attempt\",\"comparison\":\"equal\",\"value\":1,\"line\":13}"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"expect-state\",\"name\":\"picked\",\"comparison\":\"equal\",\"value\":null,\"line\":15}"),
        "{json}"
    );
    // `[]` is the empty list on the wire too, never `null`.
    assert!(
        json.contains("{\"op\":\"expect-state\",\"name\":\"tags\",\"comparison\":\"equal\",\"value\":[],\"line\":16}"),
        "{json}"
    );
    assert!(
        json.contains(
            "\"op\":\"expect-text\",\"target\":\"login-error\",\"value\":\"Wrong password\""
        ),
        "{json}"
    );
}

#[test]
fn a_test_traverses_browser_history() {
    let tests =
        contract::tests("test \"history\"\n  tap \"root\" history -1\n  tap \"root\" history 2\n")
            .unwrap();
    assert!(matches!(
        tests[0].steps[0],
        Step::Tap {
            form: TapForm::History(-1),
            ..
        }
    ));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(r#"{"op":"tap","target":"root","form":"history","history":-1,"line":2}"#),
        "{json}"
    );
    assert!(
        json.contains(r#""form":"history","history":2,"line":3"#),
        "{json}"
    );
    for delta in [
        "0",
        "1.5",
        "-0.5",
        "2147483648",
        "-2147483649",
        "1e20",
        "",
        "back",
    ] {
        let e = contract::tests(&format!(
            "test \"history\"\n  tap \"root\" history {delta}\n"
        ))
        .unwrap_err();
        assert_eq!(e.id, "syntax-expected-step", "{delta}: {e}");
        assert!(e.message.contains("history"), "{delta}: {e}");
    }
    for delta in [i32::MIN, i32::MAX] {
        assert!(contract::tests(&format!(
            "test \"history\"\n  tap \"root\" history {delta}\n"
        ))
        .is_ok());
    }
}

#[test]
fn a_step_that_is_not_an_operation_is_refused() {
    let e = contract::tests("test \"t\"\n  jump \"a\"\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  expect state n == 1 + 1\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
}

#[test]
fn expect_value_says_text_reads_a_controls_value() {
    let e = contract::tests("test \"t\"\n  expect value \"people\" == \"2\"\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step", "{e}");
    assert!(
        e.message.ends_with(
            "not `value`; `expect text` reads a control's value too (a checkbox with a `checked` binding reads `true` or `false`)"
        ),
        "{e}"
    );
}

#[test]
fn an_assertion_word_from_elsewhere_names_its_rewrite() {
    let refused = |src: &str| contract::tests(&format!("test \"t\"\n  {src}\n")).unwrap_err();
    let e = refused("expect tree lacks \"banner\"");
    assert_eq!(e.id, "syntax-expected-step", "{e}");
    assert!(
        e.message
            .contains("not `lacks`; for a node that is not there, write `expect tree missing"),
        "{e}"
    );
    let e = refused("expect tree contains \"banner\"");
    assert!(
        e.message
            .contains("not `contains`; it matches a testId only"),
        "{e}"
    );
    for src in [
        "expect text \"row\" contains \"UPS\"",
        "expect text \"row\" != \"UPS\"",
    ] {
        let e = refused(src);
        assert_eq!(e.id, "syntax-expected-step", "{e}");
        assert!(
            e.message
                .starts_with("`expect text` compares the whole text with `==`"),
            "{e}"
        );
        assert!(e.message.contains("descendants' joined"), "{e}");
    }
    assert!(contract::tests(
        "test \"t\"\n  expect tree missing \"banner\"\n  expect text \"row\" == \"UPS\"\n"
    )
    .is_ok());
}

#[test]
fn the_apps_tests_parse() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/caltrain/app.test.contract"
    ))
    .unwrap();
    let tests = contract::tests(&src).unwrap();
    assert_eq!(tests.len(), 3);
}

#[test]
fn a_test_drags_a_card_to_another_list() {
    // LLP 1094 D12: `drag to` ends at the other node's middle, or at a
    // point in its box.
    let src = "test \"board\"\n  tap \"grip-a1\" drag to \"list-b\" over 300\n  tap \"grip-a2\" drag to \"list-c\" at 10 -4 mouse hold 50\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(
        matches!(&t.steps[0], Step::Drag { to: Some((to, None)), over: Some(o), .. } if to == "list-b" && *o == 300.0)
    );
    assert!(
        matches!(&t.steps[1], Step::Drag { to: Some((to, Some((x, y)))), mouse: true, hold: Some(h), .. } if to == "list-c" && *x == 10.0 && *y == -4.0 && *h == 50.0)
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"drag\",\"target\":\"grip-a1\",\"to\":\"list-b\",\"over\":300,\"line\":2}"
        ),
        "{json}"
    );
    assert!(
        json.contains("\"to\":\"list-c\",\"at\":[10,-4],\"mouse\":true,\"hold\":50"),
        "{json}"
    );
    let e = contract::tests("test \"t\"\n  tap \"a\" drag to 3\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-string", "{e}");
}

#[test]
fn a_test_opts_into_dragging_to_the_keyboard() {
    let tests = contract::tests("test \"keyboard\"\n  tap \"transcript\" drag 0 300 hold 1000 into keyboard during \"state\"\n").unwrap();
    let json = contract::tests_json(&tests);
    assert!(json.contains("\"into\":\"keyboard\""), "{json}");
    assert!(json.contains("\"during\":[\"state\"]"), "{json}");
    for option in ["into screen", "into", "into keyboard into keyboard"] {
        assert!(
            contract::tests(&format!("test \"t\"\n  tap \"a\" drag 0 300 {option}\n")).is_err()
        );
    }
}

#[test]
fn a_test_drags_and_opens_at_its_size() {
    // a drag, as the driver's `tap … drag`, and the
    // viewport a test's session opens at, as its `--size`.
    let src = "test \"board\"\n  size 1280x800\n  tap \"card\" drag 300 -60 hold 100\n  tap \"card\" drag -4.5 0\n  tap \"row\" drag 0 -100 from 12 8 mouse over 300\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(
        matches!(&t.steps[0], Step::Size { width, height, .. } if *width == 1280.0 && *height == 800.0)
    );
    assert!(
        matches!(&t.steps[1], Step::Drag { dx, dy, hold: Some(h), press: None, .. } if *dx == 300.0 && *dy == -60.0 && *h == 100.0)
    );
    assert!(matches!(&t.steps[2], Step::Drag { dx, .. } if *dx == -4.5));
    // Where in the node it starts, and the left button.
    assert!(
        matches!(&t.steps[3], Step::Drag { from: Some((x, y)), mouse: true, over: Some(o), .. } if *x == 12.0 && *y == 8.0 && *o == 300.0)
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"size\",\"width\":1280,\"height\":800,\"line\":2}"),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"op\":\"drag\",\"target\":\"card\",\"dx\":300,\"dy\":-60,\"hold\":100,\"line\":3}"
        ),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"op\":\"drag\",\"target\":\"row\",\"dx\":0,\"dy\":-100,\"from\":[12,8],\"mouse\":true,\"over\":300,\"line\":5}"
        ),
        "{json}"
    );
    // The session opens at its size: a later `size` is refused, as is an
    // option given twice, or a size not written as the driver's flag is.
    let e = contract::tests("test \"t\"\n  tap \"a\"\n  size 800x600\n").unwrap_err();
    assert_eq!((e.id.as_str(), e.span.line), ("syntax-expected-step", 3));
    let e = contract::tests("test \"t\"\n  tap \"a\" drag 1 2 over 10 over 20\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  tap \"a\" drag 1 2 mouse mouse\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  size 800 600\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
}

#[test]
fn a_test_pinches_holds_a_key_and_indexes_state() {
    // Pinch, a key held on the virtual clock, a drag that holds,
    // `during`, a list index and a negative number.
    let src = "test \"play\"\n  tap \"chart\" pinch 2\n  tap \"map\" pinch 1.5 at 4 -2\n  type \"board\" key \"KeyW\" down\n  type \"board\" key \"KeyW\" up\n  type \"board\" key \"Space\" for 40\n  tap \"card\" drag 10 0 hold 100 during \"clock +500\"\n  expect state items.0 == -3\n  expect state song.patterns.0.rows.0 == 3\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(matches!(
        &t.steps[0],
        Step::Tap { form: TapForm::Pinch { scale, at: None }, .. } if *scale == 2.0
    ));
    assert!(matches!(
        &t.steps[1],
        Step::Tap { form: TapForm::Pinch { scale, at: Some((x, y)) }, .. } if *scale == 1.5 && *x == 4.0 && *y == -2.0
    ));
    assert!(matches!(
        &t.steps[2],
        Step::Key { key, phase: Some(p), duration: None, .. } if key == "KeyW" && p == "down"
    ));
    assert!(matches!(
        &t.steps[3],
        Step::Key { phase: Some(p), .. } if p == "up"
    ));
    assert!(matches!(
        &t.steps[4],
        Step::Key { key, phase: None, duration: Some(ms), .. } if key == "Space" && *ms == 40.0
    ));
    assert!(matches!(
        &t.steps[5],
        Step::Drag { hold: Some(h), during, .. } if *h == 100.0 && matches!(during.as_slice(), [contract_syntax::DuringOp::Read(s)] if s == "clock +500")
    ));
    assert!(matches!(
        &t.steps[6],
        Step::ExpectState { name, value: Expr::Number(n, _), .. } if name == "items.0" && *n == -3.0
    ));
    assert!(matches!(
        &t.steps[7],
        Step::ExpectState { name, .. } if name == "song.patterns.0.rows.0"
    ));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"tap\",\"target\":\"chart\",\"form\":\"pinch\",\"scale\":2,\"line\":2}"
        ),
        "{json}"
    );
    assert!(
        json.contains("\"form\":\"pinch\",\"scale\":1.5,\"at\":[4,-2]"),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"op\":\"key\",\"target\":\"board\",\"key\":\"KeyW\",\"phase\":\"down\",\"line\":4}"
        ),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"op\":\"key\",\"target\":\"board\",\"key\":\"Space\",\"for\":40,\"line\":6}"
        ),
        "{json}"
    );
    assert!(
        json.contains("\"hold\":100,\"during\":[\"clock +500\"]"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"expect-state\",\"name\":\"items.0\",\"comparison\":\"equal\",\"value\":-3,\"line\":8}"),
        "{json}"
    );
    // `pinch` is not a leftover word on the line (stocks: syntax-expected-newline).
    let e = contract::tests("test \"t\"\n  tap \"chart\" pinch\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  tap \"a\" drag 1 0 during \"clock +1\" hold 10\n")
        .unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  tap \"a\" drag 1 0 during \"tap b\"\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  type \"a\" key \"Space\" down for 10\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  expect state n == -1 + 2\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
}

#[test]
fn a_test_wheels_back_toward_the_start() {
    // Excord on macOS: a drag selects text there, so its scroll is the agent's wheel.
    let src =
        "test \"scroll\"\n  tap \"transcript\" wheel 0 -2500\n  tap \"strip\" wheel -4.5 30\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(matches!(
        &t.steps[0],
        Step::Tap { form: TapForm::Wheel { dx, dy }, .. } if *dx == 0.0 && *dy == -2500.0
    ));
    assert!(matches!(
        &t.steps[1],
        Step::Tap { form: TapForm::Wheel { dx, dy }, .. } if *dx == -4.5 && *dy == 30.0
    ));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"tap\",\"target\":\"transcript\",\"form\":\"wheel\",\"wheel\":[0,-2500],\"line\":2}"
        ),
        "{json}"
    );
    assert!(
        json.contains("\"form\":\"wheel\",\"wheel\":[-4.5,30]"),
        "{json}"
    );
    // Both deltas are required, and nothing follows them.
    let e = contract::tests("test \"t\"\n  tap \"a\" wheel 0\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-step");
    let e = contract::tests("test \"t\"\n  tap \"a\" wheel 0 10 fling\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-newline");
}

#[test]
fn a_file_and_a_test_carry_their_launch_facts() {
    // the date, zone, locale, seed and viewport a
    // test needs are written in the file, not remembered as driver flags.
    // The file's lines lead every test that does not name its own.
    let src = "epoch \"2026-09-21T12:00:00Z\"\ntime-zone \"America/New_York\"\nsize 1200x800\n\ntest \"a\"\n  locale \"fr-FR\"\n  seed 7\n  tap \"x\"\n\ntest \"b\"\n  epoch 1790000000000\n  size 420x900\n  expect tree has \"y\"\n";
    let tests = contract::tests(src).unwrap();
    let json = contract::tests_json(&tests);
    assert!(json.starts_with("[{\"name\":\"a\",\"steps\":[{\"op\":\"epoch\",\"value\":\"2026-09-21T12:00:00Z\",\"line\":1},{\"op\":\"time-zone\",\"value\":\"America/New_York\",\"line\":2},{\"op\":\"size\",\"width\":1200,\"height\":800,\"line\":3},{\"op\":\"locale\",\"value\":\"fr-FR\",\"line\":6},{\"op\":\"seed\",\"value\":7,\"line\":7},{\"op\":\"tap\""), "{json}");
    assert!(json.contains("{\"name\":\"b\",\"steps\":[{\"op\":\"time-zone\",\"value\":\"America/New_York\",\"line\":2},{\"op\":\"epoch\",\"value\":\"1790000000000\",\"line\":11},{\"op\":\"size\",\"width\":420,\"height\":900,\"line\":12},{\"op\":\"expect-tree\""), "{json}");
    // Each leads its test's steps and is named once; the values are the
    // driver's: an ISO date or whole milliseconds, a whole seed.
    for (src, line) in [
        ("test \"t\"\n  reload\n  stored draft \"old\"\n", 3),
        ("test \"t\"\n  stored draft 1\n  stored draft 2\n", 3),
        ("test \"t\"\n  stored draft edits\n", 2),
        ("test \"t\"\n  tap \"a\"\n  seed 7\n", 3),
        ("test \"t\"\n  locale \"fr\"\n  locale \"de\"\n", 3),
        ("seed 1\nseed 2\n", 2),
        ("test \"t\"\n  epoch \"Sept 21\"\n", 2),
        ("test \"t\"\n  epoch today\n", 2),
        ("test \"t\"\n  epoch \"now\"\n", 2),
        ("test \"t\"\n  seed 1.5\n", 2),
        ("test \"t\"\n  seed 4294967296\n", 2),
        ("test \"t\"\n  time-zone UTC\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
    // The launch seed is below 2^32 on every host (LLP 1116.005 D5).
    let e = contract::tests("test \"t\"\n  seed 4294967296\n").unwrap_err();
    assert!(e.message.contains("0 through 2^32 - 1"), "{e}");
    assert!(contract::tests("test \"t\"\n  seed 4294967295\n").is_ok());
}

#[test]
fn stored_settings_inherit_and_override_by_name() {
    let tests = contract::tests(
        r#"stored tags ["old"]
stored count 1
test "replace count":
  stored count 2
"#,
    )
    .unwrap();
    let steps: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        steps[0]["steps"],
        serde_json::json!([
            {"op":"stored","name":"tags","value":["old"],"line":1},
            {"op":"stored","name":"count","value":2,"line":4}
        ])
    );
}

#[test]
fn epoch_now_is_the_machines_clock_read_by_the_driver_at_launch() {
    // A test against a live backend opts into the machine's clock; the
    // driver reads it once at launch, so the word travels as written.
    let src = "epoch now\n\ntest \"a\"\n  tap \"x\"\n\ntest \"b\"\n  epoch now\n  tap \"y\"\n";
    let tests = contract::tests(src).unwrap();
    assert!(matches!(&tests[0].steps[0], Step::Epoch { value, .. } if value == "now"));
    let json = contract::tests_json(&tests);
    assert!(
        json.starts_with(
            "[{\"name\":\"a\",\"steps\":[{\"op\":\"epoch\",\"value\":\"now\",\"line\":1},"
        ),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"name\":\"b\",\"steps\":[{\"op\":\"epoch\",\"value\":\"now\",\"line\":7},"
        ),
        "{json}"
    );
}

#[test]
fn a_test_waits_for_the_apps_data_unless_it_says_before_data() {
    // habits, pomodoro, kanban: every test's first step waits for the app's
    // data, as `clock data` does; `before data` does not wait, and
    // `clock data` lands what a step started without moving the clock.
    let src = "before data\n\ntest \"a\"\n  expect text \"x\" == \"Opening…\"\n  clock data\n\ntest \"b\"\n  before data\n  size 420x900\n  tap \"y\"\n";
    let tests = contract::tests(src).unwrap();
    assert!(matches!(&tests[0].steps[0], Step::BeforeData { .. }));
    assert!(matches!(&tests[0].steps[2], Step::Clock { arg, .. } if arg == "data"));
    let json = contract::tests_json(&tests);
    assert!(
        json.starts_with("[{\"name\":\"a\",\"steps\":[{\"op\":\"before-data\",\"line\":1},"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"clock\",\"arg\":\"data\",\"line\":5}"),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"name\":\"b\",\"steps\":[{\"op\":\"before-data\",\"line\":8},{\"op\":\"size\""
        ),
        "{json}"
    );
    for (src, line) in [
        ("test \"t\"\n  tap \"a\"\n  before data\n", 3),
        ("test \"t\"\n  before \"a\"\n", 2),
        ("before data\nbefore data\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
}

#[test]
fn fresh_resets_the_backend_before_each_test_it_leads() {
    // a launch line, at the top for every test or leading
    // one, with an optional seed file.
    let src = "fresh\n\ntest \"a\"\n  tap \"x\"\n\ntest \"b\"\n  fresh \"fixtures/seed.json\"\n  tap \"y\"\n";
    let tests = contract::tests(src).unwrap();
    assert!(matches!(&tests[0].steps[0], Step::Fresh { seed: None, .. }));
    assert!(
        matches!(&tests[1].steps[0], Step::Fresh { seed: Some(s), .. } if s == "fixtures/seed.json")
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.starts_with(
            "[{\"name\":\"a\",\"steps\":[{\"op\":\"fresh\",\"seed\":null,\"line\":1},"
        ),
        "{json}"
    );
    assert!(
        json.contains("{\"name\":\"b\",\"steps\":[{\"op\":\"fresh\",\"seed\":\"fixtures/seed.json\",\"line\":7},"),
        "{json}"
    );
    for (src, line) in [
        ("test \"t\"\n  tap \"a\"\n  fresh\n", 3),
        ("test \"t\"\n  fresh 7\n", 2),
        ("fresh\nfresh \"s.json\"\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
}

#[test]
fn a_test_resizes_the_window_mid_test() {
    // reader: repagination on resize is driven, not polled for by hand.
    let tests =
        contract::tests("test \"t\"\n  size 1200x800\n  tap \"a\"\n  resize 800x600\n").unwrap();
    assert!(
        matches!(&tests[0].steps[2], Step::Resize { width, height, .. } if *width == 800.0 && *height == 600.0)
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"resize\",\"width\":800,\"height\":600,\"line\":4}"),
        "{json}"
    );
    for src in ["test \"t\"\n  resize 800\n", "test \"t\"\n  resize 0x600\n"] {
        let e = contract::tests(src).unwrap_err();
        assert!(e.message.starts_with("`resize` takes"), "{e}");
    }
}

#[test]
fn a_test_closes_the_window_as_its_close_button_does() {
    // `beforeunload` and "Save changes?" are driven.
    let tests = contract::tests("test \"t\"\n  type \"note\" \"x\"\n  close\n").unwrap();
    assert!(matches!(&tests[0].steps[1], Step::Close { .. }));
    let json = contract::tests_json(&tests);
    assert!(json.contains("{\"op\":\"close\",\"line\":3}"), "{json}");
}

#[test]
fn a_test_goes_back_as_a_person_does() {
    // LLP 1116.006 D4: a test that opened a detail returns to the list by the platform's
    // Back, not the app's own control.
    let tests = contract::tests("test \"t\"\n  tap \"row\"\n  back\n  clock settle\n").unwrap();
    assert!(matches!(&tests[0].steps[1], Step::Back { .. }));
    let json = contract::tests_json(&tests);
    assert!(json.contains("{\"op\":\"back\",\"line\":3}"), "{json}");
    let e = contract::tests("test \"t\"\n  back \"list\"\n").unwrap_err();
    assert!(e.message.starts_with("`back` takes nothing"), "{e}");
}

#[test]
fn a_test_answers_a_held_picker_by_its_node() {
    // a picker's hold is answered by the node its answer
    // arrives at, never by a ticket a test cannot predict.
    let src = "test \"import\"\n  tap \"choose\"\n  pick \"folder-input\" \"fixtures/notes\"\n  pick \"files\" \"a.txt\" \"b.txt\"\n  pick \"open-directory\" cancel\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(
        matches!(&t.steps[1], Step::Pick { target, paths, .. } if target == "folder-input" && paths == &["fixtures/notes"])
    );
    assert!(matches!(&t.steps[2], Step::Pick { paths, .. } if paths.len() == 2));
    assert!(matches!(&t.steps[3], Step::Pick { paths, .. } if paths.is_empty()));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"pick\",\"target\":\"folder-input\",\"paths\":[\"fixtures/notes\"],\"line\":3}"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"pick\",\"target\":\"open-directory\",\"paths\":[],\"line\":5}"),
        "{json}"
    );
    let e = contract::tests("test \"t\"\n  pick \"folder-input\"\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-string");
}

/// the clipboard's events are test steps, a paste carrying
/// its text as the clipboard's.
#[test]
fn clipboard_steps_parse_and_print() {
    let tests = contract::tests(
        "test \"grid\"\n  type \"grid\" paste \"a\\tb\"\n  type \"grid\" copy\n  type \"grid\" cut\n  tap \"b3\" modifiers \"Shift\"\n",
    )
    .unwrap();
    let steps = &tests[0].steps;
    assert!(
        matches!(&steps[0], Step::Clipboard { edit, text, .. } if edit == "paste" && text == "a\tb")
    );
    assert!(
        matches!(&steps[1], Step::Clipboard { edit, text, .. } if edit == "copy" && text.is_empty())
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"clipboard\",\"target\":\"grid\",\"edit\":\"cut\",\"text\":\"\",\"line\":4}"
        ),
        "{json}"
    );
    // a press with keys held.
    assert!(
        json.contains(
            "{\"op\":\"tap\",\"target\":\"b3\",\"form\":\"press\",\"modifiers\":\"Shift\",\"line\":5}"
        ),
        "{json}"
    );
}

#[test]
fn a_test_double_clicks_scrolls_a_list_appends_reloads_and_reads_a_field() {
    // the driver's `tap` forms, a list
    // brought to a row by its key, typing after a prefill, a restart on the
    // same store, and a field of a record.
    let src = "test \"feed\"\n  tap \"post-1\" dblclick\n  tap \"post-1\" contextmenu\n  tap \"post-1\" hover\n  tap \"timeline\" into \"s2981\"\n  type \"reply\" \"agree\" append\n  reload\n  expect state s.queued == 1\n  expect state feed.page.next == \"b\"\n";
    let tests = contract::tests(src).unwrap();
    let t = &tests[0];
    assert!(matches!(
        &t.steps[0],
        Step::Tap {
            form: TapForm::Dblclick,
            ..
        }
    ));
    assert!(matches!(
        &t.steps[1],
        Step::Tap {
            form: TapForm::Contextmenu,
            ..
        }
    ));
    assert!(matches!(
        &t.steps[2],
        Step::Tap {
            form: TapForm::Hover,
            ..
        }
    ));
    assert!(matches!(&t.steps[3], Step::Tap { form: TapForm::Into(key), .. } if key == "s2981"));
    assert!(matches!(&t.steps[4], Step::Type { append: true, .. }));
    assert!(matches!(&t.steps[5], Step::Reload { .. }));
    assert!(matches!(&t.steps[6], Step::ExpectState { name, .. } if name == "s.queued"));
    let json = contract::tests_json(&tests);
    for want in [
        "{\"op\":\"tap\",\"target\":\"post-1\",\"form\":\"dblclick\",\"line\":2}",
        "{\"op\":\"tap\",\"target\":\"timeline\",\"form\":\"into\",\"key\":\"s2981\",\"line\":5}",
        "{\"op\":\"type\",\"target\":\"reply\",\"text\":\"agree\",\"append\":true,\"line\":6}",
        "{\"op\":\"reload\",\"line\":7}",
        "{\"op\":\"expect-state\",\"name\":\"feed.page.next\",\"comparison\":\"equal\",\"value\":\"b\",\"line\":9}",
    ] {
        assert!(json.contains(want), "{want} in {json}");
    }
    // `into` names its key; a path ends on a field name.
    let e = contract::tests("test \"t\"\n  tap \"list\" into\n").unwrap_err();
    assert_eq!(e.id, "syntax-expected-string");
    assert!(contract::tests("test \"t\"\n  expect state a. == 1\n").is_err());
}

#[test]
fn a_list_position_in_a_state_path_parses() {
    // `cards.0.id` is a path, the same form as `items.0`.
    let tests = contract::tests("test \"t\"\n  expect state cards.0.id == \"a\"\n").unwrap();
    assert!(matches!(
        &tests[0].steps[0],
        Step::ExpectState { name, value: Expr::Str(s, _), .. } if name == "cards.0.id" && s == "a"
    ));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"expect-state\",\"name\":\"cards.0.id\",\"comparison\":\"equal\",\"value\":\"a\",\"line\":2}"
        ),
        "{json}"
    );
}

#[test]
fn a_negative_number_is_an_expect_state_value() {
    let tests = contract::tests("test \"t\"\n  expect state offset == -1\n").unwrap();
    assert!(matches!(
        &tests[0].steps[0],
        Step::ExpectState { value: contract_syntax::Expr::Number(n, _), .. } if *n == -1.0
    ));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"expect-state\",\"name\":\"offset\",\"comparison\":\"equal\",\"value\":-1,\"line\":2}"),
        "{json}"
    );
}

#[test]
fn fail_fetch_leads_as_a_launch_line_or_is_a_step_and_inherits_by_prefix() {
    // LLP 1103 D3: leading lines arm before the first data load; later ones
    // are steps; the file's lines lead every test that names no such prefix.
    let src = "fail fetch \"https://api.test/\"\nfail fetch \"https://cdn.test/\" times 2\n\ntest \"a\"\n  fail fetch \"https://cdn.test/\"\n  tap \"retry\"\n  fail fetch \"https://api.test/x\" times 1\n  pass fetch \"https://api.test/\"\n";
    let tests = contract::tests(src).unwrap();
    let json = contract::tests_json(&tests);
    assert!(
        json.starts_with("[{\"name\":\"a\",\"steps\":[{\"op\":\"fail-fetch\",\"prefix\":\"https://api.test/\",\"times\":null,\"line\":1},{\"op\":\"fail-fetch\",\"prefix\":\"https://cdn.test/\",\"times\":null,\"line\":5},{\"op\":\"tap\""),
        "the file's cdn line is the test's own: {json}"
    );
    assert!(
        json.contains("{\"op\":\"fail-fetch\",\"prefix\":\"https://api.test/x\",\"times\":1,\"line\":7},{\"op\":\"pass-fetch\",\"prefix\":\"https://api.test/\",\"line\":8}"),
        "{json}"
    );
    for (src, line) in [
        (
            "test \"t\"\n  fail fetch \"https://a.test/\"\n  fail fetch \"https://a.test/\"\n",
            3,
        ),
        ("test \"t\"\n  fail fetch \"https://a.test/\" times 0\n", 2),
        (
            "test \"t\"\n  fail fetch \"https://a.test/\" times 1.5\n",
            2,
        ),
        ("test \"t\"\n  fail \"https://a.test/\"\n", 2),
        ("test \"t\"\n  pass fetch \"\"\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
}

#[test]
fn authored_fetch_responses_preserve_http_fields_and_json_numbers() {
    let source = r#"answer fetch "/items" method GET with 200 header "X-Hint" "one" header "x-hint" "two" {"id":9007199254740993}
answer fetch "/items" with 204
test "read":
  tap "retry"
  answer fetch "/items" with 422 header "Content-Type" "text/custom" "try again"
"#;
    let tests = contract::tests(source).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    let steps = &json[0]["steps"];
    assert_eq!(
        steps[0],
        serde_json::json!({
            "op": "answer-fetch", "prefix": "/items", "method": "GET", "line": 1,
            "response": {"status": 200, "body": r#"{"id":9007199254740993}"#,
                "headers": [["x-hint", "one"], ["x-hint", "two"], ["content-type", "application/json"]]}
        })
    );
    assert_eq!(steps[1]["response"]["body"], "");
    assert!(steps[1].get("method").is_none());
    assert_eq!(
        steps[3]["response"],
        serde_json::json!({
            "status": 422, "body": "try again", "headers": [["content-type", "text/custom"]]
        })
    );
    for line in [
        r#"answer fetch "/items" method GTE with 200"#,
        r#"answer fetch "/items" with 103"#,
        r#"answer fetch "/items" with 302"#,
        r#"answer fetch "/items" with 600"#,
        r#"answer fetch "/items" with 200.5"#,
        r#"answer fetch "/items" with 204 "body""#,
        r#"answer fetch "/items" with 200 header "bad name" "v""#,
        r#"answer fetch "/items" with 200 [null,]"#,
    ] {
        assert!(
            contract::tests(&format!("{line}\ntest \"read\":\n  tap \"retry\"\n")).is_err(),
            "{line}"
        );
    }
}

#[test]
fn fetch_assertions_take_a_count_or_a_header_name() {
    let source = r#"test "requests":
  expect fetch "/items" times == 0
  expect fetch "/items" method PATCH times == 2
  expect fetch "/items" method POST has header "Content-Type"
"#;
    let tests = contract::tests(source).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op":"expect-fetch", "prefix":"/items", "times":0, "line":2},
            {"op":"expect-fetch", "prefix":"/items", "method":"PATCH", "times":2, "line":3},
            {"op":"expect-fetch", "prefix":"/items", "method":"POST", "hasHeader":"Content-Type", "line":4}
        ])
    );
    for bad in [
        "times == -1",
        "times == 0.5",
        "times == 4294967296",
        "times 1",
        "method GTE times == 1",
        r#"has header """#,
        r#"has header "bad name""#,
        r#"has header "Authorization" == "value""#,
    ] {
        let source = format!("test \"bad\":\n  expect fetch \"/items\" {bad}\n");
        assert!(contract::tests(&source).is_err(), "{bad}");
    }
    assert!(contract::tests("test \"bad\":\n  expect fetch \"\" times == 0\n").is_err());
}

#[test]
fn only_a_tests_leading_fail_fetch_overrides_the_files() {
    // A later `fail fetch` of the same prefix is a step: the file's launch
    // line still arms it before the first data load (LLP 1103 D3).
    let src = "fail fetch \"https://api.test/\"\n\ntest \"a\"\n  tap \"go\"\n  fail fetch \"https://api.test/\" times 1\n";
    let json = contract::tests_json(&contract::tests(src).unwrap());
    assert!(
        json.starts_with("[{\"name\":\"a\",\"steps\":[{\"op\":\"fail-fetch\",\"prefix\":\"https://api.test/\",\"times\":null,\"line\":1},{\"op\":\"tap\""),
        "{json}"
    );
}

#[test]
fn a_test_asserts_that_a_control_is_disabled_or_enabled() {
    // LLP 1116.010 D3: `expect disabled "id"` and `expect enabled "id"`, each one testId.
    let src = "test \"t\"\n  expect disabled \"send\"\n  tap \"arm\"\n  expect enabled \"send\"\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(
        matches!(&steps[0], Step::ExpectDisabled { target, disabled: true, .. } if target == "send")
    );
    assert!(
        matches!(&steps[2], Step::ExpectDisabled { target, disabled: false, .. } if target == "send")
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains(
            "{\"op\":\"expect-disabled\",\"target\":\"send\",\"disabled\":true,\"line\":2}"
        ),
        "{json}"
    );
    assert!(
        json.contains(
            "{\"op\":\"expect-disabled\",\"target\":\"send\",\"disabled\":false,\"line\":4}"
        ),
        "{json}"
    );
    for (src, line) in [
        ("test \"t\"\n  expect disabled send\n", 2),
        ("test \"t\"\n  expect enabled\n", 2),
        ("test \"t\"\n  expect disabled \"a\" \"b\"\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
}

#[test]
fn a_test_asserts_which_node_has_the_focus() {
    let src = "test \"t\"\n  type \"picker\" key \"Escape\"\n  expect focused \"picker\"\n";
    let tests = contract::tests(src).unwrap();
    assert!(matches!(&tests[0].steps[1], Step::ExpectFocused { target, .. } if target == "picker"));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"expect-focused\",\"target\":\"picker\",\"line\":3}"),
        "{json}"
    );
    let e = contract::tests("test \"t\"\n  expect focus \"picker\"\n").unwrap_err();
    assert!(
        e.to_string()
            .contains("write `expect focused \"<testId>\"`"),
        "{e}"
    );
    for src in [
        "test \"t\"\n  expect focused picker\n",
        "test \"t\"\n  expect focused\n",
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, 2, "{src}: {e}");
    }
}

#[test]
fn a_test_writes_through_the_apps_server_as_another_person() {
    // LLP 1116.006 D8: method, a path under the server the app calls (or a
    // whole URL), a JSON body that may span lines, and the persona.
    let src = "test \"t\"\n  request POST \"/polls/1/votes\" {\"option\": 2, \"note\": \"a \\\"b\\\"\", \"tags\": [true, null, -1.5], \"by\": {}} as pal\n  request DELETE \"/items/3\" as \"token-grace\"\n  request GET \"http://127.0.0.1:8787/health\"\n  request PATCH \"/items/1\" {\n    \"locked\": false\n  }\n  clock +5000\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(matches!(
        &steps[0],
        Step::Request { method, path, body: Some(body), persona: Some(who), .. }
            if method == "POST" && path == "/polls/1/votes" && who == "pal"
                && body == "{\"option\":2,\"note\":\"a \\\"b\\\"\",\"tags\":[true,null,-1.5],\"by\":{}}"
    ));
    assert!(
        matches!(&steps[1], Step::Request { body: None, persona: Some(who), .. } if who == "token-grace")
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"request\",\"method\":\"POST\",\"path\":\"/polls/1/votes\",\"body\":\"{\\\"option\\\":2,"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"request\",\"method\":\"GET\",\"path\":\"http://127.0.0.1:8787/health\",\"body\":null,\"as\":null,\"line\":4}"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"request\",\"method\":\"PATCH\",\"path\":\"/items/1\",\"body\":\"{\\\"locked\\\":false}\",\"as\":null,\"line\":5},{\"op\":\"clock\""),
        "{json}"
    );
    // LLP 1116.010 D3: `expect 409` after the persona, the status a refusal answers; in the JSON only when written.
    let src = "test \"t\"\n  request POST \"/items\" {\"title\": \"Bread\"} as pal expect 409\n  request DELETE \"/items/3\" expect 404\n  request GET \"/items\"\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(
        matches!(&steps[0], Step::Request { persona: Some(who), status: Some(409), .. } if who == "pal")
    );
    assert!(matches!(
        &steps[1],
        Step::Request {
            persona: None,
            status: Some(404),
            ..
        }
    ));
    assert!(matches!(&steps[2], Step::Request { status: None, .. }));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("\"as\":\"pal\",\"expect\":409,\"line\":2}"),
        "{json}"
    );
    assert!(
        json.contains("\"as\":null,\"expect\":404,\"line\":3}"),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"request\",\"method\":\"GET\",\"path\":\"/items\",\"body\":null,\"as\":null,\"line\":4}"),
        "{json}"
    );
    for (src, line) in [
        ("test \"t\"\n  request POST \"/items\" expect\n", 2),
        ("test \"t\"\n  request POST \"/items\" expect 99\n", 2),
        ("test \"t\"\n  request POST \"/items\" expect 409.5\n", 2),
        ("test \"t\"\n  request POST \"/items\" expect \"409\"\n", 2),
        ("test \"t\"\n  request post \"/items\"\n", 2),
        ("test \"t\"\n  request POST \"items\"\n", 2),
        ("test \"t\"\n  request POST \"/items\" {\"a\": 1,}\n", 2),
        ("test \"t\"\n  request POST \"/items\" {a: 1}\n", 2),
        ("test \"t\"\n  request POST \"/items\" {\"a\": x}\n", 2),
        ("test \"t\"\n  request POST \"/items\" as\n", 2),
        ("test \"t\"\n  request POST \"/items\" - as pal\n", 2),
    ] {
        let e = contract::tests(src).unwrap_err();
        assert_eq!(e.span.line, line, "{src}: {e}");
    }
}

/// A body is any JSON value, a scalar as well as an object or a list.
#[test]
fn a_request_body_may_be_a_json_scalar() {
    for (written, body) in [
        ("\"str\"", "\"str\""),
        ("5", "5"),
        ("-5", "-5"),
        ("1.5", "1.5"),
        ("true", "true"),
        ("false", "false"),
        ("null", "null"),
    ] {
        let src = format!("test \"r\"\n  request PATCH \"/x\" {written} as pal expect 409\n");
        let tests = contract::tests(&src).unwrap_or_else(|e| panic!("{written}: {e}"));
        assert!(
            matches!(
                &tests[0].steps[0],
                Step::Request { body: Some(b), persona: Some(who), status: Some(409), .. }
                    if b == body && who == "pal"
            ),
            "{written}: {:?}",
            tests[0].steps[0]
        );
    }
}

#[test]
fn the_forms_guide_key_syntax_parses_as_a_key_step() {
    let file = contract_syntax::parse(
        r#"test "enter in a field"
  type "draft" key "Enter"
"#,
    )
    .unwrap();
    assert_eq!(file.tests.len(), 1);
    assert!(
        matches!(&file.tests[0].steps[0], contract_syntax::Step::Key { target, key, .. } if target == "draft" && key == "Enter")
    );
}

#[test]
fn expected_refusal_keeps_the_mutation_and_source_line() {
    let tests = contract::tests("test \"refused send\"\n  expect refusal \"saved\"\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op":"expect-refusal", "target":"saved", "line":2})
    );
}

#[test]
fn media_preferences_inherit_by_name_and_can_change_between_steps() {
    let src = "prefer prefers-color-scheme dark\nprefer prefers-reduced-motion reduce\n\ntest \"inherits\"\n  expect tree has \"root\"\n  prefer prefers-color-scheme light\n  reload\n\ntest \"overrides\"\n  prefer prefers-color-scheme light\n  expect tree has \"root\"\n";
    let tests = contract::tests(src).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op":"prefer", "name":"prefers-color-scheme", "value":"dark", "line":1})
    );
    assert_eq!(json[0]["steps"][3]["value"], "light");
    assert_eq!(json[1]["steps"][0]["name"], "prefers-reduced-motion");
    assert_eq!(json[1]["steps"][1]["value"], "light");
    for src in [
        "prefer prefers-color-scheme dark\nprefer prefers-color-scheme light\n",
        "test \"t\"\n  prefer prefers-color-scheme dark\n  prefer prefers-color-scheme light\n",
    ] {
        assert_eq!(
            contract::tests(src).unwrap_err().id,
            "syntax-duplicate-declaration"
        );
    }
    assert!(contract::tests("test \"t\"\n  prefer hover none\n").is_ok());
    assert!(contract::tests("test \"t\"\n  prefer online false\n").is_ok());
    let sized = contract::tests("prefer root-font-size \"24\"\ntest \"sized\"\n  expect tree has \"root\"\n  prefer root-font-size \"28px\"\n  reload\n").unwrap();
    let sized: serde_json::Value = serde_json::from_str(&contract::tests_json(&sized)).unwrap();
    assert_eq!(sized[0]["steps"][0]["name"], "root-font-size");
    assert_eq!(sized[0]["steps"][0]["value"], "24");
    assert_eq!(sized[0]["steps"][2]["value"], "28px");
    // The driver validates media names and values at the failing test's line.
    assert!(contract::tests("test \"t\"\n  prefer unknown banana\n").is_ok());
    assert!(contract::tests("test \"t\"\n  prefer prefers-color-scheme banana\n").is_ok());
    // A module's permission, as a launch line or a step.
    let permission = contract::tests(
        "prefer permission.notifications granted\n\ntest \"t\"\n  prefer permission.health.steps denied\n",
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&permission)).unwrap();
    assert_eq!(
        json[0]["steps"][0],
        serde_json::json!({"op":"prefer", "name":"permission.notifications", "value":"granted", "line":1})
    );
    assert_eq!(json[0]["steps"][1]["name"], "permission.health.steps");
    assert!(contract::tests("prefer midi.state granted\n").is_err());
    let midi =
        contract::tests("test \"midi\"\n  prefer midi.state granted midi.outputs \"synth\"\n")
            .unwrap();
    assert!(contract::tests_json(&midi).contains("prefer-midi"));
}

/// `clock held [<resource>…]` (LLP 1016.000 D9): the driver's `clock held`, real time with the clock frozen until each
/// held request, or each named, has had a reply; the line's names are its targets, the next line's step its own.
#[test]
fn clock_held_names_its_targets_up_to_the_line_end_and_a_bound_last() {
    let src = "test \"push\"\n  clock held\n  clock held changes uses\n  clock held changes 30s\n  clock held 500ms\n  tap \"go\"\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(matches!(&steps[0], Step::Clock { arg, .. } if arg == "held"));
    assert!(matches!(&steps[1], Step::Clock { arg, .. } if arg == "held changes uses"));
    // A bound last, as the driver takes it.
    assert!(
        matches!(&steps[2], Step::Clock { arg, .. } if arg == "held changes 30s"),
        "{:?}",
        steps[2]
    );
    assert!(
        matches!(&steps[3], Step::Clock { arg, .. } if arg == "held 500ms"),
        "{:?}",
        steps[3]
    );
    assert!(matches!(&steps[4], Step::Tap { target, .. } if target == "go"));
    // A number with no unit is no bound.
    assert!(contract::tests("test \"push\"\n  clock held changes 30\n").is_err());
}

/// `clock until state <path> == <literal> within <ms>`: the driver's words,
/// the path's fields and indexes joined by `.`, the literal as JSON text, the bound whole milliseconds; and through the
/// JSON the driver reads.
#[test]
fn clock_until_state_takes_a_path_a_json_literal_and_a_bound() {
    let src = "test \"socket\"\n  clock until state gateway.state == \"ready\" within 2000\n  clock until state rows.0.n == -3 within 500\n  clock until state ok == true within 1\n  clock until state picked == null within 10\n  clock until state say == \"a \\\"b\\\"\" within 10\n  tap \"go\"\n";
    let tests = contract::tests(src).unwrap();
    let args: Vec<_> = tests[0].steps[..5]
        .iter()
        .map(|s| match s {
            Step::Clock { arg, .. } => arg.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        args,
        [
            "until state gateway.state == \"ready\" within 2000",
            "until state rows.0.n == -3 within 500",
            "until state ok == true within 1",
            "until state picked == null within 10",
            "until state say == \"a \\\"b\\\"\" within 10",
        ]
    );
    assert!(matches!(&tests[0].steps[5], Step::Tap { target, .. } if target == "go"));
    assert!(contract::tests_json(&tests)
        .contains(r#""op":"clock","arg":"until state gateway.state == \"ready\" within 2000""#));
    let huge = format!("clock until state g == -1{} within 10", "0".repeat(400));
    let positive = huge.replace("-1", "1");
    for (bad, says) in [
        ("clock until gateway.state == 1 within 10", "takes `state"),
        ("clock until state g == 1", "expected `within <ms>`"),
        ("clock until state g == 1 within 2.5", "whole milliseconds"),
        ("clock until state g == 1 within 0", "whole milliseconds"),
        (
            "clock until state g == [] within 10",
            "a string, a number, true, false or null",
        ),
        (
            "clock until state g == none within 10",
            "a string, a number, true, false or null",
        ),
        ("clock until state g within 10", "=="),
        (huge.as_str(), "too large for a number"),
        (positive.as_str(), "too large for a number"),
    ] {
        let e = contract::tests(&format!("test \"t\"\n  {bad}\n")).unwrap_err();
        assert!(format!("{e:?}").contains(says), "{bad}: {e:?}");
    }
}

// LLP 1146 D7: `on` names the hosts a test is for.
#[test]
fn a_test_names_its_hosts() {
    let tests =
        contract::tests("test \"restore\" on web, macos\n  back\ntest \"all\"\n  back\n").unwrap();
    assert_eq!(tests[0].hosts, ["web", "macos"]);
    assert!(tests[1].hosts.is_empty());
    let json = contract::tests_json(&tests);
    assert!(
        json.starts_with("[{\"name\":\"restore\",\"hosts\":[\"web\",\"macos\"],\"steps\":"),
        "{json}"
    );
    assert!(json.contains("{\"name\":\"all\",\"steps\":"), "{json}");
    let e = contract::tests("test \"t\" on phone\n  back\n").unwrap_err();
    assert!(e.message.contains("expected a host"), "{e}");
    let e = contract::tests("test \"t\" on web, web\n  back\n").unwrap_err();
    assert!(e.message.contains("named twice"), "{e}");
}

// LLP 1146 D3 and D4: a measured block, its counts, and no unarranged failures.
#[test]
fn a_perf_block_and_its_counts_parse_to_the_drivers_steps() {
    let src = "test \"lists\"\n  tap \"channel-general\"\n  perf\n    request POST \"/control/inject\" {\"what\": \"typing\"}\n    clock data\n  expect perf query channelList <= 1\n  expect perf built \"member-row\" == 0\n  expect perf evaluated \"Rail\" == 3\n  expect no failures\n";
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert!(matches!(&steps[1], Step::Perf { steps, .. } if steps.len() == 2));
    assert!(
        matches!(&steps[2], Step::ExpectPerf { subject, target, at_most: true, value: 1, .. } if subject == "query" && target == "channelList")
    );
    assert!(matches!(&steps[5], Step::ExpectNoFailures { .. }));
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("{\"op\":\"perf\",\"steps\":[{\"op\":\"request\""),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"clock\",\"arg\":\"data\",\"line\":5}],\"line\":3}"),
        "{json}"
    );
    assert!(json.contains("{\"op\":\"expect-perf\",\"subject\":\"built\",\"target\":\"member-row\",\"compare\":\"==\",\"value\":0,\"line\":7}"), "{json}");
    assert!(
        json.contains("{\"op\":\"expect-no-failures\",\"line\":9}"),
        "{json}"
    );
}

#[test]
fn a_perf_block_refuses_the_wall_clock_and_counts_need_a_block() {
    for clock in [
        "clock +100 real",
        "clock held",
        "clock held board 5s",
        "clock until state ready == true within 500",
    ] {
        let e = contract::tests(&format!("test \"t\"\n  perf\n    {clock}\n")).unwrap_err();
        assert!(e.message.contains("wall clock"), "{clock}: {e}");
        assert_eq!(e.span.line, 3, "{clock}: {e}");
    }
    let e = contract::tests("test \"t\"\n  expect perf query a == 1\n").unwrap_err();
    assert!(e.message.contains("`perf` block before it"), "{e}");
    let e = contract::tests("test \"t\"\n  perf\n    clock data\n  expect perf query a == 1.5\n")
        .unwrap_err();
    assert!(e.message.contains("whole count"), "{e}");
    let e = contract::tests("test \"t\"\n  perf\n    clock data\n  expect perf time a == 1\n")
        .unwrap_err();
    assert!(e.message.contains("counts `query"), "{e}");
}

#[test]
fn state_steps_compare_numeric_bounds_and_literal_membership() {
    use contract_syntax::StateComparison as C;
    let tests = contract::tests("test \"bounds\"\n  expect state offset >= -2\n  expect state offset <= 2\n  expect state rows.0 in 0 -2 2\n  expect state choice in \"ready\" false none []\n").unwrap();
    let steps = &tests[0].steps;
    assert!(
        matches!(&steps[0], Step::ExpectState { comparison: C::AtLeast, value: Expr::Number(n, _), .. } if *n == -2.0)
    );
    assert!(matches!(
        &steps[1],
        Step::ExpectState {
            comparison: C::AtMost,
            ..
        }
    ));
    assert!(
        matches!(&steps[2], Step::ExpectState { comparison: C::In, value: Expr::List(values, _), .. } if values.len() == 3)
    );
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(json[0]["steps"][0]["comparison"], "at-least");
    assert_eq!(json[0]["steps"][2]["value"], serde_json::json!([0, -2, 2]));
    assert_eq!(
        json[0]["steps"][3]["value"],
        serde_json::json!(["ready", false, null, []])
    );
    for line in [
        "offset >= \"1\"",
        "offset <= true",
        "offset in",
        "offset in 1 + 2",
        "offset == computed",
        "offset == [1, computed]",
    ] {
        assert!(
            contract::tests(&format!("test \"bad\"\n  expect state {line}\n")).is_err(),
            "{line}"
        );
    }
}

#[test]
fn typed_failure_words_parse_and_print_by_name() {
    let mut rejected = Vec::new();
    for (family, name, word) in [
        ("fetch", "https://fixture.example/item", "timeout"),
        ("fetch", "https://fixture.example/item", "refused"),
        ("fetch", "https://fixture.example/item", "status"),
        ("fetch", "https://fixture.example/item", "decode"),
        ("call", "load", "unknown-source"),
        ("call", "load", "bad-arguments"),
        ("call", "load", "unavailable"),
    ] {
        let line = format!("fail {family} {name:?} as {word} times 1");
        let source = format!("test \"fault\"\n  {line}\n");
        match contract::tests(&source) {
            Ok(tests) => {
                let json = contract::tests_json(&tests);
                assert!(
                    json.contains(&format!("\"kind\":{word:?}")),
                    "{line}: {json}"
                );
                assert_eq!(
                    tests[0].steps[0].failure_line().as_deref(),
                    Some(line.as_str())
                );
            }
            Err(err) => rejected.push(format!("{line}: {err}")),
        }
    }
    assert!(rejected.is_empty(), "{}", rejected.join("\n"));
}

#[test]
fn failure_kind_refusals_list_the_words_of_the_requested_family() {
    for (family, allowed) in [
        ("fetch", "timeout, refused, status, decode"),
        ("call", "unknown-source, bad-arguments, unavailable"),
    ] {
        let src = format!("test \"fault\"\n  fail {family} \"target\" as wrong times 1\n");
        let why = contract::tests(&src).unwrap_err().to_string();
        assert!(
            why.contains("unknown failure kind `wrong`") && why.contains(allowed),
            "{why}"
        );
    }
    assert!(
        contract::tests("test \"fault\"\n  fail fetch \"url\" as status 503 times 1\n").is_err()
    );
    assert!(
        contract::tests("test \"fault\"\n  fail call \"load\" as unavailable times 0\n").is_err()
    );
}

#[test]
fn keyboard_height_keeps_zero_distinct_from_releasing_the_override() {
    let tests = contract::tests(
        r#"test "dock"
  keyboard height 0
  keyboard height 272.5
  keyboard height clear
"#,
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"line":2, "op":"keyboard-height", "points":0},
            {"line":3, "op":"keyboard-height", "points":272.5},
            {"line":4, "op":"keyboard-height", "clear":true}
        ])
    );
    for bad in [
        "height",
        "height -1",
        "height NaN",
        "height 1e100",
        "width 300",
        "height clear 1",
    ] {
        assert!(
            contract::tests(&format!("test \"invalid\"\n  keyboard {bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn drag_assertions_keep_the_type_value_and_export_name_separate() {
    let cases = contract::tests(
        r#"test "lift"
  expect drag "a" has "text/plain" == "A \"B\""
  expect drag "b" has "image/jpeg" name "山.jpg"
  expect drag "b" missing "text/plain"
  expect drag "c" none
"#,
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&cases)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op":"expect-drag","target":"a","kind":"text/plain","present":true,"value":"A \"B\"","line":2},
            {"op":"expect-drag","target":"b","kind":"image/jpeg","present":true,"name":"山.jpg","line":3},
            {"op":"expect-drag","target":"b","kind":"text/plain","present":false,"line":4},
            {"op":"expect-drag","target":"c","present":false,"line":5}
        ])
    );
    for bad in [
        "",
        "has",
        "missing",
        "one",
        "none \"text/html\"",
        "missing \"text/plain\" == \"A\"",
        "has \"text/plain\" name",
    ] {
        assert!(
            contract::tests(&format!("test \"bad\"\n  expect drag \"card\" {bad}\n")).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn tap_and_type_expect_refusal_parse_and_emit_json() {
    let src = r#"test "refusals"
  tap "plain"
  tap "pending" expect refusal
  tap "btn" modifiers "Shift" expect refusal
  tap "menu" contextmenu expect refusal
  tap "chart" pinch 2 at 4 -2 expect refusal
  type "ok" "2000-01-01"
  type "day" "1970-01-01" expect refusal
  type "day" "1970-01-01" append expect refusal
"#;
    let tests = contract::tests(src).unwrap();
    let steps = &tests[0].steps;
    assert_eq!(steps.len(), 8);
    assert!(matches!(
        &steps[0],
        Step::Tap {
            target,
            form: TapForm::Press,
            ..
        } if target == "plain"
    ));
    assert!(matches!(
        &steps[1],
        Step::TapRefusal {
            target,
            form: TapForm::Press,
            ..
        } if target == "pending"
    ));
    assert!(matches!(
        &steps[2],
        Step::TapRefusal {
            target,
            form: TapForm::Press,
            modifiers,
            ..
        } if target == "btn" && modifiers == "Shift"
    ));
    assert!(matches!(
        &steps[3],
        Step::TapRefusal {
            target,
            form: TapForm::Contextmenu,
            ..
        } if target == "menu"
    ));
    assert!(matches!(
        &steps[4],
        Step::TapRefusal {
            target,
            form: TapForm::Pinch {
                scale,
                at: Some((x, y)),
            },
            ..
        } if target == "chart" && *scale == 2.0 && *x == 4.0 && *y == -2.0
    ));
    assert!(matches!(
        &steps[5],
        Step::Type {
            target,
            text,
            append: false,
            ..
        } if target == "ok" && text == "2000-01-01"
    ));
    assert!(matches!(
        &steps[6],
        Step::TypeRefusal {
            target,
            text,
            append: false,
            ..
        } if target == "day" && text == "1970-01-01"
    ));
    assert!(matches!(
        &steps[7],
        Step::TypeRefusal {
            target,
            text,
            append: true,
            ..
        } if target == "day" && text == "1970-01-01"
    ));

    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(
        json[0]["steps"],
        serde_json::json!([
            {"op": "tap", "target": "plain", "form": "press", "line": 2},
            {"op": "tap", "target": "pending", "form": "press", "expectRefusal": true, "line": 3},
            {"op": "tap", "target": "btn", "form": "press", "modifiers": "Shift", "expectRefusal": true, "line": 4},
            {"op": "tap", "target": "menu", "form": "contextmenu", "expectRefusal": true, "line": 5},
            {"op": "tap", "target": "chart", "form": "pinch", "scale": 2, "at": [4, -2], "expectRefusal": true, "line": 6},
            {"op": "type", "target": "ok", "text": "2000-01-01", "append": false, "line": 7},
            {"op": "type", "target": "day", "text": "1970-01-01", "append": false, "expectRefusal": true, "line": 8},
            {"op": "type", "target": "day", "text": "1970-01-01", "append": true, "expectRefusal": true, "line": 9},
        ])
    );

    for bad in [
        "tap \"pending\" expect",
        "tap \"pending\" expect acceptance",
        "tap \"pending\" expect refusal extra",
        "tap \"pending\" expect refusal expect refusal",
        "tap \"btn\" expect refusal modifiers \"Shift\"",
        "type \"day\" \"1970-01-01\" expect",
        "type \"day\" \"1970-01-01\" expect 409",
        "type \"day\" \"1970-01-01\" expect refusal extra",
        "type \"day\" \"1970-01-01\" expect refusal append",
    ] {
        let err = contract::tests(&format!("test \"bad\"\n  {bad}\n")).unwrap_err();
        if bad.ends_with("expect")
            || bad.contains("expect acceptance")
            || bad.contains("expect 409")
        {
            assert!(err.message.contains("expect refusal"), "{bad}: {err}");
        }
    }
}

#[test]
fn state_literals_preserve_option_and_list_structure() {
    let tests = contract::tests(
        r#"test "structured":
  expect state tags == ["blue", "red"]
  expect state score == some(-2)
  expect state marks in [] [some(3), none]
"#,
    )
    .unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    let steps = &json[0]["steps"];
    assert_eq!(steps[0]["value"], serde_json::json!(["blue", "red"]));
    assert_eq!(steps[1]["value"], serde_json::json!({"some": -2}));
    assert_eq!(
        steps[2]["value"],
        serde_json::json!([[], [{"some": 3}, null]])
    );
    for bad in ["some()", "some(n)", "[1 + 1]", "[some(1), n]", "[1, 2"] {
        assert!(contract::tests(&format!("test \"bad\"\n  expect state x == {bad}\n")).is_err());
    }
    let nested = format!("{}0{}", "[".repeat(100), "]".repeat(100));
    let bad = format!("test \"bad\"\n  expect state x == {nested}\n");
    assert_eq!(
        contract::tests(&bad).unwrap_err().id,
        "syntax-expression-depth"
    );
}

mod pointer;
