use super::*;

#[test]
fn structural_rows_do_not_reserve_side_tables_per_node() {
    use core::mem::size_of;
    let payload = size_of::<(SlotId, Item)>();
    let reserved = size_of::<Fresh>();
    assert!(
        reserved <= payload,
        "a fresh node reserves {reserved} bytes for {payload} bytes of identity and item"
    );
    fn stride<T>(_: &[T]) -> usize {
        size_of::<T>()
    }
    let rebuilt = stride(&Built::default().rebuilt);
    let payload = size_of::<(usize, u32, Node, Option<Vec<u32>>)>();
    assert!(
        rebuilt <= payload,
        "a rebuilt node reserves {rebuilt} bytes for {payload} bytes of data"
    );
}

#[cfg(exact_native)]
#[test]
fn structural_rows_keep_their_storage_through_native_publication() {
    let mut built = Built::default();
    let fresh = built.fresh_rows.get_or_insert_with(Box::default);
    fresh.texts.insert(2, (Default::default(), "Inbox".into()));
    let address = fresh.texts[&2].1.as_ptr();
    built
        .rows
        .labels
        .insert(1, (Default::default(), "Unread".into()));
    let (_, rows, _) = built.native_change();
    assert_eq!(rows.labels[&1].1, "Unread");
    assert_eq!(rows.texts[&2].1.as_ptr(), address, "copied the new text");
    let copy = rows.clone();
    assert_ne!(copy.texts[&2].1.as_ptr(), address);
    built.retain_native_rows(rows);
    assert_eq!(built.rows.texts[&2].1.as_ptr(), address);
}

#[test]
fn structural_rows_move_whole_tables_into_empty_destinations() {
    let mut rows = Sides::default();
    for n in 1..=64 {
        rows.texts.insert(n, (Default::default(), "Subject".into()));
    }
    rows.labels.insert(1, (Default::default(), "Unread".into()));
    let mut held = Sides::default();
    held.labels.insert(1, (Default::default(), "Read".into()));
    held.labels.insert(2, (Default::default(), "Draft".into()));
    let addresses = |s: &Sides| {
        s.texts
            .values()
            .map(core::ptr::from_ref)
            .collect::<Vec<_>>()
    };
    let original = addresses(&rows);
    assert_ne!(addresses(&rows.clone()), original);
    crate::carried::merge_sides(&mut held, rows);
    assert_eq!(held.labels[&1].1, "Unread");
    assert_eq!(held.labels[&2].1, "Draft");
    assert_eq!(addresses(&held), original, "rebuilt the text table");
}

#[test]
fn splice_keeps_adjacent_created_subtrees_together() {
    for width in [8, 360, 8_000] {
        let splice = Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(0..width),
                Slot::Fresh(width..width + 1),
                Slot::Held(6..8),
                Slot::Fresh(width + 1..width + 4),
            ],
        );
        assert_eq!(splice.len(), width + 6);
        assert_eq!(splice.held, [(6, 8, width + 1)]);
        assert_eq!(splice.parts.len(), 3, "expanded {width} created nodes");
    }
}

#[test]
fn splice_regions_preserve_moves_and_visit_only_displaced_rows() {
    let item = |n| Item {
        node: Node {
            node: n,
            ..Node::default()
        },
        children: vec![n + 100],
    };
    let mut held: Vec<_> = (0..10).map(item).collect();
    let mut fresh: Vec<_> = (10..13)
        .map(|n| Fresh {
            id: SlotId::initial(n),
            item: item(n),
        })
        .collect();
    // Swap two disjoint subtrees across an insertion and a deletion that cancel.
    // A deeper insertion shares its position with the following replacement.
    let splices = [
        Splice::new(1, 2, 1, vec![Slot::Held(7..8)]),
        Splice::new(3, 3, 2, vec![Slot::Fresh(0..1)]),
        Splice::new(3, 4, 1, vec![Slot::Fresh(1..2)]),
        Splice::new(5, 6, 1, vec![]),
        Splice::new(7, 8, 1, vec![Slot::Held(1..2)]),
        Splice::new(9, 9, 1, vec![Slot::Fresh(2..3)]),
    ];
    let (placed, visits) = install_splices(&mut held, &mut fresh, &splices);
    assert_eq!(placed, [10, 11, 12].map(SlotId::initial));
    assert_eq!(visits.collect::<Vec<_>>(), [1, 3, 4, 5, 7, 9, 10]);
    assert_eq!(held, [0, 7, 2, 10, 11, 4, 6, 1, 8, 12, 9].map(item));

    let cut = Splice::new(1, 10, 1, vec![]);
    let (placed, visits) = install_splices(&mut held, &mut [], &[cut]);
    assert!(placed.is_empty());
    assert_eq!(visits.collect::<Vec<_>>(), [1]);
    assert_eq!(held, [0, 9].map(item));
}

