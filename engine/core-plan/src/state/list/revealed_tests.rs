//! A row a scroll reveals settles as one an action reveals: its carried columns'
//! journal, and the extent its own state gives it.
use super::*;

fn boot(source: &str) -> Session {
    let plan = contract::compile(source).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 250 * 64)).unwrap();
    drain(&mut s);
    s
}

fn drain(s: &mut Session) {
    while let Some(revision) = s.take_revision() {
        s.acknowledge(revision.epoch).unwrap();
    }
}

fn settle(s: &mut Session, id: SlotId, mut at: f64) {
    for _ in 0..10 {
        let f = s.report_window(id, at).unwrap();
        drain(s);
        if f.measured && f.offset == at {
            return;
        }
        at = f.offset;
    }
    panic!("rows did not settle");
}

pub(super) fn mounted_rows(s: &Session, id: SlotId) -> Vec<usize> {
    s.list(id)
        .unwrap()
        .mounted
        .iter()
        .filter_map(|m| match m.child {
            Child::Row(i) => Some(i),
            _ => None,
        })
        .collect()
}

#[test]
fn replacing_every_list_key_clamps_the_previous_reading_offset() {
    let mut s = boot(
        r#"component App
  state rows = range(80)
  action replace(items: number[])
    rows = items
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=100 width=120 testId="list"
      for i in rows key=i
        view height=20
"#,
    );
    let id = s.target("list").unwrap();
    settle(&mut s, id, 420.);
    for (keys, expected) in [(100..180, 420.), (200..210, 100.)] {
        let items = Value::list(keys.map(|i| Value::Number(i.into())).collect());
        s.action(exact_plan::ActionsId(0), &[items]).unwrap();
        drain(&mut s);
        assert_eq!(s.list(id).unwrap().offset, expected);
    }
}

#[test]
fn late_row_heights_preserve_the_reading_row_in_the_native_placement() {
    let mut s = boot(
        r#"component App
  state extra = 0
  action resize(n: number)
    extra = n
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=100 width=120 testId="list"
      for i in range(80) key=i
        view height=(i == 19 || i == 22 ? 20 + extra : 20)
"#,
    );
    let id = s.target("list").unwrap();
    settle(&mut s, id, 405.);
    let initial = s.list_placement(id).unwrap().shift;
    for extra in [18., 7., 0.] {
        s.action(exact_plan::ActionsId(0), &[Value::Number(extra)])
            .unwrap();
        drain(&mut s);
        let at = s.window_position(id).unwrap().0;
        settle(&mut s, id, at);
        let (offset, maximum) = s.window_position(id).unwrap();
        assert_eq!((offset, maximum), (405. + extra, 1500. + 2. * extra));
        assert_eq!(
            s.first_visible_row(id, offset, 100.),
            Some((Value::some(Value::str("20")), 5.))
        );
        assert_eq!(s.list_placement(id).unwrap().shift - initial, extra);
        settle(&mut s, id, 405. + extra);
        assert_eq!(s.list_placement(id).unwrap().shift - initial, extra);
    }
}

