use super::*;

fn boot_components(plan: &Plan) -> Session {
    let mut links = crate::DYNAMIC;
    links.property_mask |= crate::COMPONENTS;
    if crate::tab_panels(plan) != 0 {
        links.regions = Some(crate::TAB_REGIONS);
        links.columns = Some(&crate::TAB_COLUMNS);
    }
    crate::boot_selected(plan, 1, Default::default(), "/", 0., links).unwrap()
}

#[test]
fn a_row_in_a_slot_fill_replays_only_the_changed_leaf_in_its_callers_scope() {
    let source = r#"component App:
  state label = "old"
  action change:
    label = "new"
  view:
    view:
      for name in ["caller"] key=name:
        Wrapper():
          view:
            for k in range(8) key=k:
              text (k == 2 ? `${name} ${label}` : name) testId=`label-${k}`
        Wrapper():
          view
component Wrapper:
  slot
  view:
    view:
      for word in ["wrapper"] key=word:
        children
"#;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    assert_eq!(plan.component_defs.len(), 1);
    let mut live = boot_components(&plan);
    let label = live.target("label-2").unwrap();
    assert_eq!(live.reader().get(label).unwrap().text, "caller old");
    let before = live.state.as_ref().unwrap().evaluations;
    live.action(ActionsId(0), &[]).unwrap();
    assert_eq!(live.reader().get(label).unwrap().text, "caller new");
    assert_eq!(live.state.as_ref().unwrap().evaluations - before, 1);
}

#[test]
fn stateless_slot_fills_keep_direct_style_updates_for_keyed_leaves() {
    let source = r##"component App:
  state shown = true
  action toggle:
    shown = !shown
  view:
    view:
      for name in ["caller"] key=name:
        Wrapper():
          view:
            for k in range(8) key=k:
              view background-color=(shown ? "#111111" : "#222222")
        Wrapper():
          view
component Wrapper:
  slot
  view:
    view:
      children
"##;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    assert_eq!(plan.component_defs.len(), 1);
    let mut live = boot_components(&plan);
    let field = plan
        .bindings
        .iter()
        .find(|b| b.kind == exact_plan::BindingKind::Style)
        .unwrap()
        .id;
    let choices = |s: &Session| {
        let scene = s.reader();
        (0..scene.len())
            .filter_map(|i| scene.node_at(i)?.properties.style_choice(field))
            .collect::<Vec<_>>()
    };
    let original = choices(&live);
    assert_eq!(original.len(), 8);
    let before = live.state.as_ref().unwrap().evaluations;
    live.action(ActionsId(0), &[]).unwrap();
    let changed = choices(&live);
    assert_eq!(changed.len(), 8);
    assert!(changed.iter().zip(&original).all(|(a, b)| a != b));
    assert_eq!(live.state.as_ref().unwrap().evaluations, before);
}