#[test]
fn splice_merges_edits_with_created_runs_in_preorder() {
    let item = |node| Item {
        node: Node {
            node,
            ..Node::default()
        },
        ..Item::default()
    };
    let mut built = Built::default();
    built.fresh = (20..28)
        .map(|n| Fresh {
            id: SlotId::initial(n),
            item: item(n),
        })
        .collect();
    built.items = [12, 3, 10, 1, 6, 7].map(|i| (i, item(i as u32))).into();
    // An insertion at the end of a deeper parent shares the next run's start.
    built.splices = vec![
        Splice::new(3, 3, 2, vec![Slot::Fresh(0..2)]),
        Splice::new(
            3,
            9,
            1,
            vec![
                Slot::Fresh(2..4),
                Slot::Held(6..8),
                Slot::Fresh(4..7),
                Slot::Held(3..4),
            ],
        ),
        Splice::new(11, 11, 1, vec![Slot::Fresh(7..8)]),
    ];
    built.index_held();
    let order = |b: &Built| {
        b.ordered_items()
            .iter()
            .map(|i| i.node.node)
            .collect::<Vec<_>>()
    };
    let expected = [1, 20, 21, 22, 23, 6, 7, 24, 25, 26, 3, 10, 27, 12];
    assert_eq!(order(&built), expected);
    built.held.clear();
    assert_ne!(order(&built), expected, "ignored the moved subtrees");
}

#[cfg(exact_native)]
mod refill_equivalence {
    use crate::{CoreEngine, HostInputs, RowPairConfig, Seed};
    use exact_engine_api::{
        Acknowledgement, Engine, Event, Metrics, StyledPlatform, Verdict, Viewport,
    };
    use exact_scene::{Observation, Observed, Phase, Snapshot};

    const VIEWPORT: Viewport = Viewport {
        width: 480.,
        height: 420.,
        font: 16.,
    };

