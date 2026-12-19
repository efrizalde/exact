//! W1 tests for LLP 1250.000 D3 (`scroll_quiet_interval`) and D4 (`revision.replaces` row pairing).
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::*;
use exact_scene::Table;

struct Fixed;
impl StyledPlatform for Fixed {
    fn measure(&self, _: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(40., 16., 12.)
    }
}

fn boot(source: &str) -> (CoreEngine, u32) {
    let (engine, scroll) = boot_report(source);
    (engine, scroll.node)
}

fn boot_report(source: &str) -> (CoreEngine, exact_scene::Observation) {
    let plan = contract::compile(source).unwrap();
    let host = HostInputs {
        viewport: Viewport {
            width: 320.,
            height: 200.,
            font: 16.,
        },
        platform: Box::new(Fixed),
        column: exact_kernel_style::style::metrics::Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, host).unwrap();
    #[cfg(not(target_os = "android"))]
    engine.set_row_pairs(Some(exact_core_engine::RowPairConfig::DEFAULT));
    engine.open("/").unwrap();
    let rev = engine
        .take_revision()
        .unwrap()
        .expect("initial whole revision");
    let h = rev.header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let Ok(Answered::Node(Some(list_node))) = engine.sync(Question::Find {
        test_id: "list".into(),
    }) else {
        panic!("list node not found");
    };
    let node = rev.nodes.iter().find(|n| n.node == list_node).unwrap();
    for (event, flag) in [
        (" scroll=", exact_scene::flag::SCROLLCHANGES),
        (" scrollend=", exact_scene::flag::SCROLLCOMPLETION),
    ] {
        assert_eq!(node.flags & flag != 0, source.contains(event), "{event}");
    }
    let record = exact_scene::Observation {
        session: h.session,
        revision: h.revision,
        generation: h.generation,
        node: list_node,
        node_generation: node.generation,
        kind: exact_scene::Observed::Scroll as u32,
        ..Default::default()
    };
    (engine, record)
}

fn scroll_and_take(engine: &mut CoreEngine, node: u32, motion: ScrollMotion) -> Option<Revision> {
    engine.post(Event::Scroll {
        node,
        motion,
        position: None,
    });
    assert_eq!(engine.run(), Verdict::Accepted);
    let rev = engine.take_revision().unwrap();
    if let Some(r) = &rev {
        let h = r.header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
            Verdict::Accepted
        );
    }
    rev
}

const VIRTUAL_LIST: &str = r#"
component App
  state rows = range(80)
  view
    column width="100%" height="100%"
      list id="messages" virtualized=true listStyle="none" estimated-item-height=40 testId="list" width="100%" height=200
        for i in rows key=`r${i}`
          row width="100%" height=40
            text `Row ${i}` font-size=16
"#;

#[test]
fn row_replaces_pairs_retiring_and_entering_virtual_list_rows() {
    let (mut engine, list_node) = boot(VIRTUAL_LIST);
    // Initial scroll at offset 0 settles the mounted overscan window `[0..10]` (height=200, pitch=40).
    let _ = scroll_and_take(&mut engine, list_node, ScrollMotion::Offset(0.));
    // Scroll down by 400 pt (10 rows): rows retire from the top and fresh rows enter at the bottom.
    let delta = scroll_and_take(&mut engine, list_node, ScrollMotion::Offset(400.))
        .expect("delta revision");
    assert_eq!(delta.header.whole, 0, "scroll delta must be incremental");
    assert!(
        !delta.replaces.is_empty(),
        "CoreEngine must emit revision.replaces pairing retiring and entering list rows (LLP 1250.000 D4)"
    );
    let removed_nodes: std::collections::BTreeSet<u32> = delta
        .removals
        .iter()
        .filter(|r| r.table == Table::Node as u32)
        .map(|r| r.key as u32)
        .collect();
    let created_nodes: std::collections::BTreeSet<u32> =
        delta.nodes.iter().map(|n| n.node).collect();
    let mut seen_from = std::collections::BTreeSet::new();
    let mut seen_to = std::collections::BTreeSet::new();
    for pair in &delta.replaces {
        assert!(
            removed_nodes.contains(&pair.from),
            "replaces.from ({}) must be removed in the same revision",
            pair.from
        );
        assert!(
            created_nodes.contains(&pair.node),
            "replaces.node ({}) must be created in the same revision",
            pair.node
        );
        assert!(
            seen_from.insert(pair.from),
            "replaces.from must be one-to-one"
        );
        assert!(
            seen_to.insert(pair.node),
            "replaces.node must be one-to-one"
        );
    }
}

#[test]
fn scroll_quiet_returns_bounded_interval_for_settled_list_and_respects_follow_end() {
    let (mut engine, list_node) = boot(VIRTUAL_LIST);
    let _ = scroll_and_take(&mut engine, list_node, ScrollMotion::Offset(600.));
    let (lo, hi) = engine
        .scroll_quiet_interval(list_node)
        .expect("settled middle list window must expose a non-empty quiet interval");
    assert!(
        lo < 600.0 && 600.0 < hi,
        "quiet interval ({lo}..{hi}) must enclose current settled offset 600"
    );
    assert!(
        hi - lo > 100.0,
        "quiet interval ({lo}..{hi}) must provide meaningful travel headroom"
    );

    // A list with scrollFollowEnd=true must clamp `hi` away from the bottom follow-end threshold.
    let follow_end_src = VIRTUAL_LIST.replace(
        "estimated-item-height=40",
        "estimated-item-height=40 scrollFollowEnd=true",
    );
    let (mut fe_engine, fe_node) = boot(&follow_end_src);
    let _ = scroll_and_take(&mut fe_engine, fe_node, ScrollMotion::Offset(2999.));
    if let Some((_, fe_hi)) = fe_engine.scroll_quiet_interval(fe_node) {
        assert!(
            fe_hi <= 2998.0 + 1e-6,
            "follow_end quiet interval hi ({fe_hi}) must not hide the bottom edge"
        );
    }
}

