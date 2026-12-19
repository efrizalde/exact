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
    let prepare = crate::lists::WindowTarget::Prepare(None);
    assert!(s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.measure_window(id, 21.75, prepare).unwrap().reached_start);
    assert!(!s.report_window(id, 21.75).unwrap().reached_start);
    assert!(!s.measure_window(id, 22.25, prepare).unwrap().reached_start);
    assert!(!s.measure_window(id, 21.75, prepare).unwrap().reached_start);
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

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
fn uikit_list(source: &str, height: i32) -> (Session, SlotId) {
    let plan = contract::compile(source).unwrap();
    let s = crate::boot_selected(
        &plan,
        1,
        Constraints::new(120 * 64, height * 64),
        "/",
        0.,
        crate::DYNAMIC.in_column(crate::StyleColumn::Ios),
    )
    .unwrap();
    let id = s.target("window").unwrap();
    (s, id)
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_keeps_mounted_cards_for_the_return_from_either_edge() {
    let source = r#"component App:
  state page = 0
  action replace:
    page = page + 1
  view:
    list virtualized=true listStyle="none" height=96 width=120 estimated-item-height=72 testId="window":
      for i in range(12) key=`${page}-${i}`:
        column height=72:
          for j in range(14) key=j:
            text `Item ${i}.${j}` height=5
"#;
    for option in [
        "reachstart=replace",
        "reachend=replace",
        "scrollFollowEnd=true",
    ] {
        let (mut s, id) = uikit_list(
            &source.replace("listStyle", &format!("{option} listStyle")),
            96,
        );
        for at in [0., 36., 0.] {
            settle(&mut s, id, at);
        }
        assert_eq!(mounted_rows(&s, id), [0, 1, 2], "{option}");
    }
    for (edge, direction, first) in [(0., 1., 0), (768., -1., 8)] {
        let (mut s, id) = uikit_list(source, 96);
        settle(&mut s, id, edge);
        assert_eq!(mounted_rows(&s, id).len(), 3, "no extra cards on opening");
        let quiet = s.window_quiet_interval(id).unwrap();
        let back = edge + direction * 36.;
        settle(&mut s, id, back);
        assert_eq!(mounted_rows(&s, id), (first..first + 4).collect::<Vec<_>>());
        let slots = |s: &Session| {
            s.list(id)
                .unwrap()
                .mounted
                .iter()
                .map(|m| m.slot)
                .collect::<Vec<_>>()
        };
        let before = slots(&s);
        for at in [edge, edge, back, edge] {
            settle(&mut s, id, at);
            assert_eq!(slots(&s), before);
            if at == edge {
                assert_eq!(s.window_quiet_interval(id), Some(quiet));
            }
            assert_eq!(s.window_position(id), Some((at, 768.)));
        }
        s.action(exact_plan::ActionsId(0), &[]).unwrap();
        drain(&mut s);
        assert_eq!(
            mounted_rows(&s, id).len(),
            3,
            "no spare cards after replacement"
        );
    }
}

#[cfg(not(any(exact_host_appkit, exact_android_canvas)))]
#[test]
fn uikit_crossing_a_tall_card_keeps_the_previous_card_for_the_next_report() {
    let source = r#"component App:
  view:
    list virtualized=true listStyle="none" height=800 width=120 estimated-item-height=1768 testId="window":
      for i in range(12) key=i:
        view height=1768 testId=`card-${i}`
"#;
    let (mut s, id) = uikit_list(source, 800);
    for at in [0., 240., 2080.] {
        settle(&mut s, id, at);
    }
    assert_eq!(mounted_rows(&s, id), [0, 1, 2, 3]);
    let card = s.target("card-2").unwrap();
    // A series of 80-point steps can stay quiet for more than three viewports.
    assert!(s.window_quiet_interval(id).unwrap().1 >= 5520.);
    settle(&mut s, id, 5600.);
    assert_eq!(mounted_rows(&s, id), [2, 3]);
    assert!(s.window_quiet_interval(id).is_none());
    settle(&mut s, id, 5680.);
    assert_eq!(mounted_rows(&s, id), [2, 3, 4]);
    assert_eq!(s.target("card-2"), Some(card));
    settle(&mut s, id, 16000.);
    assert_eq!(mounted_rows(&s, id), [8, 9]);
}
