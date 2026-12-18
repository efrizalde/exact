use super::*;
use crate::state::work_tests::allocation_work;

#[test]
fn projected_numeric_updates_share_storage_across_rows() {
    fn sample(n: usize, seed: bool) -> (usize, usize) {
        let items = (1..=n)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [{items}]
  view:
    column(width=800, height=600, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i + t, top=i - t, width=i, height=14)
"#
        );
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        if !seed {
            s.project_positions(|id| Some(id.slot)).unwrap();
        }
        s.action(ActionsId(0), &[]).unwrap();
        let work = allocation_work(|| {
            s.action(ActionsId(0), &[]).unwrap();
        });
        if !seed {
            let (revision, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(revision, 2);
            assert_eq!(offsets.len(), n);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (2, -2)));
        }
        work
    }
    for seed in [false, true] {
        let small = sample(8, seed);
        let large = sample(256, seed);
        eprintln!("seed={seed} allocations and bytes {small:?} {large:?}");
        assert_eq!(large.0 <= small.0 + 4, !seed);
        assert_eq!(large.1 <= small.1 + 32 * 248, !seed);
    }
}

#[test]
fn projected_single_axis_restores_every_row_on_a_late_overflow() {
    let source = r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [1, 2, 3]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i, top=(t == 2 && i == 3 ? 30000 : t - i * 1000), width=2, height=i)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
    s.project_positions(|id| Some(id.slot)).unwrap();
    for step in 1..=3 {
        s.action(ActionsId(0), &[]).unwrap();
        plain.action(ActionsId(0), &[]).unwrap();
        if step == 1 {
            let (_, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(offsets.len(), 3);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (0, 1)));
        } else {
            assert!(s.presentation_offsets().is_none());
            for index in 1..=3 {
                let id = s.reader().node_at(index).unwrap().id;
                assert_eq!(s.row_fields(id), plain.row_fields(id));
                assert_eq!(
                    *s.core().computed_style(id).unwrap(),
                    *plain.core().computed_style(id).unwrap()
                );
            }
        }
    }
}

#[test]
fn seeded_projection_prepares_only_pure_arithmetic_and_drops_it_on_relayout() {
    let source = r#"type Row = { id: number, size: number }
fn shift(clock: number, size: number) -> number = clock > 2 ? 0.5 : floor((clock + size) * 2)
component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [Row(id=1, size=2), Row(id=2, size=4)]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for r in data key=r.id:
        box(position="absolute", left=shift(t, r.size), top=t, width=2, height=2)
"#;
    for (top, prepared, dy) in [("t", 1, 1), ("shift(t, r.id)", 2, 2)] {
        let source = source.replace("top=t", &format!("top={top}"));
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
        let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
        session.project_positions(|id| Some(id.slot)).unwrap();
        let region = session.state.as_ref().unwrap().region.as_ref().unwrap();
        let rows = region
            .rows
            .as_ref()
            .unwrap()
            .1
            .downcast_ref::<Rows>()
            .unwrap();
        assert_eq!(rows.projection.as_ref().unwrap().numbers.len(), prepared);
        for step in 1..=4 {
            session.action(ActionsId(0), &[]).unwrap();
            plain.action(ActionsId(0), &[]).unwrap();
            if step <= 2 {
                let offsets = session.presentation_offsets().unwrap().1;
                assert_eq!(offsets.len(), 2);
                assert!(offsets
                    .iter()
                    .all(|&(_, x, y)| (x, y) == (step * 2, step * dy)));
            } else {
                assert!(session.presentation_offsets().is_none());
                for index in 1..=2 {
                    let id = session.reader().node_at(index).unwrap().id;
                    assert_eq!(session.row_fields(id), plain.row_fields(id));
                }
            }
        }
    }
}

fn rows_charge(session: &mut Session) -> (usize, &mut usize) {
    let region = session.state.as_mut().unwrap().region.as_mut().unwrap();
    super::super::kept(region.rows.as_mut().unwrap().1.as_mut()).charge_and_limit()
}