#[test]
fn directional_refills_grow_gradually_and_keep_fast_fling_coverage() {
    let (mut engine, list) = boot(VIRTUAL_LIST);
    let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(0.));
    let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(400.));
    // A 200-point viewport retains a 130-point guard. Rows round the
    // requested buffer out by less than one 40-point row at each edge.
    for (step, ahead) in [(92., 204.), (120., 267.), (160., 300.), (300., 405.)] {
        for direction in [1., -1.] {
            let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(800.));
            let at = 800. + step * direction;
            let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(at));
            let (lo, hi) = engine.scroll_quiet_interval(list).unwrap();
            let (front, back) = if direction > 0. {
                (hi - at, at - lo)
            } else {
                (at - lo, hi - at)
            };
            // On the Mac, a second fast step can extend the lead to
            // 3.2 viewports. Coming back to 500 leaves too little room
            // before the first row. Keep the unused 235 points behind.
            let (ahead, trailing) = if cfg!(exact_host_appkit) && step == 300. {
                if direction > 0. {
                    (640., 200.)
                } else {
                    (405., 435.)
                }
            } else {
                (ahead, 200.)
            };
            let buffer = front + 130.;
            assert!(
                (ahead - 1.0..ahead + 40.).contains(&buffer),
                "step {step} direction {direction} mounted {buffer} points ahead"
            );
            assert!(
                (trailing..trailing + 40.).contains(&(back + 130.)),
                "step {step} direction {direction} mounted {} points behind",
                back + 130.
            );
        }
    }
}

#[test]
fn a_stationary_pane_keeps_measured_rows_through_a_small_height_change() {
    let source = VIRTUAL_LIST
        .replace("height=200", "height=\"100%\"")
        .replace("row width=", "row testId=`row-${i}` width=");
    let (mut engine, list) = boot(&source);
    let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(0.));
    let row = |engine: &mut CoreEngine, index: usize| {
        let Ok(Answered::Node(id)) = engine.sync(Question::Find {
            test_id: format!("row-{index}"),
        }) else {
            panic!("failed to query row {index}")
        };
        id
    };
    let last = row(&mut engine, 9).expect("ten rows at height 200");
    let resize = |engine: &mut CoreEngine, height| {
        assert_eq!(
            engine.resize(Viewport {
                height,
                width: 320.,
                font: 16.
            }),
            Verdict::Accepted
        );
        if let Some(rev) = engine.take_revision().unwrap() {
            let h = rev.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
        }
        scroll_and_take(engine, list, ScrollMotion::Offset(0.))
    };
    for h in [195., 180., 160., 150., 200., 155., 150.] {
        let delta = resize(&mut engine, h);
        assert_eq!(row(&mut engine, 9), Some(last), "remounted tail at {h}");
        assert_eq!(row(&mut engine, 10), None, "overscan grew at {h}");
        let (_, hi) = engine.scroll_quiet_interval(list).expect("settled window");
        let live_height = f64::from(h);
        // At a document edge AppKit excludes the first eighth of a
        // viewport of retained excess from the quiet interval.
        let reserve = if cfg!(exact_host_appkit) {
            (400. - 2. * live_height).min(live_height / 8.)
        } else {
            0.
        };
        assert!(
            (hi - (400. - live_height * 1.65 - reserve)).abs() < 1e-6,
            "wrong bounds at {h}"
        );
        if let Some(revision) = delta {
            assert!(!revision
                .removals
                .iter()
                .any(|r| r.table == Table::Node as u32));
        }
    }
    let _ = resize(&mut engine, 149.);
    assert!(row(&mut engine, 7).is_some());
    assert!(
        row(&mut engine, 8).is_none(),
        "retained more than four live heights"
    );
    let _ = resize(&mut engine, 80.);
    assert!(row(&mut engine, 9).is_none(), "unbounded retained tail");
    assert!(row(&mut engine, 3).is_some());
    assert!(row(&mut engine, 4).is_none());
    let _ = resize(&mut engine, 200.);
    let _ = resize(&mut engine, 160.);
    let tail = row(&mut engine, 9).expect("retained tail at height 160");
    let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(40.));
    assert!(row(&mut engine, 8).is_some());
    if cfg!(exact_host_appkit) {
        // The top edge clips 120 points of the rear buffer. Keep the
        // last mounted row in that space, without adding another one.
        assert_eq!(row(&mut engine, 9), Some(tail));
        assert!(row(&mut engine, 10).is_none());
        let _ = scroll_and_take(&mut engine, list, ScrollMotion::Offset(200.));
        assert!(row(&mut engine, 0).is_none());
        assert!(row(&mut engine, 1).is_some());
    } else {
        assert!(row(&mut engine, 9).is_none(), "motion kept the larger band");
    }
}

#[test]
fn worker_prepares_the_first_visible_band_before_publication() {
    let base = VIRTUAL_LIST.replace("height=200", "height=880");
    let paged = base
        .replace(
            "  view",
            "  state pages = 0\n  action start\n    pages = pages + 1\n  view",
        )
        .replace("list id=", "list reachstart=start id=")
        .replace("Row ${i}", "Row ${i} pages ${pages}");
    for (source, prepare) in [(&base, false), (&base, true), (&paged, true)] {
        let plan = contract::compile(source).unwrap();
        let mut engine = CoreEngine::new(
            &plan,
            1,
            HostInputs {
                viewport: Viewport {
                    width: 320.,
                    height: 880.,
                    font: 16.,
                },
                platform: Box::new(Fixed),
                column: exact_kernel_style::style::metrics::Column::Web,
            },
        )
        .unwrap();
        engine.open("/").unwrap();
        if prepare {
            engine.prepare_list_viewports().unwrap();
        }
        let first = engine.take_revision().unwrap().unwrap();
        let text = String::from_utf8_lossy(&first.utf8);
        assert_eq!(
            text.contains("Row 21"),
            prepare,
            "first screen must include its bottom row"
        );
        assert!(!text.contains("Row 79"), "mounted all rows");
        engine.prepare_list_viewports().unwrap();
        assert!(engine.take_revision().unwrap().is_none());
        if source == &paged {
            assert!(text.contains("pages 0"));
            let h = first.header;
            assert_eq!(
                engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                Verdict::Accepted
            );
            let Answered::Node(Some(node)) = engine
                .sync(Question::Find {
                    test_id: "list".into(),
                })
                .unwrap()
            else {
                panic!("list missing")
            };
            let reported = scroll_and_take(&mut engine, node, ScrollMotion::Offset(0.)).unwrap();
            assert!(String::from_utf8_lossy(&reported.utf8).contains("pages 1"));
        }
    }
}