#[test]
fn a_local_write_in_an_independent_component_row_renders_only_its_leaf() {
    let source = r#"component App:
  state extra = false
  view:
    column:
      for group in ["one"] key=group:
        Panel()
        if extra:
          Panel()
component Panel:
  view:
    view:
      for i in range(8) key=i:
        Leaf(id=`leaf-${i}`)
component Leaf(id: string):
  state clicks = 0
  action bump:
    clicks = clicks + 1
  view:
    button testId=id press=bump:
      text `${clicks}`
"#;
    let tabbed = source
        .replace(
            "    column:",
            r#"    column navigationKey="none" navigationBack="back" position="relative":"#,
        )
        .replace(
            "component Panel:",
            r#"        column position="static" role="tabpanel" id="panel" height=0:
          view height=0
component Panel:
  state word = "leaf"
  derive prefix = `${word}-`"#,
        )
        .replace("`leaf-${i}`", "`${prefix}${i}`");
    let captured = |s: &str| {
        s.replace("Panel()", r#"Panel(kind="leaf")"#)
            .replace(
                "component Panel:",
                "component Panel(kind: string):\n  state local = true",
            )
            .replace("`leaf-${i}`", "`${kind}-${i}`")
            .replace("`${word}-`", "`${kind}-`")
    };
    let framed = captured(source);
    let framed_tabs = captured(&tabbed);
    let wrapped = |s: &str| {
        s.replace(r#"Panel(kind="leaf")"#, "Outer()")
            .replacen("Outer()", "Outer():\n          view height=1", 1)
            .replace(
                "component Panel(kind: string):",
                r#"component Outer:
  slot
  view:
    column:
      children
      Panel(kind="leaf")
      if false:
        Panel(kind="other")
component Panel(kind: string):"#,
            )
    };
    let nested = wrapped(&framed);
    let nested_tabs = wrapped(&framed_tabs);
    for (source, panels, props) in [
        (source, 0, 0),
        (tabbed.as_str(), 1, 0),
        (framed.as_str(), 0, 1),
        (framed_tabs.as_str(), 1, 1),
        (nested.as_str(), 0, 1),
        (nested_tabs.as_str(), 1, 1),
    ] {
        // A second child prevents the inner region from owning the whole row.
        let seed = source.replace("      for i in", "      view height=0\n      for i in");
        for (source, independent) in [(source, true), (seed.as_str(), false)] {
            for size in [8, 64] {
                let contract = source.replace("range(8)", &format!("range({size})"));
                let plan =
                    contract::compile_at_tier(&contract, contract::ComponentTier::Frames).unwrap();
                assert_eq!(crate::tab_panels(&plan), panels);
                let panel = plan
                    .component_uses
                    .iter()
                    .find(|u| plan.str(plan.component_def(u.def).name) == "Panel")
                    .unwrap()
                    .def;
                if source.contains("component Outer:") {
                    assert!(plan
                        .component_use_frames
                        .iter()
                        .any(|f| f.slot_arm.is_some()));
                }
                assert_eq!(plan.component_def(panel).props.len, props);
                if props > 0 {
                    assert!(plan.def_frame(panel).is_some());
                }
                let mut live = boot_components(&plan);
                let leaf = live.target("leaf-2").unwrap();
                let other = live.target(&format!("leaf-{}", size - 1)).unwrap();
                let label = live.reader().child_order(leaf).get(0).unwrap();
                let unchanged = live.reader().child_order(other).get(0).unwrap();
                let before = live.state.as_ref().unwrap().evaluations;
                live.dispatch(leaf, EventKind::Press, None).unwrap();
                assert_eq!(live.reader().get(label).unwrap().text, "1");
                assert_eq!(live.reader().get(unchanged).unwrap().text, "0");
                let rendered = live.state.as_ref().unwrap().evaluations - before;
                assert_eq!(
                    rendered == 2,
                    independent,
                    "{size} leaves, {panels} panels, {rendered} nodes rendered"
                );
            }
        }
    }
}

#[test]
fn a_dormant_fill_allocates_no_frames_in_a_sibling_loop() {
    let source = r#"component App:
  state count = 1
  state show = false
  action grow:
    count = 64
  action reveal:
    show = true
  view:
    column:
      for i in range(count) key=i:
        text `row-${i}` testId=`row-${i}`
      if show:
        for word in ["caller"] key=word:
          if word.length > 0:
            Wrapper():
              text word testId="fill"
            Wrapper()
component Wrapper:
  slot
  view:
    view:
      children
"#;
    let work = |source: &str, reveal| {
        let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
        assert_eq!(plan.component_uses.len(), 2);
        assert_eq!(crate::tab_panels(&plan) != 0, source.contains("tabpanel"));
        assert_eq!(
            plan.component_use_frames
                .iter()
                .any(|f| f.slot_arm.is_some()),
            reveal
        );
        let mut live = boot_components(&plan);
        let n = super::work_tests::allocations(|| {
            live.action(ActionsId(0), &[]).unwrap();
        });
        assert!(live.target("row-63").is_some());
        assert!(live.target("fill").is_none());
        if reveal {
            live.action(ActionsId(1), &[]).unwrap();
            let fill = live.target("fill").unwrap();
            assert_eq!(live.reader().get(fill).unwrap().text, "caller");
        }
        n
    };
    let tabbed = source
        .replace(
            "    column:",
            r#"    column navigationKey="none" navigationBack="back" position="relative":"#,
        )
        .replace(
            "      if show:",
            "      column position=\"static\" role=\"tabpanel\" id=\"panel\" height=0:\n        view height=0\n      if show:",
        );
    for source in [source, tabbed.as_str()] {
        let bare = source.replace(
            "Wrapper():\n              text word testId=\"fill\"",
            "Wrapper()",
        );
        assert_eq!(work(source, true), work(&bare, false));
    }
}

#[test]
fn press_supplies_the_mouse_record_after_resolving_the_component_action() {
    let source = r#"component App:
  state chosen = "no"
  action pick(id: string, e: MouseEvent):
    chosen = id + (e.metaKey ? "M" : "") + (e.shiftKey ? "S" : "") + (e.ctrlKey ? "C" : "") + (e.altKey ? "A" : "") + e.clientX.toString() + "/" + e.clientY.toString()
  action plain(id: string):
    chosen = id
  view:
    column:
      Choice(id="one", choose=pick)
      Choice(id="two", choose=plain)
      text chosen
component Choice(id: string, choose: action):
  view:
    button "Pick" press=choose(id) testId=id
"#;
    for tier in [
        contract::ComponentTier::Inline,
        contract::ComponentTier::Frames,
    ] {
        let plan = contract::compile_at_tier(source, tier).unwrap();
        let mut live = boot_components(&plan);
        let one = live.target("one").unwrap();
        let two = live.target("two").unwrap();
        let record = Value::record(vec![
            Value::Bool(true),
            Value::Bool(false),
            Value::Bool(false),
            Value::Bool(true),
            Value::Number(17.5),
            Value::Number(9.),
        ]);
        live.dispatch(one, EventKind::Press, Some(record.clone()))
            .unwrap();
        assert_eq!(
            live.slot_by_name("chosen"),
            Some(&Value::str("oneMS17.5/9"))
        );
        live.dispatch(two, EventKind::Press, Some(record)).unwrap();
        assert_eq!(live.slot_by_name("chosen"), Some(&Value::str("two")));
        live.dispatch(one, EventKind::Press, None).unwrap();
        assert_eq!(live.slot_by_name("chosen"), Some(&Value::str("one0/0")));
    }
}

#[test]
fn an_unnamed_list_keeps_static_names_in_document_order() {
    let names = |s: &Session| {
        let mut names = Vec::new();
        s.for_each_test_identifier(|slot, name| {
            assert_eq!(s.target(name), Some(slot));
            names.push(name.to_owned());
        });
        names
    };
    let p = contract::compile(
        r#"component App
  view
    column
      text "before" testId="leading"
      list listStyle="none" virtualized=true estimated-item-height=36 height=160 width=120 testId="items"
        for i in range(500) key=i
          text `Item ${i}` height=36
      text "after" testId="trailing"
"#,
    )
    .unwrap();
    let mut s = crate::boot(&p, 1, Constraints::new(120 * 64, 300 * 64)).unwrap();
    let id = s.target("items").unwrap();
    s.report_window(id, 0.).unwrap();
    s.report_window(id, 300.).unwrap();
    assert_eq!(s.unnamed_windows().unwrap().total_count(id), Some(500));
    assert_eq!(names(&s), ["leading", "items", "trailing"]);
}

#[test]
fn sibling_windows_keep_their_identifiers_and_skip_unnamed_children() {
    let source = r#"component App
  view
    row
      list listStyle="none" virtualized=true estimated-item-height=36 height=160 width=120 testId="first"
        for i in range(500) key=i
          text `Item ${i}` height=36
      text "middle" testId="middle"
      list listStyle="none" virtualized=true estimated-item-height=36 height=160 width=120 testId="last"
        for i in range(500) key=i
          text `Entry ${i}` height=36
"#;
    let plan = contract::compile(source).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(500 * 64, 300 * 64)).unwrap();
    let first = s.target("first").unwrap();
    let last = s.target("last").unwrap();
    for y in [0., 350., 0.] {
        s.report_window(first, y).unwrap();
        let skip = s.unnamed_windows().unwrap();
        let mut seen = Vec::new();
        let visits = core::cell::Cell::new(0);
        let omit = |id| {
            visits.set(visits.get() + 1);
            skip.total_count(id).is_some()
        };
        let parent = s.position().unwrap().parent;
        for (id, name, _) in exact_core::keyed::text::named_except(s.core(), parent, omit) {
            seen.push((id, name.to_owned()));
        }
        assert_eq!(visits.get(), 4);
        assert_eq!(
            seen,
            [
                (first, "first".into()),
                (s.target("middle").unwrap(), "middle".into()),
                (last, "last".into())
            ]
        );
        let mut reported = Vec::new();
        s.for_each_test_identifier(|id, name| reported.push((id, name.to_owned())));
        assert_eq!(reported, seen);
    }
}

#[test]
fn nested_identifiers_follow_the_mounted_rows() {
    let plan = contract::compile(r#"component App
  view
    list listStyle="none" virtualized=true estimated-item-height=36 height=160 width=120 testId="list"
      for i in range(500) key=i
        row height=36
          text `Item ${i}` testId=`row-${i}`
"#).unwrap();
    let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 160 * 64)).unwrap();
    let list = s.target("list").unwrap();
    for y in [0., 9000., 0.] {
        s.report_window(list, y).unwrap();
        assert!(s.unnamed_windows().is_none());
        let mut names = Vec::new();
        s.for_each_test_identifier(|id, name| {
            assert_eq!(Some(id), s.target(name));
            names.push(name.to_owned());
        });
        assert_eq!(names.contains(&"row-0".into()), y == 0.);
        assert_eq!(names.contains(&"row-250".into()), y == 9000.);
    }
}