#[test]
fn a_refused_translation_keeps_the_old_charge_and_can_retry() {
    let plan = Plan::decode(
        &contract::compile(
            r#"component App
  state wide = false
  action flip
    wide = !wide
  view
    column
      for i in range(4) key=i
        box width=12 height=12 translate=`${i + (wide ? 10 : 1)}px 2px`
"#,
        )
        .unwrap()
        .encode(),
    )
    .unwrap();
    let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
    fn charge(session: &mut Session) -> (usize, &mut usize) {
        let region = session.state.as_mut().unwrap().region.as_mut().unwrap();
        super::super::kept(region.rows.as_mut().unwrap().1.as_mut()).charge_and_limit()
    }
    let (before, limit) = charge(&mut session);
    *limit = before + 3;
    #[cfg(debug_assertions)]
    let prior = session.retained();
    assert!(session.action(ActionsId(0), &[]).is_err());
    assert_eq!(charge(&mut session).0, before);
    #[cfg(debug_assertions)]
    assert_eq!(session.retained(), prior);
    // Each translation sets several fields from the same expression. Its
    // extra digit contributes one byte per box.
    *charge(&mut session).1 = before + 4;
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(charge(&mut session).0, before + 4);
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(charge(&mut session).0, before);
}

#[test]
fn incremental_translation_updates_match_fresh_renders_for_64_keyed_boxes() {
    let source = |shift: i32, tick: i32| {
        format!(
            r#"component App
  state shift = {shift}
  state tick = {tick}
  action grow
    shift = 10
  action step
    shift = 11
  action widen
    shift = 100
  action touch
    tick = tick + 1
  action reset
    shift = 0
  view
    column
      for i in range(64) key=i
        box width=12 height=12 translate=`${{tick < 0 ? 999 : i + shift}}px 2px`
"#
        )
    };
    let plan = Plan::decode(&contract::compile(&source(0, 0)).unwrap().encode()).unwrap();
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    let initial = rows_charge(&mut live).0;
    #[cfg(debug_assertions)]
    let rendered_before = live.core().table_work().read().rows_rendered;

    let steps = [
        (0u32, 10, 0, 10isize),
        (1, 11, 0, 10),
        (2, 100, 0, 74),
        (3, 100, 1, 74),
        (4, 0, 1, 0),
    ];
    for (action, shift, tick, delta) in steps {
        live.action(ActionsId(action), &[]).unwrap();
        let fresh_plan =
            Plan::decode(&contract::compile(&source(shift, tick)).unwrap().encode()).unwrap();
        let mut fresh = crate::boot(&fresh_plan, 2, Default::default()).unwrap();
        let expected = (initial as isize + delta) as usize;
        assert_eq!(rows_charge(&mut live).0, expected);
        assert_eq!(rows_charge(&mut fresh).0, expected);
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), fresh.retained());
        for index in 1..=64 {
            let live_id = live.reader().node_at(index).unwrap().id;
            let fresh_id = fresh.reader().node_at(index).unwrap().id;
            assert_eq!(live.row_fields(live_id), fresh.row_fields(fresh_id));
        }
    }
    #[cfg(debug_assertions)]
    assert_eq!(
        live.core().table_work().read().rows_rendered,
        rendered_before
    );
}