    fn host() -> HostInputs {
        struct Grid;
        impl StyledPlatform for Grid {
            fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
                let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
                let size = r.runs[0].style.font_size;
                let width = match r.width {
                    exact_scene::text::AxisOffer::Definite(w) if w > 0. => w,
                    _ => 420.,
                };
                let char_w = size * 0.55;
                let per_line = (width / char_w).floor().max(1.) as usize;
                let lines = text.chars().count().div_ceil(per_line).max(1) as f32;
                let used = if lines > 1. {
                    width
                } else {
                    (text.chars().count() as f32) * char_w
                };
                Metrics::new(used, lines * size * 1.25, size * 0.8)
            }
        }
        HostInputs {
            viewport: VIEWPORT,
            platform: Box::new(Grid),
            column: exact_core_plan::StyleColumn::Web,
        }
    }

    fn boot_pair(src: &str) -> (CoreEngine, Snapshot, CoreEngine, Snapshot) {
        let plan = contract::compile(src).expect("compile contract");
        let mut fast = CoreEngine::new(&plan, 1, host()).expect("boot fast");
        let mut oracle = CoreEngine::new(&plan, 1, host()).expect("boot oracle");
        fast.set_row_pairs(Some(RowPairConfig::DEFAULT));
        oracle.set_row_pairs(Some(RowPairConfig::DEFAULT));
        oracle.tests.seed = Seed::FullProjection;
        fast.open("/").expect("open fast");
        oracle.open("/").expect("open oracle");
        let mut s_fast = Snapshot::default();
        let mut s_oracle = Snapshot::default();
        let r_fast = fast.take_revision().unwrap().expect("initial fast rev");
        let r_oracle = oracle.take_revision().unwrap().expect("initial oracle rev");
        s_fast.apply(&r_fast).unwrap();
        s_oracle.apply(&r_oracle).unwrap();
        assert_eq!(fast.acknowledge(ack_of(r_fast.header)), Verdict::Accepted);
        assert_eq!(
            oracle.acknowledge(ack_of(r_oracle.header)),
            Verdict::Accepted
        );
        assert_eq!(s_fast.tables(), s_oracle.tables());
        (fast, s_fast, oracle, s_oracle)
    }

    fn ack_of(h: exact_scene::Header) -> Acknowledgement {
        Acknowledgement::new(h.session, h.revision, h.generation)
    }

    fn list_node(snapshot: &Snapshot) -> u32 {
        snapshot
            .tables()
            .items
            .iter()
            .find(|i| i.node.flags & exact_scene::flag::SCROLLS != 0)
            .expect("virtualized list node")
            .node
            .node
    }

    fn step_scroll(
        fast: &mut CoreEngine,
        s_fast: &mut Snapshot,
        oracle: &mut CoreEngine,
        s_oracle: &mut Snapshot,
        offset: f64,
        label: &str,
    ) {
        for (eng, snap) in [(&mut *fast, &mut *s_fast), (&mut *oracle, &mut *s_oracle)] {
            let list = list_node(snap);
            let h = snap.header;
            let gen = snap.item(list).unwrap().node.generation;
            let value = offset.to_string().into_bytes();
            let record = Observation {
                session: h.session,
                revision: h.revision,
                generation: h.generation,
                node: list,
                node_generation: gen,
                interaction: 0,
                kind: Observed::Scroll as u32,
                phase: Phase::Changed as u32,
                value_offset: 0,
                value_count: value.len() as u32,
            };
            assert_eq!(eng.post(Event::Observed { record, value }), Verdict::Queued);
            assert_eq!(eng.run(), Verdict::Accepted);
            if let Some(rev) = eng.take_revision().unwrap() {
                snap.apply(&rev).unwrap();
                assert_eq!(eng.acknowledge(ack_of(rev.header)), Verdict::Accepted);
            }
        }
        assert_eq!(
            s_fast.tables(),
            s_oracle.tables(),
            "tables diverged at {label} (offset={offset})"
        );
        assert_eq!(
            fast.view.last.as_ref().unwrap().rows.image(),
            oracle.view.last.as_ref().unwrap().rows.image(),
            "PublishedRows diverged at {label} (offset={offset})"
        );
    }

    fn step_press(
        fast: &mut CoreEngine,
        s_fast: &mut Snapshot,
        oracle: &mut CoreEngine,
        s_oracle: &mut Snapshot,
        name: &str,
        label: &str,
    ) {
        for (eng, snap) in [(&mut *fast, &mut *s_fast), (&mut *oracle, &mut *s_oracle)] {
            let exact_engine_api::Answered::Node(Some(id)) = eng
                .sync(exact_engine_api::Question::Find {
                    test_id: name.into(),
                })
                .unwrap_or_else(|e| panic!("find {name:?} at {label}: {e:?}"))
            else {
                panic!("missing testId {name:?} at {label}");
            };
            let h = snap.header;
            let gen = snap.item(id).unwrap().node.generation;
            assert_eq!(
                eng.post(Event::Shown {
                    revision: h.revision,
                    generation: gen,
                    input: Box::new(Event::Press { node: id }),
                }),
                Verdict::Queued
            );
            assert_eq!(eng.run(), Verdict::Accepted);
            if let Some(rev) = eng.take_revision().unwrap() {
                snap.apply(&rev).unwrap();
                assert_eq!(eng.acknowledge(ack_of(rev.header)), Verdict::Accepted);
            }
        }
        assert_eq!(
            s_fast.tables(),
            s_oracle.tables(),
            "tables diverged after press {name:?} ({label})"
        );
        assert_eq!(
            fast.view.last.as_ref().unwrap().rows.image(),
            oracle.view.last.as_ref().unwrap().rows.image(),
            "PublishedRows diverged after press {name:?} ({label})"
        );
    }

    #[test]
    fn nav_list_sweeps_jumps_heights_header_and_routes_match_full_projection() {
        let src = r##"
routes nav
  home "/"
    detail "/detail/:id"
  notfound
component App
  state count = 120
  state title_n = 1
  state selected = -1
  state expanded = -1
  action bumpTitle
    title_n = title_n + 1
  action pushDetail
    nav = push(nav, path("detail", "7"))
  action goBack
    nav = back(nav)
  action setEmpty
    count = 0
  action setShort
    count = 3
  action setLong
    count = 120
  action pick(i: number)
    selected = i
  action toggleExpand(i: number)
    expanded = (expanded == i ? -1 : i)
  view
    main navigationBack="back" flex-grow=1
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationBar="auto" navigationScroll="feed" flex-grow=1
          header
            text `Inbox ${title_n}` role="heading" aria-level=1
            button id="back" press=goBack testId="go-back"
              text "Back"
          if e.name == "home"
            row gap=4
              button press=bumpTitle testId="bump-title"
                text "Bump"
              button press=pushDetail testId="push-detail"
                text "Push"
              button press=setEmpty testId="set-empty"
                text "Empty"
              button press=setShort testId="set-short"
                text "Short"
              button press=setLong testId="set-long"
                text "Long"
            list id="feed" height=300 overflow-y="auto"
              for i in range(count) key=i
                column padding=8 gap=4 background-color=(selected == i ? "#dbeafe" : "#ffffff")
                  row gap=6
                    text `Row ${i}` font-size=14 font-weight=600
                    button press=pick(i) testId=`sel-${i}`
                      text "Sel"
                    button press=toggleExpand(i) testId=`exp-${i}`
                      text "Exp"
                  if expanded == i
                    text "Expanded dynamic multi-line content that increases the height of this specific virtualized row substantially across several wrapped lines." font-size=12
          if e.name == "detail"
            column padding=12
              text `Detail ${e.params.id}`
              button press=goBack testId="pop-route"
                text "Pop"
"##;
        let (mut fast, mut s_fast, mut oracle, mut s_oracle) = boot_pair(src);

        // Verify direct delta path avoids cloning the whole projection on nav list refill.
        let before_copied = fast.table_work().unwrap().bytes_copied;
        // Forward sweep across multiple window boundaries.
        for step in 1..=14 {
            step_scroll(
                &mut fast,
                &mut s_fast,
                &mut oracle,
                &mut s_oracle,
                f64::from(step * 120),
                "forward",
            );
        }
        let after_copied = fast.table_work().unwrap().bytes_copied;
        let oracle_copied = oracle.table_work().unwrap().bytes_copied;
        assert!(
            (after_copied - before_copied) * 3 < oracle_copied,
            "direct nav delta should copy far fewer bytes than full projection (fast={}, oracle={})",
            after_copied - before_copied,
            oracle_copied
        );

        // Backward sweep.
        for step in (0..14).rev() {
            step_scroll(
                &mut fast,
                &mut s_fast,
                &mut oracle,
                &mut s_oracle,
                f64::from(step * 120),
                "backward",
            );
        }
        // Selection and dynamic row height expansion, then rapid jumps & return.
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "sel-1",
            "select row 1",
        );
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "exp-1",
            "expand row 1",
        );
        for offset in [2400., 60., 3600., 0.] {
            step_scroll(
                &mut fast,
                &mut s_fast,
                &mut oracle,
                &mut s_oracle,
                offset,
                "jump",
            );
        }
        // Header mutation must fall back and update chrome title identically.
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "bump-title",
            "header title",
        );
        // Route push & pop must update entries/chrome/covered identically.
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "push-detail",
            "push route",
        );
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "pop-route",
            "pop route",
        );
        // Empty -> short -> long list transitions & subsequent sweep.
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "set-empty",
            "empty list",
        );
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "set-short",
            "short list",
        );
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "set-long",
            "restore long",
        );
        step_scroll(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            720.,
            "post-restore",
        );
    }

    #[test]
    fn tabbed_routes_list_sweep_and_tab_badge_mutation_match_full_projection() {
        let src = r##"
routes nav
  tab feed "/"
  tab settings "/settings"
  notfound
component App
  state unread = 2
  action pick(name: string)
    nav = select(nav, name)
  action bumpUnread
    unread = unread + 1
  view
    column flex-grow=1
      main navigationBack="back" flex-grow=1
        for t in nav.tabs key=t.name
          for e in t.stack key=e.id
            column navigationKey=`${e.id}` navigationBar="auto" flex-grow=1
              header
                text "Feed" role="heading" aria-level=1
              if e.name == "feed"
                list height=260 overflow-y="auto"
                  for i in range(80) key=i
                    column padding=8
                      text `Item ${i}`
              if e.name == "settings"
                column padding=8
                  text "Settings"
      row role="tablist"
        button role="tab" aria-selected=(nav.tab == "feed") press=pick("feed") testId="tab-feed"
          image "symbol:sf/tray" width=18 height=18
          text "Feed"
          text `${unread}` role="status"
        button role="tab" aria-selected=(nav.tab == "settings") press=pick("settings") testId="tab-settings"
          image "symbol:sf/gear" width=18 height=18
          text "Settings"
      button press=bumpUnread testId="bump-unread"
        text "+1"
"##;
        let (mut fast, mut s_fast, mut oracle, mut s_oracle) = boot_pair(src);
        for offset in [140., 280., 420., 560., 140., 0.] {
            step_scroll(
                &mut fast,
                &mut s_fast,
                &mut oracle,
                &mut s_oracle,
                offset,
                "tab-sweep",
            );
        }
        // Mutating tab badge outside route content must fall back and stay bit-for-bit identical.
        step_press(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            "bump-unread",
            "tab badge",
        );
        step_scroll(
            &mut fast,
            &mut s_fast,
            &mut oracle,
            &mut s_oracle,
            350.,
            "post-badge-sweep",
        );
    }
}