#[test]
fn draining_named_commands_preserves_both_subsequences() {
    let plan =
        contract::compile("component App\n  state label = \"hello\"\n  view\n    text label\n")
            .unwrap();
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    let command = |name: &str, arg| (name.to_owned(), vec![Value::Number(arg)]);
    s.restore_commands(vec![
        command("open", 0.),
        command("one", 1.),
        command("open", 2.),
        command("two", 3.),
    ]);
    assert!(s.drain_named_commands("unknown").is_empty());
    assert_eq!(
        s.drain_named_commands("open"),
        [vec![Value::Number(0.)], vec![Value::Number(2.)]]
    );
    assert_eq!(s.drain_commands(), [command("one", 1.), command("two", 3.)]);
}

#[cfg(debug_assertions)]
#[test]
fn publishing_a_scalar_width_does_not_read_the_keyed_row() {
    use exact_core::{scene_delta::Operand, style_ir::StylePropId};

    let source = r#"component App:
  view:
    column:
      for k in [1] key=k:
        Meter()
component Meter:
  view:
    row width=10 testId="bar"
"#;
    let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
    let mut s = boot_components(&plan);
    let parent = s.reader().node_at(0).unwrap().id;
    let bar = s.target("bar").unwrap();
    let width = Field::Style(StylePropId::WIDTH, true);
    let value = Some(Operand::Number(12.));
    s.core
        .turn(|turn| {
            let before = turn.collection(parent).unwrap().row_reads();
            width.publish(turn, &mut s.mounted.names, bar, value, &[])?;
            assert_eq!(turn.collection(parent).unwrap().row_reads(), before);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_curried_event_argument_uses_the_selected_body() {
    let plan = contract::compile_at_tier(
        r#"component App:
  state chosen = 0
  action pick(id: number):
    chosen = id
  view:
    column:
      Choice(id="one", choose=pick(41))
      Choice(id="two", choose=pick(44))
      text chosen.toString()
component Choice(id: string, choose: action()):
  view:
    button "Pick" press=choose testId=id
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(
        plan.component_use_action(exact_plan::ComponentUseActionsId(0))
            .curried
            .len,
        1
    );
    let mut links = crate::DYNAMIC;
    links.property_mask |= crate::COMPONENTS;
    links.body.lower = |wire| {
        let mut steps = exact_core_eval::lower(wire)?;
        if let [load, _] = steps.as_mut_slice() {
            if load.operand == 41f64.to_bits() {
                load.operand = 73f64.to_bits();
            }
        }
        Ok(steps)
    };
    let mut live = crate::boot_selected(&plan, 1, Default::default(), "/", 0., links).unwrap();
    live.dispatch(live.target("one").unwrap(), EventKind::Press, None)
        .unwrap();
    assert_eq!(live.slot_by_name("chosen"), Some(&Value::Number(73.)));
}