#[test]
fn removing_reading_rows_keeps_the_surviving_row_at_its_screen_position() {
    let mut s = boot(
        r#"component App
  state rows = range(80)
  action replace(items: number[])
    rows = items
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=100 width=120 testId="list"
      for i in rows key=i
        view height=(i == 21 ? 38 : 20)
"#,
    );
    let id = s.target("list").unwrap();
    settle(&mut s, id, 425.);
    let position = |s: &Session, row| {
        let list = s.list(id).unwrap();
        list.index.borrow().prefix(row).unwrap() - list.offset
    };
    let before = position(&s, 23);
    assert_eq!(before, 53.);
    let keys = (0..80).filter(|i| *i != 21 && *i != 22);
    let items = Value::list(keys.map(|i| Value::Number(i.into())).collect());
    s.action(exact_plan::ActionsId(0), &[items]).unwrap();
    assert_eq!(position(&s, 21), before);

    let replace_range = |s: &mut Session, keys: Range<i32>| {
        let items = Value::list(keys.map(|i| Value::Number(i.into())).collect());
        s.action(exact_plan::ActionsId(0), &[items]).unwrap();
        drain(s);
    };
    replace_range(&mut s, 0..80);
    replace_range(&mut s, -20..80);
    settle(&mut s, id, 25.);
    replace_range(&mut s, -18..80);
    assert_eq!(s.window_position(id).unwrap().0, 0.);
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_reading_row_tracks_keyed_edits_between_scroll_reports() {
    let mut s = boot(
        r#"component App
  state rows = range(80)
  action replace(items: number[])
    rows = items
  view
    list listStyle="none" virtualized=true estimated-item-height=20 height=100 width=120 testId="list"
      for i in rows key=i
        view height=20
"#,
    );
    let id = s.target("list").unwrap();
    let replace = |s: &mut Session, range: core::ops::Range<i32>| {
        let items = Value::list(range.map(|i| Value::Number(i.into())).collect());
        s.action(exact_plan::ActionsId(0), &[items]).unwrap();
        drain(s);
    };
    let placement = |s: &Session| {
        let p = s.list_placement(id).unwrap();
        assert_eq!(p.end_slack, 0.);
        (p.count, p.shift)
    };
    settle(&mut s, id, 0.);
    replace(&mut s, -2..80);
    assert_eq!(placement(&s), (82, 0.));
    settle(&mut s, id, 413.);
    replace(&mut s, -5..80);
    replace(&mut s, -5..84);
    assert_eq!(placement(&s), (89, 60.));
    replace(&mut s, -3..86);
    assert_eq!(placement(&s), (89, 20.));
    assert_eq!(s.window_position(id).unwrap().0, 433.);
    settle(&mut s, id, 433.);
    replace(&mut s, 300..400);
    assert_eq!(placement(&s), (100, 20.));
}

#[test]
fn first_clip_step_has_a_bounded_reserve_at_either_mac_list_edge() {
    let source = r#"component App
  state seen = false
  action reached
    seen = true
  view
    list listStyle="none" virtualized=true initial-item-count=3 estimated-item-height=5 height=96 width=120 testId="window"
      for i in range(200) key=i
        view height=5 testId=`row-${i}`
"#;
    for option in [
        "",
        "reachend=reached",
        "reachstart=reached",
        "scrollFollowEnd=true",
    ] {
        for (edge, direction) in [(0., 1.), (904., -1.)] {
            let mut s = boot(&source.replace("listStyle", &format!("{option} listStyle")));
            let id = s.target("window").unwrap();
            assert_eq!(mounted_rows(&s, id), [0, 1, 2]);
            settle(&mut s, id, edge);
            let live = mounted_rows(&s, id);
            if cfg!(exact_host_appkit) && option.is_empty() {
                let start = (edge + direction * 102.) as usize;
                for i in start / 5..(start + 96).div_ceil(5) {
                    assert!(
                        live.contains(&i),
                        "row {i} missing on the first step from {edge}"
                    );
                }
                assert_eq!(live.len(), 41);
                // A run of small movements must request rows before a
                // projected step reaches two fifths of the viewport.
                let (lo, hi) = s.window_quiet_interval(id).unwrap();
                let quiet = if direction > 0. { hi - edge } else { edge - lo };
                assert!((33.0..38.4).contains(&quiet), "quiet for {quiet} at {edge}");
            } else {
                assert_eq!(live.len(), 39, "{option} at {edge}");
            }
            settle(&mut s, id, edge);
            assert_eq!(mounted_rows(&s, id), live);
        }
    }
}

#[test]
fn compact_jumps_spend_clipped_mac_buffer_on_the_return_side() {
    let source = r#"component App
  state seen = false
  state page = 0
  action replace
    page = 1
  action reached
    seen = true
  view
    list listStyle="none" virtualized=true estimated-item-height=5 height=100 width=120 testId="window"
      for i in range(200) key=`${page}-${i}`
        view height=5 testId=`row-${i}`
"#;
    for option in [
        "",
        "reachstart=reached",
        "reachend=reached",
        "scrollFollowEnd=true",
    ] {
        let mut s = boot(&source.replace("listStyle", &format!("{option} listStyle")));
        let id = s.target("window").unwrap();
        settle(&mut s, id, 0.);
        let reuse = cfg!(exact_host_appkit) && option.is_empty();
        for (at, ordinary, shifted) in [
            (0., 0..27, 0..38),
            (10., 0..29, 0..38),
            (900., 175..200, 162..200),
            (885., 172..200, 162..200),
        ] {
            settle(&mut s, id, 450.);
            let middle = if reuse { 81..119 } else { 85..117 };
            assert_eq!(mounted_rows(&s, id), middle.collect::<Vec<_>>());
            settle(&mut s, id, at);
            let expected = if reuse { shifted } else { ordinary };
            assert_eq!(
                mounted_rows(&s, id),
                expected.collect::<Vec<_>>(),
                "{option} at {at}"
            );
            assert!(s.window_quiet_interval(id).is_none());
            let live = mounted_rows(&s, id);
            settle(&mut s, id, at);
            assert_eq!(mounted_rows(&s, id), live);
            // Even a subpixel step ends a discontinuous jump.
            settle(&mut s, id, if at < 450. { at + 0.5 } else { at - 0.5 });
            assert!(s.list(id).unwrap().jump_buffer.is_none());
            if option.is_empty() {
                assert!(s.window_quiet_interval(id).is_some());
            }
            assert!(mounted_rows(&s, id).len() >= 40, "{option} at {at}");
        }
        if option.is_empty() {
            // Replacing every key keeps the reading position before the next clip report.
            settle(&mut s, id, 450.);
            settle(&mut s, id, 900.);
            s.action(exact_plan::ActionsId(0), &[]).unwrap();
            drain(&mut s);
            assert_eq!(s.window_position(id), Some((900., 900.)));
            let start = if reuse { 162 } else { 175 };
            assert_eq!(mounted_rows(&s, id), (start..200).collect::<Vec<_>>());
            if reuse {
                // Straddling another row needs 39 slots. The spacer cannot
                // supply a row view. Retain the other 38 through repeated jumps.
                for edge in [0., 900., 0.] {
                    settle(&mut s, id, 451.);
                    assert_eq!(mounted_rows(&s, id), (81..119).collect::<Vec<_>>());
                    let first = if edge == 0. { 0 } else { 162 };
                    for _ in 0..2 {
                        settle(&mut s, id, edge);
                        assert_eq!(
                            mounted_rows(&s, id),
                            (first..first + 38).collect::<Vec<_>>()
                        );
                    }
                }
            }
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn a_measured_zero_height_gap_does_not_spend_a_mac_row_on_a_jump() {
    let mut s = boot(
        r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=5 height=100 width=120 testId="window"
      for i in range(200) key=i
        view height=(i == 100 ? 0 : 5) testId=`row-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    settle(&mut s, id, 450.);
    // The 39 positions still need only 38 rows after measuring the gap.
    let expected = (81..120).filter(|&i| i != 100).collect::<Vec<_>>();
    for _ in 0..2 {
        settle(&mut s, id, 450.);
        assert_eq!(mounted_rows(&s, id), expected);
    }

    // Vary the available rows, including a shortfall on either side of
    // the gap. The compact band must fit even when it needs new slots.
    let mut list = s.list(id).unwrap().clone();
    list.mounted.retain(|m| matches!(m.child, Child::Row(_)));
    let index = list.index.borrow();
    for slots in (30..=38).rev() {
        list.mounted.truncate(slots);
        for offset in [0., 8., 364., 450., 451., 541., 887., 895.] {
            list.offset = offset;
            let window = list.row_window(&index, 100.).unwrap();
            let rows = window
                .segments
                .iter()
                .cloned()
                .flatten()
                .collect::<Vec<_>>();
            let start = (offset - 25.).clamp(0., 835.);
            let compact = index
                .window_led(start, 160., [0., 0.], [None, None])
                .unwrap();
            let required = compact.segments.into_iter().flatten().collect::<Vec<_>>();
            assert!(required.iter().all(|row| rows.contains(row)));
            assert_eq!(rows.len(), slots.max(required.len()));
            assert!(!rows.contains(&100));
            assert_eq!(window.overscan, rows[0]..rows.last().unwrap() + 1);
        }
    }
}

#[cfg(any(exact_host_appkit, target_os = "windows"))]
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
        let (calls, bytes) = super::super::work_tests::allocation_work(|| {
            let next = s.report_window(id, 102.).unwrap();
            assert!(next.measured);
            assert_eq!((next.offset, next.maximum), (102., 904.));
        });
        assert!(ready(&s));
        assert_eq!(s.target("row-45"), Some(row));
        assert!(s.take_revision().is_none());
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= 102. && hi > 102.);
        (calls, bytes)
    };
    let (short_calls, short) = measure(8);
    let (long_calls, long) = measure(1024);
    eprintln!("matching measurement: {short_calls}/{short} vs {long_calls}/{long}");
    assert!(
        long <= 32 * 1024,
        "rebuilt the measured window in {long} bytes"
    );
    assert!(long <= short + 512, "copied row keys: {short} to {long}");
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_changed_row_heights_still_refill_a_nested_window_at_rest() {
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
    assert!(s.target("row-50").is_some());
    assert!(s.target("row-51").is_none());
    assert!(s.window_quiet_interval(id).is_some());
    assert_eq!(s.window_position(id), Some((0., 1300.)));
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_padded_list_keeps_loaded_rows_for_a_turn_at_either_edge() {
    let mut s = boot(
        r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(170) key=i
        view height=36 testId=`row-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    let limit = 4. + 170. * 36. + 8. - 728.;
    for (edge, direction) in [(limit, -1.), (0., 1.)] {
        for step in (0..=30).rev() {
            settle(
                &mut s,
                id,
                edge + direction * (72. + 172. * f64::from(step)),
            );
        }
        let before = mounted_rows(&s, id);
        settle(&mut s, id, edge);
        let rows = mounted_rows(&s, id);
        // Four clip movements can arrive before the first refill.
        let start = (edge + direction * 1200. - 4.) as usize;
        for i in start / 36..(start + 728).div_ceil(36) {
            assert!(before.contains(&i), "approach missed row {i}");
            assert!(rows.contains(&i), "dropped row {i} at {edge}");
        }
        assert!(rows.iter().all(|i| before.contains(i)));
        assert!(rows.len() <= 62);
    }
    // A jump to the opposite end can precede an opening step back before
    // the next report. Only spend slots that survived the previous turn.
    for (edge, direction) in [(limit, -1.), (0., 1.)] {
        let slots = mounted_rows(&s, id).len();
        settle(&mut s, id, edge);
        let rows = mounted_rows(&s, id);
        assert!(rows.len() <= slots);
        let start = (edge + direction * 819. - 4.) as usize;
        for i in start / 36..(start + 728).div_ceil(36) {
            assert!(rows.contains(&i), "missing row {i} after jumping to {edge}");
        }
    }
}

#[cfg(exact_host_appkit)]
fn continuous_mac_list() -> Session {
    boot(
        r#"component App
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" scroll=moved virtualized=true estimated-item-height=5 height=96 width=120 testId="window"
      for i in range(200) key=i
        view height=5 testId=`row-${i}`
"#,
    )
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_opening_reserve_counts_the_padding_at_both_edges() {
    let source = r#"component App
  state offset = 0
  action moved(x: number, y: number)
    offset = y
  view
    list listStyle="none" virtualized=true estimated-item-height=36 height=728 width=120 box-sizing="border-box" padding-top=4 padding-bottom=8 testId="window"
      for i in range(170) key=i
        view height=36 testId=`row-${i}`
"#;
    for handler in ["", "scroll=moved"] {
        for (edge, direction) in [(0., 1.), (5404., -1.)] {
            let mut s = boot(&source.replace("listStyle", &format!("{handler} listStyle")));
            let id = s.target("window").unwrap();
            settle(&mut s, id, edge);
            let rows = mounted_rows(&s, id);
            // AppKit can move nine eighths of the clip before the first reply.
            let start = (edge + direction * 819. - 4.) as usize;
            for i in start / 36..(start + 728).div_ceil(36) {
                assert!(rows.contains(&i), "missing row {i} at {edge}");
            }
            assert_eq!(rows.len(), if handler.is_empty() { 43 } else { 54 });
            if handler.is_empty() {
                let (lo, hi) = s.window_quiet_interval(id).unwrap();
                let quiet = if direction > 0. { hi - edge } else { edge - lo };
                assert!(
                    (240.0..290.).contains(&quiet),
                    "quiet for {quiet} at {edge}"
                );
            } else {
                assert!(s.window_quiet_interval(id).is_none());
            }
            settle(&mut s, id, edge);
            assert_eq!(mounted_rows(&s, id), rows);
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_continuous_scroll_covers_two_more_steps_after_the_first_report() {
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let mut s = continuous_mac_list();
        let id = s.target("window").unwrap();
        settle(&mut s, id, edge);
        assert_eq!(mounted_rows(&s, id).len(), 58);
        // A second and third movement can arrive before the next reply.
        settle(&mut s, id, edge + direction * 83.);
        let rows = mounted_rows(&s, id);
        let start = (edge + direction * 249.) as usize;
        for i in start / 5..(start + 96).div_ceil(5) {
            assert!(rows.contains(&i), "missing row {i} after leaving {edge}");
        }
        assert!(rows.len() <= 69);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_continuous_scroll_keeps_a_bounded_return_window() {
    let mut s = continuous_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    assert_eq!(mounted_rows(&s, id).len(), 58);
    for (edge, direction) in [(904., -1.), (0., 1.)] {
        let at = |distance: f64| edge + direction * distance;
        for n in (0..=36).rev() {
            let before = mounted_rows(&s, id);
            settle(&mut s, id, at(25. * f64::from(n)));
            let rows = mounted_rows(&s, id);
            assert!(rows.len() <= 101);
            assert!(rows.iter().filter(|i| !before.contains(i)).count() <= 11);
            if n < 4 {
                // The leading edge is already mounted. A reversal can use
                // every row we kept on the way in without a larger window.
                assert_eq!(rows, before, "changed the window near {edge} at {n}");
            }
        }
        assert!(s.window_quiet_interval(id).is_none());
        // A keyed edit can move the anchor away from the end before
        // another report. The same window budget must still hold.
        let mut moved = s.list(id).unwrap().clone();
        moved.offset = 452.;
        let window = moved.row_window(&moved.index.borrow(), 96.).unwrap();
        assert!(window.overscan.len() <= 101, "{:?}", window.overscan);
        for (distance, future) in [(0., 300.), (24., 300.), (72., 300.), (134., 380.)] {
            settle(&mut s, id, at(distance));
            let rows = mounted_rows(&s, id);
            let start = at(future) as usize;
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(rows.contains(&i), "missing row {i} after {distance}");
            }
            assert!(rows.len() <= 101);
        }
    }
    for direction in [-1., 1.] {
        // A reversal or two more forward steps can precede the next reply.
        for distance in [316., 246., 168., 86., 0.] {
            settle(&mut s, id, 452. + direction * distance);
        }
        let rows = mounted_rows(&s, id);
        for start in [452 - 2 * 86_usize, 452 + 2 * 86] {
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(rows.contains(&i), "missing row {i} on the way to {start}");
            }
        }
        assert!(rows.len() <= 101);
    }
}

#[cfg(exact_host_appkit)]
fn dense_mac_list() -> Session {
    boot(
        r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=5 height=96 width=120 testId="window"
      for i in range(200) key=i
        view height=5 testId=`row-${i}`
"#,
    )
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_dense_list_covers_acceleration_before_the_fast_buffer() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    for (edge, direction) in [(904., -1.), (0., 1.)] {
        let at = |distance: f64| edge + direction * distance;
        for i in (0..=30).rev() {
            settle(&mut s, id, at(64. + 27. * f64::from(i)));
        }
        // The first two movements add up to one report. The next
        // movement is 44 points, followed by two at 58 before a reply.
        for (distance, future) in [(108., 210.), (152., 268.)] {
            settle(&mut s, id, at(distance));
            let rows = mounted_rows(&s, id);
            let start = at(future) as usize;
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(rows.contains(&i), "missing row {i} at {future}");
            }
            // Two viewports and three steps, rounded out to whole rows.
            assert!(rows.len() <= (192_usize + 3 * 44).div_ceil(5) + 1);
        }
        settle(&mut s, id, at(160.));
        assert!(mounted_rows(&s, id).len() <= 59);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_fast_turn_covers_three_clip_steps_before_the_worker_catches_up() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    // The clip moved 805 points per callback in a 758 point viewport.
    // AppKit skipped the turn at the edge while it was already covered.
    let row_count = |s: &Session| {
        s.list(id)
            .unwrap()
            .mounted
            .iter()
            .filter(|m| matches!(m.child, Child::Row(_)))
            .count()
    };
    let step = 102.;
    assert_eq!(row_count(&s), 41);
    settle(&mut s, id, step);
    assert!(
        row_count(&s) <= 69,
        "the first step must not mount the entire fast buffer"
    );
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let offset = |n: f64| edge + direction * step * n;
        settle(&mut s, id, offset(2.));
        settle(&mut s, id, offset(1.));
        settle(&mut s, id, offset(2.));
        let mounted = &s.list(id).unwrap().mounted;
        for n in [3., 4., 5.] {
            let start = offset(n) as usize;
            let end = start + 96;
            for i in start / 5..end.div_ceil(5) {
                assert!(
                    mounted.iter().any(|m| m.child == Child::Row(i)),
                    "row {i} missing at {start}"
                );
            }
        }
        // One viewport behind, the visible rows and three steps ahead
        // span 498 points, including up to two partial rows.
        assert!((100..=101).contains(&row_count(&s)));
        // Keep the rows already paid for when approaching the other end.
        // The first step of the return can then reuse them immediately.
        for n in [3., 4., 5., 6., 7., 8., 7., 6.] {
            settle(&mut s, id, offset(n));
            let count = row_count(&s);
            assert!(
                (100..=101).contains(&count),
                "fast window of {count} at {n}"
            );
        }
        settle(&mut s, id, offset(6.) + direction * 10.);
        assert!(row_count(&s) <= 59, "release the fast lead on a slow step");
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_dense_list_spreads_the_first_fast_refill_over_two_movements() {
    // The two refills can each advance at most 128, 183 or 198 points
    // past the old window. Count partial five-point rows at either end.
    for (step, limit) in [(80usize, 26), (102, 37), (120, 40)] {
        for reverse in [false, true] {
            let mut s = dense_mac_list();
            let id = s.target("window").unwrap();
            let at = |n| if reverse { 904 - n * step } else { n * step };
            settle(&mut s, id, at(0) as f64);
            settle(&mut s, id, at(1) as f64);
            for n in [2, 3] {
                let before = mounted_rows(&s, id);
                settle(&mut s, id, at(n) as f64);
                let rows = mounted_rows(&s, id);
                let entered = rows.iter().filter(|i| !before.contains(i)).count();
                assert!(
                    entered <= limit,
                    "mounted {entered} rows at step {n} of {step} points"
                );
                // Keep the next two movements covered while growing, then
                // reach the normal three-step lead within the existing cap.
                let ahead = if n == 2 {
                    2 * step
                } else {
                    (3 * step).min(307)
                };
                let first = if reverse { at(n) - ahead } else { at(n) - 96 };
                let end = if reverse {
                    at(n) + 192
                } else {
                    at(n) + 96 + ahead
                };
                for i in first / 5..end.div_ceil(5) {
                    assert!(rows.contains(&i), "missing row {i} at step {n} of {step}");
                }
                assert!(rows.len() <= 101);
            }
            settle(&mut s, id, (at(3) + 10) as f64);
            assert!(mounted_rows(&s, id).len() <= 59);
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_sustained_scroll_covers_two_steps_just_under_a_viewport() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let at = |distance: f64| edge + direction * distance;
        settle(&mut s, id, edge);
        for distance in [74., 148.] {
            settle(&mut s, id, at(distance));
        }
        // Two steps exceed the 144-point buffer by less than one row.
        assert!(mounted_rows(&s, id).len() <= 69);
        for distance in [228., 308.] {
            settle(&mut s, id, at(distance));
        }
        let rows = mounted_rows(&s, id);
        let start = at(468.) as usize;
        for i in start / 5..(start + 96).div_ceil(5) {
            assert!(rows.contains(&i), "missing row {i} at {start}");
        }
        assert!(rows.len() <= 88, "oversized window of {} rows", rows.len());
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_full_speed_return_keeps_the_fast_window_across_a_quiet_turn() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let at = |distance: f64| edge + direction * distance;
        for distance in [742., 622., 502., 382., 262., 142.] {
            settle(&mut s, id, at(distance));
        }
        let before = mounted_rows(&s, id);
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= edge && edge <= hi);
        // The clip moved to the edge and back in the quiet band. Two
        // 119-point steps away look like a single 96-point report.
        settle(&mut s, id, at(238.));
        let rows = mounted_rows(&s, id);
        assert!(rows.len() <= before.len(), "grew the fast window");
        for distance in [357., 476.] {
            let start = at(distance) as usize;
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(rows.contains(&i), "missing row {i} at {start}");
            }
        }
        settle(&mut s, id, at(248.));
        assert!(mounted_rows(&s, id).len() <= 59, "release on a slow step");
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_accelerating_return_covers_two_steps_past_the_last_report() {
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let mut s = dense_mac_list();
        let id = s.target("window").unwrap();
        let at = |distance: f64| edge + direction * distance;
        for distance in [328., 252., 181.] {
            settle(&mut s, id, at(distance));
        }
        let approach = mounted_rows(&s, id);
        // The clip slows into the edge, then crosses the same positions
        // in reverse. AppKit can skip every report closer than 119.
        for (distance, future) in [(119., 252.), (181., 328.), (252., 408.)] {
            settle(&mut s, id, at(distance));
            let rows = mounted_rows(&s, id);
            if distance == 119. {
                let (lo, hi) = s.window_quiet_interval(id).unwrap();
                assert!(lo <= edge && edge <= hi);
                // Keep the farthest loaded row without adding more behind it.
                if direction > 0. {
                    assert_eq!(rows.last(), approach.last());
                } else {
                    assert_eq!(rows.first(), approach.first());
                }
            }
            let start = at(future) as usize;
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(
                    rows.contains(&i),
                    "missing row {i} at {future} after {distance}"
                );
            }
            assert!(rows.len() <= 77, "grew past four viewports");
        }
        // Acceleration grows the buffer as well as advancing it. Divide
        // the growth across these two refills and reach full lead by 408.
        for (distance, limit) in [(328., 23), (408., 26)] {
            let before = mounted_rows(&s, id);
            settle(&mut s, id, at(distance));
            let rows = mounted_rows(&s, id);
            let entered = rows.iter().filter(|i| !before.contains(i)).count();
            assert!(entered <= limit, "added {entered} rows at {distance}");
        }
        let start = at(648.) as usize;
        let rows = mounted_rows(&s, id);
        for i in start / 5..(start + 96).div_ceil(5) {
            assert!(rows.contains(&i), "missing row {i} after acceleration");
        }
        settle(&mut s, id, at(418.));
        assert!(mounted_rows(&s, id).len() <= 59);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_quiet_turn_preserves_loaded_rows_past_a_viewport_from_the_edge() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    for (edge, direction) in [(0., 1.), (904., -1.)] {
        let at = |distance: f64| edge + direction * distance;
        for distance in [707., 587., 467., 347., 227., 107.] {
            settle(&mut s, id, at(distance));
        }
        let before = mounted_rows(&s, id);
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= edge && edge <= hi);
        // The edge was quiet. The first full step back looks like four
        // points, and two more steps can arrive before the next reply.
        settle(&mut s, id, at(111.));
        let rows = mounted_rows(&s, id);
        for distance in [222., 333.] {
            let start = at(distance) as usize;
            for i in start / 5..(start + 96).div_ceil(5) {
                assert!(before.contains(&i), "approach missed row {i}");
                assert!(rows.contains(&i), "dropped row {i} on departure");
            }
        }
        assert!(rows.iter().all(|i| before.contains(i)), "mounted new rows");
        settle(&mut s, id, at(121.));
        assert!(mounted_rows(&s, id).len() <= 59, "release on a slow step");
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_second_turn_keeps_the_edge_ready_in_both_directions() {
    let mut s = dense_mac_list();
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    for (edge, direction, row) in [(0., 1., "row-0"), (904., -1., "row-199")] {
        let at = |distance: f64| edge + direction * distance;
        for distance in [686., 566., 446., 326., 206., 86.] {
            settle(&mut s, id, at(distance));
        }
        let slot = s.target(row).unwrap();
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= edge && edge <= hi);
        // The clip reached the edge without a report, turned, and can
        // return again before another worker reply.
        settle(&mut s, id, at(112.));
        assert_eq!(s.target(row), Some(slot), "lost {row} on the turn");
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= edge && edge <= hi);
        let rows = mounted_rows(&s, id);
        assert_eq!(
            rows.len(),
            71,
            "keep the forward lead and only the edge behind"
        );
        settle(&mut s, id, at(124.));
        assert!(s.target(row).is_none(), "release the edge on a slow step");
        // AppKit skipped the second visit to the edge. The short
        // reported step can be followed by another full-speed step.
        let next = at(244.) as usize;
        let rows = mounted_rows(&s, id);
        for i in next / 5..(next + 96).div_ceil(5) {
            assert!(rows.contains(&i), "missing row {i} on departure");
        }

        // A shorter approach has enough space for the forward lead
        // but would need a larger window to hold the edge as well.
        for distance in [182., 86.] {
            settle(&mut s, id, at(distance));
        }
        assert!(s.target(row).is_some());
        settle(&mut s, id, at(112.));
        assert!(s.target(row).is_none(), "do not grow to keep the edge");
        assert_eq!(mounted_rows(&s, id).len(), 68);
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn mac_reversal_keeps_the_loaded_return_rows_within_the_window_budget() {
    let mut s = boot(
        r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
      for i in range(100) key=i
        view height=24 testId=`row-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    let rows = |s: &Session| -> Vec<_> {
        s.list(id)
            .unwrap()
            .mounted
            .iter()
            .filter_map(|m| matches!(m.child, Child::Row(_)).then_some(m.slot.unwrap()))
            .collect()
    };
    settle(&mut s, id, 0.);
    assert_eq!(rows(&s).len(), 8, "opening the list must stay cheap");
    for (edge, direction) in [(0., 1.), (2304., -1.)] {
        settle(&mut s, id, edge + direction * 120.);
        settle(&mut s, id, edge + direction * 96.);
        let live = rows(&s);
        assert_eq!(live.len(), 12);
        for distance in [72., 48., 24., 0., 24., 48., 72., 96.] {
            let at = edge + direction * distance;
            settle(&mut s, id, at);
            assert_eq!(rows(&s), live, "row churn at {at}");
            let (lo, hi) = s.window_quiet_interval(id).unwrap();
            assert!(lo <= at && at <= hi);
        }
        settle(&mut s, id, edge + direction * 120.);
        assert_eq!(rows(&s).len(), 12);
        assert_ne!(rows(&s), live);

        // A faster approach has half a viewport more lead. Only the clipped
        // quarter can be used at 120, and never more than a viewport at 24.
        settle(&mut s, id, edge + direction * 216.);
        let approach = rows(&s);
        settle(&mut s, id, edge + direction * 120.);
        let near = rows(&s);
        assert_eq!(near.len(), 14);
        assert!(near.iter().filter(|r| approach.contains(r)).count() >= 9);
        settle(&mut s, id, edge + direction * 24.);
        let closer = rows(&s);
        assert_eq!(closer.len(), 13);
        assert!(closer.iter().all(|r| near.contains(r)));

        // A fast turn inside the quiet interval can look like a small
        // step away from the last report. Reuse the outgoing rows on
        // that first step, before the next report shows the full speed.
        settle(&mut s, id, edge + direction * 216.);
        settle(&mut s, id, edge + direction * 120.);
        let inbound = rows(&s);
        assert_eq!(inbound.len(), 14);
        let (lo, hi) = s.window_quiet_interval(id).unwrap();
        assert!(lo <= edge && edge <= hi);
        settle(&mut s, id, edge + direction * 144.);
        let outbound = rows(&s);
        assert_eq!(outbound.len(), inbound.len(), "dropped the fast buffer");
        assert_eq!(outbound.iter().filter(|r| inbound.contains(r)).count(), 12);
        settle(&mut s, id, edge + direction * 216.);
        let cruising = rows(&s);
        assert_eq!(cruising.len(), 14);
        assert_eq!(cruising.iter().filter(|r| outbound.contains(r)).count(), 11);
        settle(&mut s, id, edge + direction * 240.);
        assert_eq!(rows(&s).len(), 12, "a slow step in the middle stays small");

        // A much longer inbound fling must not carry its whole lead out.
        settle(&mut s, id, edge + direction * 288.);
        settle(&mut s, id, edge + direction * 120.);
        assert!(rows(&s).len() > 14);
        settle(&mut s, id, edge + direction * 144.);
        assert_eq!(rows(&s).len(), 14, "carry at most half an extra viewport");

        // After a compact jump, the requested lead can exceed the mounted span.
        settle(&mut s, id, edge + direction * 672.);
        settle(&mut s, id, edge + direction * 120.);
        settle(&mut s, id, edge + direction * 48.);
        assert_eq!(rows(&s).len(), 10);
        settle(&mut s, id, edge + direction * 96.);
        assert_eq!(rows(&s).len(), 13, "only the new step may grow the window");
    }
    settle(&mut s, id, 0.);
    assert!(s.window_quiet_interval(id).is_none());
    assert!(rows(&s).len() < 8, "keep distant jumps compact");
}

const INVALID: &str = "invalid tabIndex value; unset";

fn invalid_lines(s: &Session) -> usize {
    s.journal().iter().filter(|l| *l == INVALID).count()
}

/// Rows from the fiftieth on carry `bad` as their tab index. Revealed by a scroll after
/// `spoil`, or spoiled by the action while mounted, each turn journals the unset once.
#[test]
fn a_scroll_and_an_action_journal_a_revealed_invalid_column_alike() {
    let source = r#"component App
  state bad = 3
  action spoil
    bad = 3.5
  view
    column
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
        for i in range(100) key=i
          view height=24 tabindex=(i >= 50 ? bad : 3) testId=`row-${i}`
"#;
    let mut scrolled = boot(source);
    let id = scrolled.target("window").unwrap();
    settle(&mut scrolled, id, 0.);
    scrolled.action(exact_plan::ActionsId(0), &[]).unwrap();
    drain(&mut scrolled);
    let before = invalid_lines(&scrolled);
    assert!(scrolled.target("row-50").is_none());
    settle(&mut scrolled, id, 1200.);
    assert!(scrolled.target("row-50").is_some());
    assert_eq!(invalid_lines(&scrolled), before + 1, "a scroll's reveal");

    let mut acted = boot(source);
    let id = acted.target("window").unwrap();
    settle(&mut acted, id, 1200.);
    let before = invalid_lines(&acted);
    acted.action(exact_plan::ActionsId(0), &[]).unwrap();
    assert_eq!(invalid_lines(&acted), before + 1, "an action's edit");
}

/// A row its own state grows from 24 px to 48 px: the next
/// report measures it and the list scrolls to its new end. A row measured at nothing is
/// not mounted, so no control of its own can write its state until it is.
#[test]
fn a_row_state_write_settles_at_the_rows_new_height() {
    let mut s = boot(
        r#"component App
  view
    column
      list listStyle="none" virtualized=true estimated-item-height=30 height=48 width=120 testId="window"
        for i in range(4) key=i
          Row(i=i)

component Row
  props
    i: number
  state tall = false
  action grow
    tall = true
  view
    column
      button aria-label="Grow" height=24 press=grow testId=`grow-${i}`
      if tall
        view height=24
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    assert_eq!(s.window_position(id), Some((0., 48.)));
    let grow = s.target("grow-1").unwrap();
    s.dispatch(grow, EventKind::Press, None).unwrap();
    drain(&mut s);
    settle(&mut s, id, 0.);
    assert_eq!(s.window_position(id), Some((0., 72.)));
    settle(&mut s, id, 72.);
    assert_eq!(s.window_position(id), Some((72., 72.)));
}

/// Rows read one of 64 cells in turn, in a window a keyed group holds, so the forest
/// keeps it. After a short and a long scroll history, one row's scroll
/// compares the same cells to stage its subscriptions: the mounted rows' and those whose
/// measurement came or went, never the whole history. The seed compares every measured
/// cell, and the history shows in its count.
#[test]
fn a_scroll_stages_subscriptions_from_its_own_changes() {
    const CELLS: usize = 64;
    let mut source = String::from("component App\n");
    for c in 0..CELLS {
        source.push_str(&format!("  state c{c} = \"c\"\n"));
    }
    fn pick(lo: usize, hi: usize) -> String {
        match hi - lo {
            1 => format!("c{lo}"),
            _ => {
                let mid = (lo + hi) / 2;
                let (a, b) = (pick(lo, mid), pick(mid, hi));
                format!("(i % {CELLS} < {mid} ? {a} : {b})")
            }
        }
    }
    let pick = pick(0, CELLS);
    source.push_str(&format!(
        "  view\n    column\n      for group in [1] key=group\n        list listStyle=\"none\" virtualized=true estimated-item-height=24 height=96 width=120 testId=\"window\"\n          for i in range(1024) key=i\n            view height=24 testId={pick}\n"
    ));
    let cells = |seed: bool, history: usize| {
        let mut s = boot(&source);
        s.state
            .as_mut()
            .unwrap()
            .region
            .as_mut()
            .unwrap()
            .program
            .downcast_mut::<forest::Payload>()
            .unwrap()
            .windows
            .scan_measured = seed;
        let id = s.target("window").unwrap();
        for at in 0..history {
            settle(&mut s, id, (at * 96) as f64);
        }
        let before = s.core().table_work().read().port_subscriber_cells;
        let at = s.window_position(id).unwrap().0 + 24.;
        settle(&mut s, id, at);
        s.core().table_work().read().port_subscriber_cells - before
    };
    if cfg!(debug_assertions) {
        let (short, long) = (cells(false, 2), cells(false, 20));
        eprintln!("subscription cells after 2 and 20 pages: {short}, {long}");
        assert_eq!(short, long);
        assert!(long <= CELLS as u64 / 2, "{long}");
        let (short, long) = (cells(true, 2), cells(true, 20));
        eprintln!("seeded: {short}, {long}");
        assert!(long >= CELLS as u64, "{long}");
        assert!(short < long);
    }
}

/// The component around a window, whose rows bind a value the host refuses.
fn counter_beside_list(row: &str) -> String {
    format!(
        r#"component App
  state bad = 3.5
  view
    column position="relative"
      for group in [1] key=group
        CounterBesideList(bad=bad)

component CounterBesideList
  props
    bad: number
  state count = 0
  action increment
    count = count + 1
  view
    column position="relative"
      button height=24 aria-label="Increment" testId="count" press=increment
        text `${{count}}` testId="shown"
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="list"
        for i in range(32) key=i
          {row}
"#
    )
}

/// A button beside a list writes a local that no row reads. The rows keep
/// their panel facts and their refused binding adds no journal entry.
#[test]
fn an_unread_enclosing_write_renders_no_window_row() {
    let source = counter_beside_list("view height=24 tabindex=bad testId=`item-${i}`");
    let gated = source.replacen(
        r#"    column position="relative""#,
        r#"    column position="relative" navigationKey="none" navigationBack="back"
      column position="static" role="tabpanel" id="panel" height=0
        view height=0"#,
        1,
    );
    let plan = contract::compile(&gated).unwrap();
    assert_eq!(crate::tab_panels(&plan), 1);
    let links = crate::Links {
        regions: Some(crate::TAB_REGIONS),
        columns: Some(&crate::TAB_COLUMNS),
        ..crate::DYNAMIC
    };
    let mut tabbed = crate::boot_selected(
        &plan,
        1,
        Constraints::new(120 * 64, 250 * 64),
        "/",
        0.,
        links,
    )
    .unwrap();
    drain(&mut tabbed);
    assert!(tabbed.window_previews() > 0);
    for (mut s, outer) in [(boot(&source), 1), (tabbed, 2)] {
        let before = s.journal().to_vec();
        assert_eq!(invalid_lines(&s), 1);
        let work = s.core().table_work().read().rows_rendered;
        let previews = s.window_previews();
        let count = s.target("count").unwrap();
        s.dispatch(count, EventKind::Press, None).unwrap();
        drain(&mut s);
        let shown = s.target("shown").unwrap();
        assert_eq!(s.reader().get(shown).unwrap().text, "1");
        assert_eq!(s.window_previews() - previews, 0, "window rows previewed");
        assert_eq!(s.journal(), &before[..]);
        if cfg!(debug_assertions) {
            // The group and, on a whole tab render, its sibling panel.
            let rendered = s.core().table_work().read().rows_rendered - work;
            assert_eq!(rendered, outer, "window rows rendered again");
        }
    }
}

/// Rows whose handlers run the enclosing component's action: after a write beside the
/// list, a row's press reads the local as it now stands.
#[test]
fn a_row_handler_reads_the_enclosing_local_after_a_write_beside_it() {
    let mut s = boot(&counter_beside_list(
        "button height=24 aria-label=\"Row\" press=increment testId=`item-${i}`",
    ));
    let count = s.target("count").unwrap();
    s.dispatch(count, EventKind::Press, None).unwrap();
    drain(&mut s);
    let row = s.target("item-0").unwrap();
    s.dispatch(row, EventKind::Press, None).unwrap();
    drain(&mut s);
    let shown = s.target("shown").unwrap();
    assert_eq!(s.reader().get(shown).unwrap().text, "2");
}

#[test]
fn seeded_seek_window_by_id_rejects_nonfinite_negative_and_ambiguous_sibling_id_without_misrouting()
{
    // Two sibling virtualized lists in one forest: one has id="feed" with keys 0..20,
    // another has id="feed" with keys 100..120 (or nested lists sharing outer keys).
    // Seeking id="feed" for key 115 must target the matching list that holds key 115
    // rather than stopping at the first id="feed" and silently returning Ok(false)!
    let source = r#"component App
  view
    column
      list id="feed" listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="first"
        for i in range(20) key=i
          view height=24 testId=`a-${i}`
      list id="feed" listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="second"
        for i in range(20) key=(100 + i)
          view height=24 testId=`b-${100 + i}`
"#;
    let mut s = boot(source);
    let first = s.target("first").unwrap();
    let second = s.target("second").unwrap();
    settle(&mut s, first, 0.);
    settle(&mut s, second, 0.);
    let first_before = s.window_position(first);

    // Seeking key 115 in id="feed" must scroll `second` and leave `first` untouched.
    assert_eq!(
        s.seek_window_by_id("feed", &Value::Number(115.)).unwrap(),
        true
    );
    assert_eq!(s.window_position(first), first_before);
    assert!(s.window_position(second).unwrap().0 > 0.);

    // Seeking an absent key must leave both lists untouched and return Ok(false).
    let second_after = s.window_position(second);
    assert_eq!(
        s.seek_window_by_id("feed", &Value::Number(999.)).unwrap(),
        false
    );
    assert_eq!(s.window_position(first), first_before);
    assert_eq!(s.window_position(second), second_after);

    // Non-finite key (NaN / Inf) must return Ok(false) without altering either list.
    assert_eq!(
        s.seek_window_by_id("feed", &Value::Number(f64::NAN))
            .unwrap(),
        false
    );
    assert_eq!(
        s.seek_window_by_id("feed", &Value::Number(f64::INFINITY))
            .unwrap(),
        false
    );
    assert_eq!(s.window_position(first), first_before);
    assert_eq!(s.window_position(second), second_after);
}

#[test]
fn reveal_seeks_only_the_addressed_outer_row_and_preserves_loaded_neighbors() {
    let mut s = boot(
        r#"component App
  view
    column
      for folder in range(2) key=`in/box:${folder}`
        list id="feed" listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId=`list-${folder}`
          for i in range(100) key=i
            view height=24 testId=`item-${folder}-${i}`
"#,
    );
    let first = s.target("list-0").unwrap();
    let second = s.target("list-1").unwrap();
    settle(&mut s, first, 0.);
    settle(&mut s, second, 0.);
    let before = s.window_position(first);
    let folder = Value::str("in/box:1");
    let row = s
        .reveal_row("feed", &Value::Number(77.), "end", Some(&folder))
        .unwrap()
        .unwrap();
    assert!(s.reader().get(row).is_some());
    assert_eq!(s.window_position(first), before);
    let after = s.window_position(second);
    assert_eq!(after.unwrap().0, 74. * 24.);
    assert!(s
        .reveal_row("feed", &Value::Number(76.), "nearest", Some(&folder))
        .unwrap()
        .is_some());
    assert!(s
        .reveal_row(
            "feed",
            &Value::Number(2.),
            "start",
            Some(&Value::Number(3.))
        )
        .unwrap()
        .is_none());
    assert_eq!(s.window_position(first), before);
    assert_eq!(s.window_position(second), after);
}

#[test]
fn seeded_report_window_rejects_nan_and_negative_offset_without_mutating_state() {
    let source = r#"component App
  view
    column
      list id="feed" listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
        for i in range(40) key=i
          view height=24 testId=`row-${i}`
"#;
    let mut s = boot(source);
    let id = s.target("window").unwrap();
    settle(&mut s, id, 120.);
    let before = s.window_position(id);

    // Non-finite offsets (NaN / +Inf / -Inf) must be rejected cleanly without mutating offset or poisoning the session.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            s.report_window(id, bad).is_err(),
            "report_window must reject invalid offset {bad}"
        );
        assert_eq!(s.window_position(id), before);
    }

    // Negative offset (iOS rubber-band overscroll / leading padding) clamps cleanly to 0 without poisoning.
    let neg = s.report_window(id, -10.0).unwrap();
    drain(&mut s);
    assert_eq!(neg.offset, 0.0);

    // Session stays completely healthy after rejected reports.
    settle(&mut s, id, 240.);
    assert_eq!(s.window_position(id).unwrap().0, 240.);
}

#[test]
fn virtual_window_keeps_the_top_and_visible_row_when_padding_changes() {
    let source = r#"component App
  state leading = 24
  action expand
    leading = 48
  view
    column
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 box-sizing="border-box" padding-top=leading padding-bottom=36 testId="window"
        for i in range(40) key=i
          view height=24 testId=`row-${i}`
"#;
    let plan = contract::compile(source).unwrap();
    let mut s = crate::boot_selected(
        &plan,
        1,
        Constraints::new(120 * 64, 250 * 64),
        "/",
        0.0,
        crate::DYNAMIC.in_column(crate::StyleColumn::Ios),
    )
    .unwrap();
    drain(&mut s);
    let id = s.target("window").unwrap();
    let port = s.core().scroll_port(id).unwrap();
    assert_eq!((port.height, port.padding), (96., [24., 0., 36., 0.]));
    settle(&mut s, id, 10.);
    assert_eq!(s.window_position(id), Some((10., 924.)));
    assert!(s.first_visible_row(id, 10., 14.).is_none());
    assert_eq!(s.first_visible_row(id, 10., 15.).unwrap().1, -14.);

    settle(&mut s, id, 144.);
    s.action(exact_plan::ActionsId(0), &[]).unwrap();
    drain(&mut s);
    assert_eq!(s.unmeasured_window_offset(id), Some(144.));
    settle(&mut s, id, 144.);
    assert_eq!(s.unmeasured_window_offset(id), None);
    assert_eq!(s.window_position(id), Some((168., 948.)));
    assert_eq!(s.first_visible_row(id, 173., 96.).unwrap().1, 5.);
    assert!(s.first_visible_row(id, 1008., 96.).is_none());

    settle(&mut s, id, 948.);
    assert_eq!(s.window_position(id), Some((948., 948.)));
    assert!(s.target("row-39").is_some());
    assert!(s.target("row-0").is_none());
}

#[test]
fn growing_a_local_list_keeps_rows_that_only_read_the_item() {
    for (label, first) in [("`item-${i}`", "item-0"), ("`count-${count}`", "count-1")] {
        let row = format!("text {label} height=24 testId=`item-${{i}}`");
        let source = counter_beside_list(&row).replace("range(32)", "range(8 + count)");
        let mut s = boot(&source);
        let kept = s.target("item-0").unwrap();
        assert!(s.target("item-7").is_some());
        assert!(s.target("item-8").is_none());
        let before = s.core().table_work().read().rows_rendered;
        s.dispatch(s.target("count").unwrap(), EventKind::Press, None)
            .unwrap();
        assert_eq!(s.target("item-0"), Some(kept));
        assert_eq!(s.reader().get(kept).unwrap().text, first);
        assert!(s.target("item-8").is_some());
        if cfg!(debug_assertions) && first == "item-0" {
            // Only the group and the new row render.
            assert_eq!(s.core().table_work().read().rows_rendered - before, 2);
        }
    }
}

#[test]
fn scrolling_a_time_into_view_formats_it_and_retires_the_old_deadline() {
    let mut s = boot(
        r#"component App
  view
    column
      list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120 testId="window"
        for i in range(100) key=i
          row height=24
            time datetime=(i < 30 ? -119000 : -300000) format="relative" testId=`age-${i}`
"#,
    );
    let id = s.target("window").unwrap();
    settle(&mut s, id, 0.);
    assert!(s.target("age-50").is_none());
    assert_eq!(s.due().unwrap().0, 1000.);
    settle(&mut s, id, 1200.);
    let age = s.target("age-50").unwrap();
    assert_eq!(s.reader().get(age).unwrap().text, "5 min. ago");
    assert_eq!(s.due().unwrap().0, 60000.);
    s.advance(60000.).unwrap();
    s.run_due().unwrap();
    assert_eq!(s.reader().get(age).unwrap().text, "6 min. ago");
}