#[test]
fn host_style_leaf_updates_stage_charge_reads_and_grow_shrink_together() {
    let swap_source = |flip: bool| {
        format!(
            r#"component App
  state flip = {flip}
  action toggle
    flip = !flip
  view
    column
      for i in range(2) key=i
        box width=12 height=12 translate=`${{flip ? (i == 0 ? 10000 : 1) : (i == 0 ? 1 : 10000)}}px 2px`
"#
        )
    };
    let swap_plan =
        Plan::decode(&contract::compile(&swap_source(false)).unwrap().encode()).unwrap();
    for eager in [false, true] {
        let mut session = crate::boot(&swap_plan, 1, Default::default()).unwrap();
        let (before, limit) = rows_charge(&mut session);
        *limit = before;
        if eager {
            let region = session.state.as_mut().unwrap().region.as_mut().unwrap();
            super::super::kept(region.rows.as_mut().unwrap().1.as_mut()).seed_eager();
        }
        #[cfg(debug_assertions)]
        let prior = session.retained();
        let result = session.action(ActionsId(0), &[]);
        assert_eq!(result.is_ok(), !eager, "eager={eager}: {result:?}");
        assert_eq!(rows_charge(&mut session).0, before);
        if eager {
            #[cfg(debug_assertions)]
            assert_eq!(session.retained(), prior);
        } else {
            let fresh_plan =
                Plan::decode(&contract::compile(&swap_source(true)).unwrap().encode()).unwrap();
            let mut fresh = crate::boot(&fresh_plan, 2, Default::default()).unwrap();
            assert_eq!(rows_charge(&mut fresh).0, before);
            #[cfg(debug_assertions)]
            assert_eq!(session.retained(), fresh.retained());
        }
    }

    let reads_source = |use_a: bool, a: i32, b: i32| {
        format!(
            r#"component App
  state use_a = {use_a}
  state a = {a}
  state b = {b}
  action switch_src
    use_a = !use_a
  action grow_a
    a = 100
  action grow_b
    b = 200
  view
    column
      for i in range(4) key=i
        box width=12 height=12 translate=`${{i + (use_a ? a : b)}}px 2px`
"#
        )
    };
    let reads_plan = Plan::decode(
        &contract::compile(&reads_source(false, 1, 2))
            .unwrap()
            .encode(),
    )
    .unwrap();
    let mut live = crate::boot(&reads_plan, 1, Default::default()).unwrap();
    let initial = rows_charge(&mut live).0;
    #[cfg(debug_assertions)]
    let rendered_before = live.core().table_work().read().rows_rendered;

    for (action, use_a, a, b, delta) in [
        (0u32, true, 1, 2, 0usize),
        (1, true, 100, 2, 8),
        (2, true, 100, 200, 8),
    ] {
        live.action(ActionsId(action), &[]).unwrap();
        let fresh_plan = Plan::decode(
            &contract::compile(&reads_source(use_a, a, b))
                .unwrap()
                .encode(),
        )
        .unwrap();
        let mut fresh = crate::boot(&fresh_plan, 2, Default::default()).unwrap();
        assert_eq!(rows_charge(&mut live).0, initial + delta);
        assert_eq!(rows_charge(&mut fresh).0, initial + delta);
        #[cfg(debug_assertions)]
        assert_eq!(live.retained(), fresh.retained());
        for index in 1..=4 {
            let live_id = live.reader().node_at(index).unwrap().id;
            let fresh_id = fresh.reader().node_at(index).unwrap().id;
            assert_eq!(live.row_fields(live_id), fresh.row_fields(fresh_id));
        }
    }
    #[cfg(debug_assertions)]
    assert_eq!(
        live.core().table_work().read().rows_rendered,
        rendered_before
    );
}

