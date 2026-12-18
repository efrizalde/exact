use super::*;

#[test]
fn a_timer_refresh_settles_before_the_clock_leaves_its_deadline() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Item = { id: number }
source getItem() -> Item:
  url "https://fixture.example/item"
component App:
  state seen = 0
  state recorded = 0
  state atLoad = -1
  resource item = getItem() as shape Item else empty()
  task check mount:
    after(10, load)
  task sample mount:
    after(10, observe)
  action load:
    refresh item
  action observe:
    atLoad = item.id
  task reflect when item.id > 0 key=item.id:
    after(1, record)
  action record:
    seen = item.id
    recorded = performanceNow()
  view:
    text "Sample"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"answer fetch "https://fixture.example/item" with 200 {"id":0}
test "single"
  clock data
  answer fetch "https://fixture.example/item" with 200 {"id":1}
  clock +12
  expect state atLoad == 0
  expect state seen == 1
  expect state recorded == 11
test "split"
  clock data
  answer fetch "https://fixture.example/item" with 200 {"id":1}
  clock +10
  expect state seen == 0
  clock +2
  expect state seen == 1
  expect state recorded == 11
test "settle after a partial advance"
  clock data
  answer fetch "https://fixture.example/item" with 200 {"id":1}
  clock +10.5
  clock data
  expect state seen == 0
  clock settle
  expect state seen == 1
  expect state recorded == 11
test "unanswered"
  expect request GET "https://fixture.example/item"
  pass fetch "https://fixture.example/item"
  clock +12
  expect request GET "https://fixture.example/item"
  expect state seen == 0
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert_eq!(
        outcome.text,
        "4 tests, 0 failed",
        "{:?}",
        failures(&outcome)
    );
    let tests = &outcome.result["tests"];
    assert_eq!(tests[0]["inputs"], tests[1]["inputs"]);
    assert_eq!(tests[0]["checkpoint"], tests[1]["checkpoint"]);
}

#[test]
fn clock_settle_runs_after_one_and_leaves_later_timers_pending() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state seen = 0
  task check mount:
    after(1, record)
  task later mount:
    after(3, record)
  action record:
    seen = seen + 1
  view:
    text "Sample"

test "advance only to deadlines within one millisecond"
  clock data
  expect state seen == 0
  clock settle
  expect state seen == 1
  clock settle
  expect state seen == 1
  clock +1.5
  expect state seen == 1
  clock settle
  expect state seen == 2
  clock settle
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    assert_eq!(out.text, "1 tests, 0 failed", "{:?}", out.findings);
    assert_eq!(
        out.result["tests"][0]["inputs"],
        serde_json::json!(["open /", "clock +1", "clock +1.5", "clock +0.5"])
    );
}

#[test]
fn clock_settle_reports_only_work_left_after_sixteen_rounds() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state fires = 0
  task pulse when fires < 17:
    every(1, tick)
  action tick:
    fires = fires + 1
  view:
    text "Sample"

test "sixteen remaining"
  clock +1
  clock settle
  expect state fires == 17
test "seventeen remaining"
  clock settle
"#,
    )
    .unwrap();
    let out = exact_test(&dir.0, "app.contract");
    let ran = failures(&out);
    assert_eq!(ran.len(), 2, "{out:?}");
    assert!(ran[0].1.is_empty(), "{ran:?}");
    assert_eq!(ran[1].1.len(), 1, "{ran:?}");
    assert!(ran[1].1[0].contains("16 rounds"), "{ran:?}");
    assert_eq!(
        out.result["tests"][1]["inputs"].as_array().unwrap().len(),
        17
    );
}

#[test]
fn the_clock_limit_counts_both_timers_and_resets_at_each_step() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"type Item = { id: number }
source getItem() -> Item:
  url "https://fixture.example/item"
component App:
  resource item = getItem() as shape Item else empty()
  task first mount:
    after(1, load)
  task second mount:
    after(2, load)
  action load:
    refresh item
  state t = 0
  state fires = 0
  task tick mount:
    every(30000, update)
  task refresh mount:
    every(60000, update)
  action update:
    t = performanceNow()
    fires = fires + 1
  view:
    text `time ${t}`
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"answer fetch "https://fixture.example/item" with 200 {"id":1}
test "one day later"
  clock +86400000
  expect state t == 86400000
test "two half days"
  clock +43200000
  expect state fires == 2160
  clock +43200000
  expect state fires == 4320
  expect state t == 86400000
test "outside the clock range"
  clock +9007199254740992
"#,
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    let ran = failures(&outcome);
    assert_eq!(ran.len(), 3, "{outcome:?}");
    assert_eq!(ran[0].1.len(), 1, "{ran:?}");
    let reason = &ran[0].1[0];
    assert!(reason.contains("4096 timer fires"), "{reason}");
    assert!(
        reason.contains("Split the advance into smaller `clock +N` steps"),
        "{reason}"
    );
    // After two refreshes and 4,093 ticks, only the first of the two
    // callbacks due at 81,900,000 ms fits. The three replies cost no fires.
    let inputs = outcome.result["tests"][0]["inputs"].as_array().unwrap();
    assert_eq!(inputs.len(), 1 + 3 + 4096);
    assert_eq!(inputs.last().unwrap(), "clock +30000");
    assert!(ran[1].1.is_empty(), "{ran:?}");
    assert_eq!(ran[2].1, ["the Contract test's Clock was refused"]);
}

#[test]
fn a_timer_action_refused_on_the_last_allowed_fire_keeps_its_cause() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"component App:
  state count = 0
  state label = ""
  task pulse mount:
    every(10, tick)
  task delayed mount:
    after(40955, finish)
  action tick:
    count = count + 1
  action finish:
    label = range(count / 2).join(",")
  view:
    text label
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        "test \"fault after 4095 ticks\"\n  clock +50000\n",
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    let ran = failures(&outcome);
    assert_eq!(ran.len(), 1, "{outcome:?}");
    assert_eq!(ran[0].1.len(), 1, "{ran:?}");
    let reason = &ran[0].1[0];
    assert!(reason.contains("range requires"), "{reason}");
    assert!(!reason.contains("timer fires"), "{reason}");
}
