use super::*;
use crate::lists::index::work::entries;
use crate::state::work_tests::allocation_work;

#[test]
fn matching_measurements_leave_mounted_keys_alone() {
    let measure = |len| {
        let source = r#"component App
  view
    list listStyle="none" virtualized=true initial-item-count=3 estimated-item-height=5 height=96 width=120 testId="window"
      for i in range(200) key=`prefix-${i}`
        view height=5 testId=`row-${i}`
"#.replace("prefix", &"x".repeat(len));
        let mut s = boot(&source);
        let id = s.target("window").unwrap();
        settle(&mut s, id, 0.);
        let first = s.report_window(id, 102.).unwrap();
        assert!(!first.measured);
        drain(&mut s);
        let row = s.target("row-45").unwrap();
        let ready = |s: &Session| s.list(id).unwrap().index.borrow().is_measured_at(45);
        assert!(!ready(&s));
        s.limits().outcome_records = s.core().outcomes().len();
        assert!(s.report_window(id, 102.).is_err());
        assert!(!ready(&s), "refusal must roll back measured heights");
        s.limits().outcome_records = usize::MAX;
        let (calls, bytes) = allocation_work(|| {
            let next = s.report_window(id, 102.).unwrap();
            assert!(next.measured);
            assert_eq!((next.offset, next.maximum), (102., 904.));
        });
        assert!(ready(&s));
        assert_eq!(s.target("row-45"), Some(row));
        assert!(s.take_revision().is_none());
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= 102. && hi > 102.);
        let before = entries();
        let (_, moved) = allocation_work(|| {
            let next = s.report_window(id, 102.25).unwrap();
            assert!(next.measured);
            assert_eq!(next.offset, 102.25);
        });
        let visited = entries() - before;
        eprintln!("prefix={len} confirmation={bytes} step={moved} calls={calls} entries={visited}");
        assert!(visited <= 512, "scanned the index again: {visited} entries");
        assert_eq!(s.window_position(id), Some((102.25, 904.)));
        assert_eq!(s.target("row-45"), Some(row));
        assert!(s.take_revision().is_none());
        assert!(
            bytes <= 8 * 1024,
            "rebuilt the measured window in {bytes} bytes"
        );
        assert!(
            moved <= 8 * 1024,
            "rebuilt the window on a small step: {moved}"
        );
        bytes
    };
    let short = measure(8);
    let long = measure(1024);
    assert!(long <= short + 512, "copied row keys: {short} to {long}");
}

#[test]
fn a_small_step_can_cross_a_reach_margin_without_changing_rows() {
    let mut s = boot(
        r#"component App
  state seen = false
  action reached
    seen = true
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=96 width=120 reach-margin="2px" reachstart=reached testId="window"
      for i in range(100) key=i
        view height=20
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 22.25);
    let held = mounted_rows(&s, id);
    assert!(s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.measure_window(id, 21.75, false).unwrap().reached_start);
    assert!(!s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.measure_window(id, 22.25, false).unwrap().reached_start);
    assert!(!s.measure_window(id, 21.75, false).unwrap().reached_start);
    assert!(s.report_window(id, 21.75).unwrap().reached_start);
    assert_eq!(mounted_rows(&s, id), held);
    assert!(s.take_revision().is_none());
}

#[test]
fn changed_row_heights_still_refill_a_nested_window_at_rest() {
    let mut s = boot(
        r#"component App
  state short = false
  action shrink
    short = true
  view
    column
      for group in [1] key=group
        list listStyle="none" virtualized=true estimated-item-height=8 height=96 width=120 testId="window"
          for i in range(200) key=i
            view height=(short ? 4 : 8) testId=`row-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let first = s.target("row-0").unwrap();
    assert!(s.target("row-26").is_none());
    s.action(exact_plan::ActionsId(0), &[]).unwrap();
    drain(&mut s);
    assert!(s.window_quiet_interval(id).is_none());
    settle(&mut s, id, 0.);
    assert_eq!(s.target("row-0"), Some(first));
    let count = if cfg!(exact_host_appkit) { 51 } else { 48 };
    assert_eq!(mounted_rows(&s, id), (0..count).collect::<Vec<_>>());
    assert!(s.target(&format!("row-{}", count - 1)).is_some());
    assert!(s.target(&format!("row-{count}")).is_none());
    assert!(s.window_quiet_interval(id).is_some());
    let extent = 200. * 8. - count as f64 * 4. - 96.;
    assert_eq!(s.window_position(id), Some((0., extent)));
}

#[test]
fn a_matching_window_retires_the_last_measured_read_of_a_cell() {
    let mut s = boot(
        r#"component App
  state label = "old"
  action change
    label = "new"
  view
    column
      button press=change aria-label="Change" testId="change" height=24
      for group in [1] key=group
        list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
          for i in range(32) key=i
            Row(i=i, label=label)

component Row
  props
    i: number
    label: string
  state shown = true
  action hide
    shown = false
  view
    button press=hide testId=`hide-${i}` height=24 aria-label="Hide"
      text (shown && i == 0 ? label : "fixed") testId=`text-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 2.);
    let rows = mounted_rows(&s, id);
    let text = s.target("text-0").unwrap();
    assert_eq!(s.reader().get(text).unwrap().text, "old");
    s.dispatch(s.target("hide-0").unwrap(), EventKind::Press, None)
        .unwrap();
    drain(&mut s);
    settle(&mut s, id, 2.25);
    assert_eq!(mounted_rows(&s, id), rows);
    assert_eq!(s.reader().get(text).unwrap().text, "fixed");
    let before = s.core().table_work().read().ports_visited;
    s.dispatch(s.target("change").unwrap(), EventKind::Press, None)
        .unwrap();
    assert_eq!(s.core().table_work().read().ports_visited, before);
    assert_eq!(s.reader().get(text).unwrap().text, "fixed");
}