#[test]
fn partial_dirty_and_multiple_host_style_expressions_match_fresh_renders() {
    let source = |wide: bool| {
        format!(
            r##"component App
  state wide = {wide}
  action flip
    wide = !wide
  view
    column
      for i in range(4) key=i
        box testId="tile" width=12 height=12 translate=`${{i < 2 ? (wide ? 100 : 1) : i}}px 2px` background-color=(i < 2 ? (wide ? "#112233" : "red") : "blue")
"##
        )
    };
    let plan = Plan::decode(&contract::compile(&source(false)).unwrap().encode()).unwrap();
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    // Only rows 0 and 1 read `wide`: each gains 2 bytes on `translate` (one charge
    // across its shared style fields) and 4 bytes on `background-color` (6 each, 12 total).
    let (before, limit) = rows_charge(&mut live);
    *limit = before + 11;
    #[cfg(debug_assertions)]
    let prior = live.retained();
    #[cfg(debug_assertions)]
    let rendered_before = live.core().table_work().read().rows_rendered;
    assert!(live.action(ActionsId(0), &[]).is_err());
    assert_eq!(rows_charge(&mut live).0, before);
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), prior);

    *rows_charge(&mut live).1 = before + 12;
    live.action(ActionsId(0), &[]).unwrap();
    assert_eq!(rows_charge(&mut live).0, before + 12);
    let fresh_plan = Plan::decode(&contract::compile(&source(true)).unwrap().encode()).unwrap();
    let mut fresh = crate::boot(&fresh_plan, 2, Default::default()).unwrap();
    assert_eq!(rows_charge(&mut fresh).0, before + 12);
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), fresh.retained());
    for index in 1..=4 {
        let live_id = live.reader().node_at(index).unwrap().id;
        let fresh_id = fresh.reader().node_at(index).unwrap().id;
        assert_eq!(live.row_fields(live_id), fresh.row_fields(fresh_id));
    }

    live.action(ActionsId(0), &[]).unwrap();
    assert_eq!(rows_charge(&mut live).0, before);
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), prior);
    #[cfg(debug_assertions)]
    assert_eq!(
        live.core().table_work().read().rows_rendered,
        rendered_before
    );
}

#[test]
fn sibling_nested_keyed_groups_preserve_field_caches_and_reset_every_box() {
    let source = |wide: bool| {
        format!(
            r#"component App
  state wide = {wide}
  action flip
    wide = !wide
  view
    column
      for g in range(2) key=g
        column
          for i in range(2) key=i
            box width=12 height=12 translate=`${{i + (wide ? 100 : 1)}}px 2px`
"#
        )
    };
    let translates = |s: &Session| -> Vec<[f32; 2]> {
        let reader = s.style_reader();
        (0..s.reader().len())
            .filter_map(|idx| {
                let node = s.reader().node_at(idx)?;
                let decl = s.core().declaration(node.id)?;
                reader.paint(decl, &node, [12., 12.])?.translate
            })
            .collect()
    };
    let plan = Plan::decode(&contract::compile(&source(false)).unwrap().encode()).unwrap();
    let mut live = crate::boot(&plan, 1, Default::default()).unwrap();
    let before = rows_charge(&mut live).0;
    #[cfg(debug_assertions)]
    let prior = live.retained();
    assert_eq!(
        translates(&live),
        vec![[1., 2.], [2., 2.], [1., 2.], [2., 2.]]
    );

    live.action(ActionsId(0), &[]).unwrap();
    assert_eq!(rows_charge(&mut live).0, before + 8);
    assert_eq!(
        translates(&live),
        vec![[100., 2.], [101., 2.], [100., 2.], [101., 2.]]
    );
    let fresh_wide_plan =
        Plan::decode(&contract::compile(&source(true)).unwrap().encode()).unwrap();
    let mut fresh_wide = crate::boot(&fresh_wide_plan, 2, Default::default()).unwrap();
    assert_eq!(rows_charge(&mut fresh_wide).0, before + 8);
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), fresh_wide.retained());

    live.action(ActionsId(0), &[]).unwrap();
    assert_eq!(rows_charge(&mut live).0, before);
    assert_eq!(
        translates(&live),
        vec![[1., 2.], [2., 2.], [1., 2.], [2., 2.]]
    );
    #[cfg(debug_assertions)]
    assert_eq!(live.retained(), prior);
    let fresh_reset = crate::boot(&plan, 3, Default::default()).unwrap();
    for idx in 0..live.reader().len() {
        let live_id = live.reader().node_at(idx).unwrap().id;
        let fresh_id = fresh_reset.reader().node_at(idx).unwrap().id;
        assert_eq!(live.row_fields(live_id), fresh_reset.row_fields(fresh_id));
    }
}