#[test]
fn derived_row_estimate_sets_the_extent_of_unmeasured_rows() {
    fn mounted(engine: &mut CoreEngine, id: &str) -> bool {
        let Answered::Node(node) = engine.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("expected a node lookup");
        };
        node.is_some()
    }

    let source = include_str!("../../core-plan/tests/fixtures/row-estimate.contract");
    let literal = source.replace("estimated-item-height=pitch", "estimated-item-height=40");
    for app in [&literal, source] {
        let (mut engine, list) = boot(app);
        assert!(mounted(&mut engine, "row-0"));
        assert!(!mounted(&mut engine, "row-79"));
        for (motion, offset, present, absent) in [
            (ScrollMotion::Offset(600.), 600., "row-15", "row-79"),
            (ScrollMotion::End, 3000., "row-79", "row-15"),
        ] {
            scroll_and_take(&mut engine, list, motion).expect("window change");
            let Cause::Event(Event::Scroll {
                position: Some(pos),
                ..
            }) = engine.turns(0).last().unwrap().cause
            else {
                panic!("missing scroll position");
            };
            assert_eq!((pos.offset, pos.maximum), (offset, 3000.));
            assert!(mounted(&mut engine, present));
            assert!(!mounted(&mut engine, absent));
        }
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn preparing_padded_rows_keeps_the_last_report_until_the_host_moves() {
    let source = VIRTUAL_LIST
        .replace("  view", r#"  state inset = 24
  state calls = 0
  state position = ""
  action moved(x: number, y: number, e: ScrollEvent)
    calls = calls + 1
    position = `${y}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
    if y == 147
      inset = 48
    if y == 211
      inset = 24
  view"#)
        .replace("list id=", r#"list scroll=moved box-sizing="border-box" padding-top=inset padding-bottom=(72 - inset) id="#);
    let (mut engine, list) = boot_report(&source);
    for (offset, expected) in [
        ("147/3072", Some("147:r3:3")),
        ("171/3072", Some("171:r3:3")),
        ("171/3072", None),
        ("211/3072", Some("211:r4:3")),
        ("187/3072", Some("187:r4:3")),
        ("187/3072", None),
    ] {
        engine.prepare_list_viewports().unwrap();
        assert_eq!(
            report(&mut engine, list, offset, exact_scene::Phase::Changed),
            Verdict::Accepted
        );
        let writes = engine.turns(0).pop().unwrap().writes;
        match expected {
            Some(value) => assert!(
                writes.iter().any(|w| w.value.contains(value)),
                "{offset} {writes:?}"
            ),
            None => assert!(writes.is_empty(), "{offset} {writes:?}"),
        }
    }
}

#[test]
fn scroll_actions_follow_movement_and_keep_bound_arguments() {
    let src = VIRTUAL_LIST
        .replace("  view", r#"  state calls = 0
  state position = ""
  action moved(label: string, x: number, y: number, e: ScrollEvent)
    calls = calls + 1
    position = `${label}:${x}:${y}:${e.scrollTop}:${e.scrollHeight}:${e.clientHeight}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
  view"#)
        .replace("list id=", r#"list scroll=moved("row") id="#);
    let (mut engine, node) = boot(&src);
    assert!(engine.scroll_quiet_interval(node).is_none());
    for (offset, expected) in [
        (0., None),
        (83., Some("row:0:83:83:3200:200:r2:3")),
        (83., None),
        (120., Some("row:0:120:120:3200:200:r3:0")),
        (5010., Some("row:0:3000:3000:3200:200:r75:0")),
        (5011., None),
    ] {
        scroll_and_take(&mut engine, node, ScrollMotion::Offset(offset));
        let turn = engine.turns(0).pop().unwrap();
        match expected {
            Some(value) => assert!(
                turn.writes.iter().any(|w| w.value.contains(value)),
                "{offset} {:?}",
                turn.writes
            ),
            None => assert!(turn.writes.is_empty(), "{offset} {:?}", turn.writes),
        }
    }
}

const VERTICAL_SCROLL: &str = r#"component App
  state position = ""
  action moved(x: number, y: number)
    position = `${x}:${y}`
  view
    column width="100%" height="100%"
      scroll width=240 height=100 testId="list" scroll=moved
        column width=120 height=400 flex-shrink=0
          text "Body"
"#;

#[test]
fn scroll_actions_report_plain_horizontal_pages_and_vertical_offsets() {
    let src = r#"component App
  state position = ""
  action moved(x: number, y: number, e: ScrollEvent)
    position = `${x}:${y}:${e.scrollLeft}:${e.scrollWidth}:${e.clientWidth}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
  view
    column width="100%" height="100%"
      scroll width=240 height=100 overflow-x="auto" overflow-y="hidden" testId="list" scroll=moved
        row width=720 height=40 flex-shrink=0
          text "Pages"
"#;
    let (mut engine, node) = boot(src);
    for (motion, expected) in [
        (ScrollMotion::Offset(240.), "240:0:240:720:240:-:0"),
        (ScrollMotion::End, "480:0:480:720:240:-:0"),
    ] {
        scroll_and_take(&mut engine, node, motion);
        let turn = engine.turns(0).pop().unwrap();
        assert!(
            turn.writes.iter().any(|w| w.value.contains(expected)),
            "{:?}",
            turn.writes
        );
    }
    let (mut engine, node) = boot(VERTICAL_SCROLL);
    scroll_and_take(&mut engine, node, ScrollMotion::By(63.));
    let turn = engine.turns(0).pop().unwrap();
    assert!(
        turn.writes.iter().any(|w| w.value.contains("0:63")),
        "{:?}",
        turn.writes
    );
}

#[test]
fn scroll_actions_use_logical_numeric_keys_when_recycling_rows() {
    let src = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state position = ""
  action moved(x: number, y: number, e: ScrollEvent)
    position = `${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}`
  view"#,
        )
        .replace("list id=", "list scroll=moved id=")
        .replace("key=`r${i}`", "key=i + 100");
    let (mut engine, node) = boot(&src);
    for (offset, expected) in [(2485., "162:5"), (0., "100:0")] {
        scroll_and_take(&mut engine, node, ScrollMotion::Offset(offset));
        let turn = engine.turns(0).pop().unwrap();
        assert!(
            turn.writes.iter().any(|w| w.value.contains(expected)),
            "{:?}",
            turn.writes
        );
    }
}

fn report(
    engine: &mut CoreEngine,
    mut record: exact_scene::Observation,
    offset: &str,
    phase: exact_scene::Phase,
) -> Verdict {
    let value = offset.as_bytes().to_vec();
    record.value_count = value.len() as u32;
    record.phase = phase as u32;
    assert_eq!(
        engine.post(Event::Observed { record, value }),
        Verdict::Queued
    );
    engine.run()
}

#[test]
fn scrollend_observes_the_final_scroll_before_resolving_bound_arguments() {
    use exact_scene::Phase::{Cancelled, Changed, Completed};
    let src = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state seen = 0
  state result = ""
  state ends = 0
  action moved(x: number, y: number)
    seen = y
  action settled(visit: number)
    result = `${visit}:${seen}:${ends + 1}`
    ends = ends + 1
  view"#,
        )
        .replace("list id=", "list scroll=moved scrollend=settled(7) id=");
    let (mut engine, scroll) = boot_report(&src);
    assert_eq!(
        report(&mut engine, scroll, "40", Changed),
        Verdict::Accepted
    );
    let writes = engine.turns(0).pop().unwrap().writes;
    assert_eq!(writes.len(), 1);
    assert_eq!(
        report(&mut engine, scroll, "42", Cancelled),
        Verdict::Accepted
    );
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    let mut retired = scroll;
    retired.node_generation += 1;
    assert_eq!(
        report(&mut engine, retired, "44", Completed),
        Verdict::Dropped
    );
    assert_eq!(
        report(&mut engine, scroll, "NaN", Completed),
        Verdict::Dropped
    );
    for (phase, offset, expected) in [
        (Completed, "82", "7:82:1"),
        (Changed, "90", ""),
        (Completed, "90", "7:90:2"),
    ] {
        assert_eq!(
            report(&mut engine, scroll, offset, phase),
            Verdict::Accepted
        );
        let writes = engine.turns(0).pop().unwrap().writes;
        if expected.is_empty() {
            assert_eq!(writes.len(), 1);
        } else {
            assert!(
                writes.iter().any(|w| w.value.contains(expected)),
                "{writes:?}"
            );
        }
    }
}

#[test]
fn scrollend_without_scroll_keeps_plain_scrolling_quiet() {
    let (mut engine, scroll) = boot_report(
        r#"component App
  state ends = 0
  action settled
    ends = ends + 1
  view
    scroll height=100 testId="list" scrollend=settled
      column height=400 flex-shrink=0
        text `Ends ${ends}`
"#,
    );
    assert_eq!(
        engine.scroll_quiet_interval(scroll.node),
        Some((f64::NEG_INFINITY, f64::INFINITY))
    );
    // The host can coalesce a complete excursion back to its starting point.
    assert_eq!(
        report(&mut engine, scroll, "0", exact_scene::Phase::Completed),
        Verdict::Accepted
    );
    assert_eq!(engine.turns(0).pop().unwrap().writes.len(), 1);
    let h = engine.take_revision().unwrap().unwrap().header;
    // A new publication can be in flight while the same scroller is still displayed.
    assert_eq!(
        report(&mut engine, scroll, "1", exact_scene::Phase::Completed),
        Verdict::Accepted
    );
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    assert_eq!(
        report(&mut engine, scroll, "2", exact_scene::Phase::Completed),
        Verdict::Dropped
    );
}

#[test]
fn scrollend_horizontal_favorites_read_the_last_position_for_the_bound_visit() {
    let (mut engine, scroll) = boot_report(
        r#"component App
  state left = 0
  state landing = ""
  action moved(visit: number, x: number, y: number)
    left = x
  action settled(visit: number)
    landing = `${visit}:${left}`
  view
    column width="100%" height="100%"
      scroll width=240 height=100 overflow-x="auto" overflow-y="hidden" testId="list" scroll=moved(17) scrollend=settled(17)
        row width=720 height=40 flex-shrink=0
          text "Favorites"
"#,
    );
    assert_eq!(
        report(&mut engine, scroll, "53", exact_scene::Phase::Changed),
        Verdict::Accepted
    );
    assert_eq!(
        report(&mut engine, scroll, "271", exact_scene::Phase::Completed),
        Verdict::Accepted
    );
    assert!(engine
        .turns(0)
        .pop()
        .unwrap()
        .writes
        .iter()
        .any(|w| w.value.contains("17:271")));
}

#[test]
fn stationary_pointer_tracks_a_card_through_two_scrollports() {
    use exact_scene::Phase::{Changed, Completed};
    let (mut engine, mut strip) = boot_report(
        r#"component App
  state aim = ""
  state end = ""
  action moved(left: number, top: number)
    let card = frame("card")
    let strip = frame("strip")
    let before = card.x + card.width / 2 > 147
    aim = `${strip.x}:${strip.y}:${card.x}:${card.y}:${before}`
  action settled
    end = `end:${measure("card").x}:${frame("card").y}`
  view
    column width="100%" height="100%"
      scroll width=320 height=180 testId="page"
        column width=320 height=500 flex-shrink=0 padding-left="env(safe-area-inset-left)" padding-top="env(safe-area-inset-top)"
          scroll id="strip" testId="list" width=200 height=80 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=settled
            row width=600 height=80 flex-shrink=0
              view width=60 height=80
              view id="card" width=80 height=80
"#,
    );
    let mut sample = engine.viewport_sample();
    sample.safe_area.left = 84.;
    sample.safe_area.top = 60.;
    assert_eq!(engine.resize_with_sample(sample), Verdict::Accepted);
    let h = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    strip.revision = h.revision;
    strip.generation = h.generation;
    let Ok(Answered::Node(Some(page))) = engine.sync(Question::Find {
        test_id: "page".into(),
    }) else {
        panic!("missing page");
    };
    assert!(scroll_and_take(&mut engine, page, ScrollMotion::Offset(22.)).is_none());
    for (offset, phase, expected) in [
        ("12.5", Changed, "84:38:131.5:38:true"),
        ("52", Completed, "84:38:92:38:false"),
        ("0", Changed, "84:38:144:38:true"),
    ] {
        assert_eq!(report(&mut engine, strip, offset, phase), Verdict::Accepted);
        let writes = engine.turns(0).pop().unwrap().writes;
        assert!(
            writes.iter().any(|w| w.value.contains(expected)),
            "{writes:?}"
        );
        if phase == Completed {
            assert!(
                writes.iter().any(|w| w.value.contains("end:92:38")),
                "{writes:?}"
            );
        }
    }
}

#[test]
fn stationary_pointer_reads_the_mounted_row_after_a_window_jump() {
    let source = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state aim = ""
  action moved(left: number, top: number)
    aim = `${frame("messages").y}:${frame("row62").y}`
  view"#,
        )
        .replace("list id=", "list scroll=moved id=")
        .replace("row width=", "row id=`row${i}` width=");
    let (mut engine, node) = boot(&source);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(2480.));
    scroll_and_take(&mut engine, node, ScrollMotion::By(5.));
    let writes = engine.turns(0).pop().unwrap().writes;
    assert!(
        writes.iter().any(|w| w.value.contains("0:-5")),
        "{writes:?}"
    );
}

#[test]
fn native_scroll_range_keeps_adjusted_end_and_rejects_bad_reports() {
    use exact_scene::Phase::{Changed, Completed};
    let (mut engine, strip) = boot_report(
        r#"component App
  state mark = ""
  state end = ""
  action moved(x: number, y: number, e: ScrollEvent)
    mark = `${x}:${y}:${e.scrollLeft}:${e.scrollWidth}:${e.clientWidth}`
  action settled
    end = `at:${mark}`
  view
    column width="100%" height="100%"
      scroll width=240 height=100 overflow-x="auto" overflow-y="hidden" testId="list" scroll=moved scrollend=settled
        row width=720 height=40 flex-shrink=0
          text "Cards"
"#,
    );
    for bad in ["4/NaN", "2/inf", "NaN/564", "3/-1", "1/3/4", "7/"] {
        assert_eq!(report(&mut engine, strip, bad, Completed), Verdict::Dropped);
    }
    for (value, phase, want) in [
        ("480/564", Changed, "480:0:480:804:240"),
        ("556.5/564", Changed, "556.5:0:556.5:804:240"),
        ("580/564", Completed, "at:564:0:564:804:240"),
        ("500/430", Changed, "430:0:430:670:240"),
        ("-24/430", Changed, "0:0:0:670:240"),
        ("700", Changed, "480:0:480:720:240"),
    ] {
        assert_eq!(report(&mut engine, strip, value, phase), Verdict::Accepted);
        let writes = engine.turns(0).pop().unwrap().writes;
        assert!(
            writes.iter().any(|w| w.value == format!("\"{want}\"")),
            "{writes:?}"
        );
    }
}

#[cfg(exact_host_appkit)]
#[test]
fn native_scroll_range_excludes_list_padding_from_the_signed_row_offset() {
    let src = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state position = ""
  action moved(x: number, y: number, e: ScrollEvent)
    position = `${y}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}:${e.scrollHeight}`
  view"#,
        )
        .replace(
            "list id=",
            r#"list scroll=moved box-sizing="border-box" padding-top=24 padding-bottom=48 id="#,
        );
    let (mut engine, list) = boot_report(&src);
    for (offset, expected) in [
        ("12/3156", Some("12:r0:-12:3356")),
        ("147/3156", Some("147:r3:3:3356")),
        ("3156/3156", Some("3156:r78:12:3356")),
        ("3156/3156", None),
        ("0/3156", Some("0:r0:-24:3356")),
    ] {
        assert_eq!(
            report(&mut engine, list, offset, exact_scene::Phase::Changed),
            Verdict::Accepted
        );
        let writes = engine.turns(0).pop().unwrap().writes;
        match expected {
            Some(value) => assert!(writes.iter().any(|w| w.value.contains(value)), "{writes:?}"),
            None => assert!(writes.is_empty(), "{writes:?}"),
        }
    }
}

#[test]
fn native_scroll_range_reports_the_key_preserved_by_reachstart() {
    use exact_scene::Phase::Completed;
    let source = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state position = ""
  action earlier
    if rows.length == 80
      rows = [-3, -2, -1].concat(rows)
  action moved(x: number, y: number, e: ScrollEvent)
    position = `${y}:${e.firstVisibleKey ?? "-"}:${e.firstVisibleOffset}:${e.scrollHeight}`
  view"#,
        )
        .replace(
            "list id=",
            r#"list scroll=moved reachstart=earlier reach-margin="40px" id="#,
        );
    let (mut engine, list) = boot_report(&source);
    assert_eq!(
        report(&mut engine, list, "23/3084", Completed),
        Verdict::Accepted
    );
    // The three inserted rows shift the reported position by 120 points.
    // The reading row and its offset stay fixed.
    let shifted = 23 + 3 * 40;
    let writes = engine.turns(0).pop().unwrap().writes;
    let expected = format!("{shifted}:r0:23:3404");
    assert!(
        writes.iter().any(|w| w.value.contains(&expected)),
        "{writes:?}"
    );
    let rows = engine.list_rows(list.node).unwrap();
    assert_eq!((rows.count, rows.end_slack), (83, 0.));
    assert_eq!(
        report(&mut engine, list, &format!("{shifted}/3204"), Completed),
        Verdict::Accepted
    );
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
}

#[test]
fn native_scroll_range_distinguishes_a_jump_to_the_end_from_a_reading_row() {
    use exact_scene::Phase::{Changed, Completed};
    let source = VIRTUAL_LIST.replace(
        "row width=\"100%\" height=40",
        "row width=\"100%\" height=(i < 40 ? 40 : 70)",
    );
    let listening = source
        .replace(
            "  view",
            r#"  state position = 0
  action moved(x: number, y: number)
    position = y
  view"#,
        )
        .replace("list id=", "list scroll=moved id=");
    for (offset, phase) in [(2400., Completed), (3000., Changed), (3000., Completed)] {
        let jump = |source: &str| {
            let (mut engine, list) = boot_report(source);
            let value = format!("{offset}/3000");
            assert_eq!(
                report(&mut engine, list, "0/3000", Changed),
                Verdict::Accepted
            );
            assert_eq!(report(&mut engine, list, &value, phase), Verdict::Accepted);
            (engine, list)
        };
        let (engine, _) = jump(&listening);
        let writes = engine.turns(0).pop().unwrap().writes;
        assert_eq!(writes.len(), 1, "{writes:?}");
        let shown = writes[0].value.parse::<f64>().unwrap();
        if cfg!(exact_host_appkit) && offset == 3000. {
            assert_eq!(shown, offset);
            #[cfg(debug_assertions)]
            {
                // Without a listener the window can settle beyond the reported clip.
                let (engine, list) = jump(&source);
                let window = engine.probe_window_position(list.node).unwrap();
                assert!(window.maximum > offset);
                let goal = if phase == Changed {
                    offset
                } else {
                    window.maximum
                };
                assert_eq!(window.offset, goal);
            }
        } else {
            assert!(shown > offset, "lost the row above {offset}");
        }
    }
}

#[test]
fn native_scroll_range_accepts_a_fractional_position_in_the_follow_end_margin() {
    let source = VIRTUAL_LIST.replace("virtualized=true", "virtualized=true scrollFollowEnd=true");
    let (mut engine, list) = boot_report(&source);
    assert_eq!(engine.list_rows(list.node).unwrap().end_slack, 1.);
    for offset in ["0/3000", "2999.5/3000", "3000/3000"] {
        assert_eq!(
            report(&mut engine, list, offset, exact_scene::Phase::Changed),
            Verdict::Accepted,
            "{offset}"
        );
    }
}

#[test]
fn native_scroll_range_keeps_list_window_bounded_while_reporting_the_real_end() {
    use exact_scene::Phase::{Changed, Completed};
    let source = VIRTUAL_LIST
        .replace("row width=", "row testId=`item-${i}` width=")
        .replace(
            "  view",
            r#"  state position = ""
  action moved(x: number, y: number, e: ScrollEvent)
    position = `${y}:${e.scrollHeight}:${e.clientHeight}`
  view"#,
        )
        .replace("list id=", "list scroll=moved id=");
    let (mut engine, list) = boot_report(&source);
    assert_eq!(
        report(&mut engine, list, "0/3084", Changed),
        Verdict::Accepted
    );
    let mut landing = None;
    for (phase, expected) in [
        (Changed, Some("\"3084:3284:200\"")),
        (Changed, None),
        (Completed, None),
    ] {
        assert_eq!(
            report(&mut engine, list, "3084/3084", phase),
            Verdict::Accepted
        );
        let writes = engine.turns(0).pop().unwrap().writes;
        assert_eq!(writes.first().map(|w| w.value.as_str()), expected);
        let mounted: Vec<_> = (0..80)
            .filter_map(|i| {
                let test_id = format!("item-{i}");
                let Answered::Node(node) = engine.sync(Question::Find { test_id }).unwrap() else {
                    panic!("expected a row lookup");
                };
                node.map(|node| (i, node))
            })
            .collect();
        assert_eq!(mounted.last().unwrap().0, 79);
        assert_eq!(landing.get_or_insert_with(|| mounted.clone()), &mounted);
        #[cfg(debug_assertions)]
        {
            let window = engine.probe_window_position(list.node).unwrap();
            assert_eq!((window.offset, window.maximum), (3084., 3000.));
        }
    }
}

#[test]
fn native_scroll_range_remeasures_a_grown_row_before_a_single_final_jump() {
    use exact_scene::Phase::{Changed, Completed};
    let source = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state grown = false
  state position = 0
  action moved(x: number, y: number)
    position = y
  action grow
    grown = true
  view"#,
        )
        .replace("list id=", "list scroll=moved id=")
        .replace(
            "row width=\"100%\" height=40",
            r#"row testId=`item-${i}` width="100%" height=(grown && i == 75 ? 2040 : 40)"#,
        )
        + "      button \"Grow\" testId=\"grow\" height=0 press=grow\n";
    let (mut engine, mut list) = boot_report(&source);
    let find = |engine: &mut CoreEngine, name: &str| {
        let Answered::Node(node) = engine
            .sync(Question::Find {
                test_id: name.into(),
            })
            .unwrap()
        else {
            panic!("expected node");
        };
        node
    };
    assert_eq!(
        report(&mut engine, list, "3000/3000", Changed),
        Verdict::Accepted
    );
    let grow = find(&mut engine, "grow").unwrap();
    assert_eq!(engine.post(Event::Press { node: grow }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let h = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    list.revision = h.revision;
    list.generation = h.generation;
    assert_eq!(
        report(&mut engine, list, "5000/5000", Completed),
        Verdict::Accepted
    );
    let writes = engine.turns(0).pop().unwrap().writes;
    assert!(writes.iter().any(|w| w.value == "5000"), "{writes:?}");
    assert!(find(&mut engine, "item-79").is_some(), "missing last row");
}

fn text_of(engine: &mut CoreEngine, test_id: &str) -> String {
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    else {
        panic!("missing node {test_id}");
    };
    let Answered::Texts(parts) = engine.sync(Question::Text { node }).unwrap() else {
        panic!("expected text for {test_id}");
    };
    parts.join(" ")
}

#[cfg(not(exact_native))]
#[test]
fn hostless_scroll_delivers_scrollend_once_when_offset_changes() {
    let src = r#"component App:
  state left = -1
  state stopped = false
  state stops = 0
  action moved(x: number, y: number):
    left = x
  action stop:
    stopped = true
    stops = stops + 1
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=stop testId="list":
        row:
          column width=200 height=50 flex-shrink=0
          column id="last" testId="last" width=200 height=50 flex-shrink=0
      text `${left}:${stopped}:${stops}` testId="summary"
"#;
    let (mut engine, node) = boot(src);
    assert_eq!(text_of(&mut engine, "summary"), "-1:false:0");

    scroll_and_take(&mut engine, node, ScrollMotion::Offset(200.));
    let turn = engine.turns(0).pop().unwrap();
    let Cause::Event(Event::Scroll {
        position: Some(pos),
        ..
    }) = turn.cause
    else {
        panic!("missing scroll position: {:?}", turn.cause);
    };
    assert_eq!((pos.offset, pos.maximum), (200., 200.));
    assert_eq!(text_of(&mut engine, "summary"), "200:true:1");

    for repeat in [ScrollMotion::Offset(200.), ScrollMotion::End] {
        scroll_and_take(&mut engine, node, repeat);
        assert!(
            engine.turns(0).pop().unwrap().writes.is_empty(),
            "no-op scroll {repeat:?} must not re-fire scrollend"
        );
        assert_eq!(text_of(&mut engine, "summary"), "200:true:1");
    }

    scroll_and_take(&mut engine, node, ScrollMotion::Start);
    assert_eq!(text_of(&mut engine, "summary"), "0:true:2");

    scroll_and_take(&mut engine, node, ScrollMotion::Start);
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "0:true:2");
}

#[cfg(not(exact_native))]
#[test]
fn hostless_vertical_scroll_and_virtual_list_deliver_scrollend_only_on_movement() {
    let vertical = r#"component App:
  state top = 0
  state result = ""
  state stops = 0
  action moved(x: number, y: number):
    top = y
  action settled(visit: number):
    result = `${visit}:${top}:${stops + 1}`
    stops = stops + 1
  view:
    column:
      scroll width=200 height=80 scroll=moved scrollend=settled(7) testId="list":
        column width=200 height=300 flex-shrink=0
      text `${result}|${stops}` testId="summary"
"#;
    let (mut engine, node) = boot(vertical);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(0.));
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "|0");

    scroll_and_take(&mut engine, node, ScrollMotion::By(90.));
    assert_eq!(text_of(&mut engine, "summary"), "7:90:1|1");

    scroll_and_take(&mut engine, node, ScrollMotion::Offset(90.));
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "7:90:1|1");

    let scrollend_only = r#"component App:
  state stops = 0
  action settled:
    stops = stops + 1
  view:
    column:
      scroll width=200 height=80 scrollend=settled testId="list":
        column width=200 height=300 flex-shrink=0
      text `${stops}` testId="summary"
"#;
    let (mut engine, node) = boot(scrollend_only);
    scroll_and_take(&mut engine, node, ScrollMotion::By(60.));
    assert_eq!(text_of(&mut engine, "summary"), "1");
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(60.));
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "1");

    let vlist = VIRTUAL_LIST
        .replace(
            "  view",
            r#"  state top = 0
  state stops = 0
  action moved(x: number, y: number)
    top = y
  action settled
    stops = stops + 1
  view"#,
        )
        .replace("list id=", "list scroll=moved scrollend=settled id=")
        + "      text `${top}:${stops}` testId=\"summary\" height=0\n";
    let (mut engine, node) = boot(&vlist);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(0.));
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "0:0");

    scroll_and_take(&mut engine, node, ScrollMotion::Offset(120.));
    assert_eq!(text_of(&mut engine, "summary"), "120:1");

    scroll_and_take(&mut engine, node, ScrollMotion::Offset(120.));
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "120:1");

    scroll_and_take(&mut engine, node, ScrollMotion::End);
    assert_eq!(text_of(&mut engine, "summary"), "3000:2");

    scroll_and_take(&mut engine, node, ScrollMotion::End);
    assert!(engine.turns(0).pop().unwrap().writes.is_empty());
    assert_eq!(text_of(&mut engine, "summary"), "3000:2");
}

#[cfg(not(exact_native))]
#[test]
fn hostless_scroll_skips_scrollend_when_absent_unmounted_or_inert() {
    let without_scrollend = r#"component App:
  state top = 0
  action moved(x: number, y: number):
    top = y
  view:
    column:
      scroll width=200 height=80 scroll=moved testId="list":
        column width=200 height=300 flex-shrink=0
      text `${top}` testId="summary"
"#;
    let (mut engine, node) = boot(without_scrollend);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(80.));
    assert_eq!(text_of(&mut engine, "summary"), "80");

    let unmounts = r#"component App:
  state visible = true
  state top = 0
  state stops = 0
  action moved(x: number, y: number):
    top = y
    visible = false
  action stop:
    stops = stops + 1
  view:
    column:
      if visible:
        scroll width=200 height=80 scroll=moved scrollend=stop testId="list":
          column width=200 height=300 flex-shrink=0
      text `${top}:${stops}` testId="summary"
"#;
    let (mut engine, node) = boot(unmounts);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(80.));
    assert_eq!(text_of(&mut engine, "summary"), "80:0");
    assert_eq!(
        engine
            .sync(Question::Find {
                test_id: "list".into()
            })
            .unwrap(),
        Answered::Node(None)
    );

    let becomes_inert = r#"component App:
  state muted = false
  state top = 0
  state stops = 0
  action moved(x: number, y: number):
    top = y
    muted = true
  action stop:
    stops = stops + 1
  view:
    column:
      column inert=muted:
        scroll width=200 height=80 scroll=moved scrollend=stop testId="list":
          column width=200 height=300 flex-shrink=0
      text `${top}:${stops}` testId="summary"
"#;
    let (mut engine, node) = boot(becomes_inert);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(80.));
    assert_eq!(text_of(&mut engine, "summary"), "80:0");
}

#[cfg(not(exact_native))]
#[test]
fn hostless_scroll_keeps_committed_writes_when_scrollend_refuses_and_refuses_when_scrollend_only() {
    let with_scroll = r#"component App:
  state left = -1
  state n = 1
  state log = ""
  action moved(x: number, y: number):
    left = x
    n = 0.5
  action stop(parts: string):
    log = parts
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=stop(range(n).join(",")) testId="list":
        row:
          column width=200 height=50 flex-shrink=0
          column width=200 height=50 flex-shrink=0
      text `${left}:${n}:${log}` testId="summary"
"#;
    let (mut engine, node) = boot(with_scroll);
    scroll_and_take(&mut engine, node, ScrollMotion::Offset(200.));
    let turn = engine.turns(0).pop().unwrap();
    assert_eq!(turn.verdict, Verdict::Accepted);
    let Cause::Event(Event::Scroll {
        position: Some(pos),
        ..
    }) = turn.cause
    else {
        panic!("missing scroll position: {:?}", turn.cause);
    };
    assert_eq!((pos.offset, pos.maximum), (200., 200.));
    assert!(engine.refusal(turn.index).is_none());
    assert!(engine.action_refusal(turn.index).is_none());
    assert_eq!(text_of(&mut engine, "summary"), "200:0.5:");

    let scrollend_only = r#"component App:
  state n = 0.5
  state log = ""
  action stop(parts: string):
    log = parts
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scrollend=stop(range(n).join(",")) testId="list":
        row:
          column width=200 height=50 flex-shrink=0
          column width=200 height=50 flex-shrink=0
      text `${n}:${log}` testId="summary"
"#;
    let (mut engine, node) = boot(scrollend_only);
    assert_eq!(
        engine.post(Event::Scroll {
            node,
            motion: ScrollMotion::Offset(200.),
            position: None,
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::CommitRefused);
    let turn = engine.turns(0).pop().unwrap();
    assert_eq!(turn.verdict, Verdict::CommitRefused);
    assert!(turn.writes.is_empty(), "{:?}", turn.writes);
    assert!(engine.action_refusal(turn.index).is_some());
    assert_eq!(text_of(&mut engine, "summary"), "0.5:");
}

#[cfg(exact_native)]
#[test]
fn native_event_scroll_defers_scrollend_to_completed_observation() {
    let src = r#"component App:
  state left = -1
  state stops = 0
  action moved(x: number, y: number):
    left = x
  action stop:
    stops = stops + 1
  view:
    column:
      scroll width=200 height=60 overflow-x="auto" overflow-y="hidden" scroll=moved scrollend=stop testId="list":
        row:
          column width=200 height=50 flex-shrink=0
          column width=200 height=50 flex-shrink=0
      text `${left}:${stops}` testId="summary"
"#;
    let (mut engine, mut scroll) = boot_report(src);
    if let Some(rev) = scroll_and_take(&mut engine, scroll.node, ScrollMotion::Offset(200.)) {
        scroll.revision = rev.header.revision;
        scroll.generation = rev.header.generation;
    }
    assert_eq!(text_of(&mut engine, "summary"), "200:0");
    assert_eq!(
        report(&mut engine, scroll, "200", exact_scene::Phase::Completed),
        Verdict::Accepted
    );
    assert_eq!(text_of(&mut engine, "summary"), "200:1");
}

#[test]
fn pull_to_zoom_observes_native_overscroll_and_release_without_moving_the_document() {
    let (mut engine, list) = boot_report(VERTICAL_SCROLL);
    for (offset, expected) in [
        ("-42/300", Some("0:-42")),
        ("-42/300", None),
        ("0/300", Some("0:0")),
        ("-20/300", Some("0:-20")),
    ] {
        assert_eq!(
            report(&mut engine, list, offset, exact_scene::Phase::Changed),
            Verdict::Accepted
        );
        let writes = engine.turns(0).pop().unwrap().writes;
        match expected {
            Some(value) => assert!(writes.iter().any(|w| w.value.contains(value)), "{writes:?}"),
            None => assert!(writes.is_empty(), "{writes:?}"),
        }
    }
    scroll_and_take(&mut engine, list.node, ScrollMotion::By(12.));
    let writes = engine.turns(0).pop().unwrap().writes;
    assert!(
        writes.iter().any(|w| w.value.contains("0:12")),
        "{writes:?}"
    );
}