#[test]
fn near_limit_translation_overflow_reports_same_binding_as_ordinary_render() {
    let source = r#"component App
  state t = "1px 2px"
  state items = [0]
  action grow(v: string)
    t = v
  action grow_ordinary(v: string)
    t = v
    items = [0, 1]
  view
    column
      for i in items key=i
        box width=12 height=12 translate=t testId="overflow-sentinel-tag"
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut incremental = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut ordinary = crate::boot(&plan, 2, Default::default()).unwrap();
    // Occurrence budget before bindings is 18 bytes; `translate=t` fits under MAX_STRING
    // and the trailing literal `testId` (21 bytes) crosses it.
    let near = Value::str(&" ".repeat(exact_plan::strings::MAX_STRING - 25));
    let before = rows_charge(&mut incremental).0;
    #[cfg(debug_assertions)]
    let prior = incremental.retained();
    let inc_err = incremental
        .action(ActionsId(0), &[near.clone()])
        .unwrap_err();
    let ord_err = ordinary.action(ActionsId(1), &[near]).unwrap_err();
    assert_eq!(inc_err, ord_err);
    assert_eq!(rows_charge(&mut incremental).0, before);
    #[cfg(debug_assertions)]
    assert_eq!(incremental.retained(), prior);
}

#[test]
fn projected_numbers_keep_field_and_item_order_until_the_last_row_relayouts() {
    let source = r#"type Row = { id: number, speed: number }
fn move(t: number, v: number) -> number = t * v > 10 ? 0.5 : floor((t + 1) * v)
component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [Row(id=1, speed=2), Row(id=2, speed=4)]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for r in data key=r.id:
        box(position="absolute", top=move(t, r.speed), left=move(t, r.id), width=2, height=2)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    for mode in ["ordered", "reversed", "partial"] {
        let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
        let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
        session.project_positions(|id| Some(id.slot)).unwrap();
        let region = session.state.as_mut().unwrap().region.as_mut().unwrap();
        let rows = region
            .rows
            .as_mut()
            .unwrap()
            .1
            .downcast_mut::<Rows>()
            .unwrap();
        let numbers = &mut rows.projection.as_mut().unwrap().numbers;
        assert_eq!(numbers.len(), 2);
        // A reordered or incomplete set must use the checked binding lookup.
        if mode == "reversed" {
            numbers.reverse();
        } else if mode == "partial" {
            drop(numbers.remove(0));
        }
        for step in 1..=4 {
            session.action(ActionsId(0), &[]).unwrap();
            plain.action(ActionsId(0), &[]).unwrap();
            if step <= 2 {
                let (_, offsets) = session.presentation_offsets().unwrap();
                assert_eq!(offsets.len(), 2);
                assert_eq!((offsets[0].1, offsets[0].2), (step, 2 * step));
                assert_eq!((offsets[1].1, offsets[1].2), (2 * step, 4 * step));
            } else {
                assert!(session.presentation_offsets().is_none());
                for index in 1..=2 {
                    let id = session.reader().node_at(index).unwrap().id;
                    assert_eq!(session.row_fields(id), plain.row_fields(id));
                }
            }
        }
    }
}

#[test]
fn stationary_text_visits_identities_only_for_partial_updates() {
    let source = r#"component App
  state items = [9, 11, 2, 0]
  state shared = 0
  state side = 0
  action bump
    shared = shared + 1
  action partial
    side = side + 1
  action replace
    items = [9, 19, 2, 0]
  view
    column
      for i in items key=(i % 8)
        text (shared + i + (i + shared < 4 ? side : 0)).toString()
"#;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut session = crate::boot(&p, 1, Default::default()).unwrap();
    let rows = installed_rows(&session).0;
    assert_eq!(rows.replaced, 0);
    let initial = rows.bytes;
    let slots = rows.kept[3].slots.as_ptr();
    for (action, n, labels) in [
        (0, 0, ["10", "12", "3", "1"]),
        (1, 2, ["10", "12", "4", "2"]),
        (0, 0, ["11", "13", "4", "3"]),
        (1, 1, ["11", "13", "4", "4"]),
        (2, 0, ["11", "21", "4", "4"]),
        (0, 0, ["12", "22", "5", "5"]),
    ] {
        let before = installed_rows(&session).0.readers.visited();
        session.action(ActionsId(action), &[]).unwrap();
        let rows = installed_rows(&session).0;
        assert_eq!(rows.readers.visited() - before, n);
        assert_eq!(rows.replaced, usize::from(action == 2));
        assert_eq!(rows.bytes, initial + 1);
        assert_eq!(rows.kept[3].slots.as_ptr(), slots);
        for (index, expected) in labels.into_iter().enumerate() {
            assert_eq!(
                session.reader().node_at(index as u32 + 1).unwrap().text,
                expected
            );
        }
    }
}

fn installed_rows(s: &crate::Session) -> (&Rows, &Instances<Value>) {
    let region = s.state.as_ref().unwrap().region.as_ref().unwrap();
    let kept = region.rows.as_ref().unwrap().1.as_ref();
    (kept.downcast_ref::<Rows>().unwrap(), &region.live)
}

#[test]
fn nested_input_sites_retire_after_a_shared_or_inner_edit() {
    for root_reads in [false, true] {
        let root_label = if root_reads {
            "text (shown ? \"on\" : \"off\")"
        } else {
            "text g"
        };
        let source = r#"component App
  state shown = false
  state chosen = ""
  action toggle
    shown = !shown
  action choose(id: string)
    chosen = id
  view
    view
      for g in ["A", "A:1"] key=g
        view
          ROOT_LABEL
          view
            for id in ["x", "xx"] key=id
              view
                if shown
                  button testId=`${g}-${id}` press=choose(id)
                    text `${g}:${id}`
"#
        .replace("ROOT_LABEL", root_label);
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        for visible in [true, false].into_iter().cycle().take(6) {
            s.action(ActionsId(0), &[]).unwrap();
            let (rows, live) = installed_rows(&s);
            let children: Vec<_> = rows
                .kept
                .iter()
                .flat_map(|row| row.nested.iter().map(|n| n.rows.replaced))
                .collect();
            assert_eq!(live.len(), if visible { 4 } else { 0 });
            assert_eq!(live.binds(), visible);
            assert_eq!(children.len(), 2);
            if root_reads {
                assert_eq!(rows.replaced, 2);
                assert_eq!(children, [0, 0]);
            } else {
                assert_eq!(rows.replaced, 0);
                assert_eq!(children, if visible { [0, 0] } else { [2, 2] });
            }
            for id in ["A-x", "A-xx", "A:1-x", "A:1-xx"] {
                let target = s.target(id);
                assert_eq!(target.is_some(), visible);
                if let Some(button) = target {
                    assert!(s.handler(button, exact_plan::EventKind::Press).is_some());
                    s.dispatch(button, exact_plan::EventKind::Press, None)
                        .unwrap();
                }
            }
        }
    }
}

#[test]
fn component_frames_and_input_sites_retire_before_remount() {
    let source = r#"component App:
  state shown = false
  action toggle:
    shown = !shown
  view:
    view:
      for i in ["a", "a:1"] key=i:
        view:
          if shown:
            Leaf(id=i)
component Leaf(id: string):
  state clicks = 0
  action bump:
    clicks = clicks + 1
  view:
    button testId=id press=bump:
      text `${clicks}`
"#;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let mut links = crate::DYNAMIC;
    links.property_mask |= crate::COMPONENTS;
    let mut s = crate::boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    for visible in [true, false].into_iter().cycle().take(6) {
        s.action(ActionsId(0), &[]).unwrap();
        let (rows, live) = installed_rows(&s);
        assert_eq!(live.len(), if visible { 4 } else { 0 });
        assert_eq!(rows.replaced, if visible { 0 } else { 2 });
        if visible {
            let target = s.target("a:1").unwrap();
            let label = s.reader().child_order(target).get(0).unwrap();
            assert_eq!(s.reader().get(label).unwrap().text, "0");
            s.dispatch(target, exact_plan::EventKind::Press, None)
                .unwrap();
            assert_eq!(s.reader().get(label).unwrap().text, "1");
        } else {
            assert!(s.target("a:1").is_none());
        }
    }
}

#[test]
fn stationary_row_switches_its_nested_readers_at_equal_charge() {
    let source = r#"component App
  state swap = false
  state right = 1
  state left = 0
  action switchSide
    swap = !swap
  action bump
    right = right + 1
  view
    column
      for i in [1] key=i
        column
          if swap
            column
              for j in [2] key=j
                text (i + j + right).toString()
          else
            column
              for j in [2] key=j
                text (i + j + left).toString()
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    let initial = installed_rows(&s).0.bytes;
    for (action, expected) in [(0, "4"), (1, "5"), (0, "3")] {
        s.action(ActionsId(action), &[]).unwrap();
        let rows = installed_rows(&s).0;
        assert_eq!(rows.bytes, initial);
        assert_eq!(rows.nested_placed(), 1);
        let label = rows.kept[0].nested[0].rows.kept[0].slots[0];
        assert_eq!(s.reader().get(label).unwrap().text, expected);
    }
}

#[test]
fn edited_text_rows_allocate_the_identity_and_path_once() {
    fn work(size: usize) -> (usize, usize) {
        let key = "q".repeat(size);
        let source = format!(
            r#"component App
  state shared = 0
  action edit
    shared = shared + 1
  view
    column
      for item in ["{key}:a", "{key}:b"] key=item
        text shared.toString()
"#
        );
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        s.action(ActionsId(0), &[]).unwrap();
        let cost = allocation_work(|| {
            s.action(ActionsId(0), &[]).unwrap();
        });
        for i in 1..=2 {
            assert_eq!(s.reader().node_at(i).unwrap().text, "2");
        }
        cost
    }
    let short = work(100);
    let long = work(600);
    eprintln!("two stationary rows, short and long keys {short:?} {long:?}");
    // Each of two rows needs the occurrence identity and the rendered path.
    assert!(long.1 <= short.1 + 2 * 2 * 500);
}

#[test]
fn stationary_labels_keep_only_identical_field_storage() {
    let source = r#"component App
  state tick = 9
  action edit
    tick = tick + 1
  view
    column
      for i in [0, 1] key=i
        text tick.toString() font-size=16 height=(20 + i * tick)
"#;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    for tick in [10, 11] {
        let before = installed_rows(&s).1.clone();
        s.action(ActionsId(0), &[]).unwrap();
        for i in 0..2 {
            let node = s.reader().node_at(i + 1).unwrap();
            assert_eq!(node.text, tick.to_string().as_str());
            let current = s.row_fields(node.id);
            assert_eq!(current.len(), 2);
            assert_eq!(core::ptr::eq(before.fields(node.id), current), i == 0);
            assert!(current
                .iter()
                .any(|(_, v)| *v == Some(Value::Number((20 + i * tick) as f64))));
        }
    }
}

#[test]
fn a_stationary_leaf_records_a_zero_sign_change() {
    let source = r#"component App
  state sign = 1
  action flip
    sign = -1 * sign
  view
    column
      for i in [0, 1] key=i
        text sign.toString() left=(sign * i)
"#;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    for sign in [-1.0_f64, 1.0] {
        s.action(ActionsId(0), &[]).unwrap();
        for i in 0..2 {
            let id = s.reader().node_at(i + 1).unwrap().id;
            let [(_, Some(Value::Number(value)))] = s.row_fields(id) else {
                panic!("left field");
            };
            assert_eq!(value.to_bits(), (sign * f64::from(i)).to_bits());
        }
    }
}

#[test]
fn keyed_placement_reuses_the_edits_for_publication() {
    use exact_core::keyed::{text::Row, Scalar};
    let source = r#"component App
  view
    column
      for i in range(16) key=i
        text "same"
"#;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    let parent = s.reader().node_at(0).unwrap().id;
    let rows = s.core.collection(parent).unwrap();
    let edits: Vec<_> = rows
        .iter()
        .map(|id| {
            let Some(Scalar::Utf8(key)) = rows.row(id).unwrap().key(0) else {
                panic!("row key");
            };
            Placed::Update {
                id,
                node: Node {
                    row: Row {
                        key: key.clone(),
                        text: Some(Value::from("same")),
                        test_id: None,
                    },
                    declaration: s.core.declaration(id).unwrap(),
                    kind: exact_core::layout_seam::LayoutKind::Text,
                    fields: Vec::new(),
                    children: Vec::new(),
                },
            }
        })
        .collect();
    assert_eq!(edits.len(), 16);
    s.core
        .turn(|turn| {
            let (allocations, _) = allocation_work(|| {
                place(
                    turn,
                    parent,
                    edits,
                    &Instances::default(),
                    &mut Instances::default(),
                    Value::text,
                    crate::held,
                    |_, _, _, _| unreachable!(),
                )
                .unwrap();
            });
            // The receipt borrows unchanged labels and keeps one buffer.
            assert!(allocations <= 1, "{allocations} allocations");
            Ok(())
        })
        .unwrap();
}

#[test]
fn keyed_label_updates_validate_the_batch_and_keep_duplicate_order() {
    use exact_core::keyed::{text::Row, Scalar};
    let source = r#"component App
  view
    column
      for i in range(2) key=i
        text "old"
"#;
    let p = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&p, 1, Default::default()).unwrap();
    let parent = s.reader().node_at(0).unwrap().id;
    let rows = s.core.collection(parent).unwrap();
    let base = rows.base();
    let id = rows.iter().next().unwrap();
    let Some(Scalar::Utf8(key)) = rows.row(id).unwrap().key(0).cloned() else {
        panic!("row key");
    };
    let declaration = s.core.declaration(id).unwrap();
    let edit = |key: &str, text: &'static str| Placed::Update {
        id,
        node: Node {
            row: Row {
                key: key.into(),
                text: Some(Value::from(text)),
                test_id: None,
            },
            declaration,
            kind: exact_core::layout_seam::LayoutKind::Text,
            fields: Vec::new(),
            children: Vec::new(),
        },
    };
    for (last, abort) in [
        ("stale", false),
        (key.as_str(), true),
        (key.as_str(), false),
    ] {
        let stale = last != key;
        let result = s.core.turn(|turn| {
            let result = place(
                turn,
                parent,
                vec![edit(&key, "a"), edit(last, "b")],
                &Instances::default(),
                &mut Instances::default(),
                Value::text,
                crate::held,
                |_, _, _, _| unreachable!(),
            );
            if stale {
                assert_eq!(result, Err(exact_core::CoreFault::StaleBase));
                assert_eq!(turn.collection(parent).unwrap().base(), base);
            } else {
                result.unwrap();
                assert_eq!(
                    turn.collection(parent).unwrap().row(id).unwrap().fields()[1],
                    Scalar::Utf8("b".into())
                );
            }
            if abort {
                return Err(exact_core::CoreFault::InvalidPlan);
            }
            Ok(())
        });
        let failed = stale || abort;
        assert_eq!(result.is_err(), failed);
        let rows = s.core.collection(parent).unwrap();
        assert_eq!(rows.base().version, base.version + u64::from(!failed));
        let expected = if failed { "old" } else { "b" };
        assert_eq!(s.reader().node_at(1).unwrap().text, expected);
        assert_eq!(
            rows.row(id).unwrap().fields()[1],
            Scalar::Utf8(expected.into())
        );
    }
}
