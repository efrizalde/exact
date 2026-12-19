use exact_core_link::{admit, boot};
use exact_plan::{ActionsId, Plan};
const EACH: &str = include_str!("fixtures/each.contract");
const WHEN: &str = include_str!("fixtures/when.contract");

fn visible(s: &exact_core_plan::Session) -> Vec<String> {
    let scene = s.reader();
    let parent = scene.node_at(0).unwrap().id;
    let order = scene.child_order(parent);
    (0..order.len())
        .map(|i| {
            scene
                .get(order.get(i).unwrap())
                .unwrap()
                .text
                .try_string()
                .unwrap()
        })
        .collect()
}
fn compile(source: &str) -> Plan {
    let p = contract::compile(source).unwrap();
    let p = Plan::decode(&p.encode()).unwrap();
    let missing = admit(&p).unwrap().missing;
    assert!(
        missing.is_empty(),
        "{missing:?}, regions {:?}, nodes {:?}, bindings {:?}",
        p.regions,
        p.nodes.iter().collect::<Vec<_>>(),
        p.bindings.iter().collect::<Vec<_>>()
    );
    p
}

#[test]
fn prefix_row_background_requires_a_closed_choice_and_selected_guard() {
    use exact_core_link::DYNAMIC;
    use exact_core_plan::{guard_calls, paint, Links, StyleColumn, StyleUnit, GUARD_CALLS};

    const CLOSED: Links = Links {
        styles: Some(&StyleUnit {
            paint: Some(&const { paint::bound_with::<GUARD_CALLS>() }),
            ..*DYNAMIC.styles.unwrap()
        }),
        ..DYNAMIC
    };
    let source = include_str!("fixtures/prefix-rows.contract");
    let missing = |p: &Plan| {
        CLOSED
            .in_column(StyleColumn::Web)
            .admit_linked::<true, { CLOSED.selection() }>(p)
            .unwrap()
            .missing
    };
    let plan = compile(source);
    assert_eq!(missing(&plan), Default::default());
    assert_eq!(guard_calls(&plan), GUARD_CALLS);
    for seed in [
        source.replace("startsWith", "endsWith"),
        source.replace(r#""light-dark(#fff, #222)""#, "code"),
    ] {
        let plan = compile(&seed);
        assert_eq!(guard_calls(&plan), 0);
        let refused = missing(&plan);
        for key in ["style-binding.computed", "regions.style-binding.computed"] {
            assert_eq!(refused.get(key), Some(&1), "{refused:?}");
        }
    }
}

#[test]
fn each_keeps_handles_and_disambiguates_repeated_keys() {
    let p = compile(EACH);
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    let old = s.reader();
    let order = old.child_order(old.node_at(0).unwrap().id);
    assert_eq!(visible(&s), ["a", "b", "c"]);
    s.action(ActionsId(0), &[]).unwrap();
    let next = s.reader();
    let children = next.child_order(next.node_at(0).unwrap().id);
    assert_eq!(visible(&s), ["c", "a", "new"]);
    assert_eq!(children.get(0), order.get(2));
    assert_eq!(children.get(1), order.get(0));
    let cold = compile(&EACH.replace(
        "state rows = [\"a\", \"b\", \"c\"]",
        "state rows = [\"c\", \"a\", \"new\"]",
    ));
    assert_eq!(
        visible(&s),
        visible(
            &boot(
                &cold,
                2,
                Default::default(),
                exact_core_plan::StyleColumn::Web
            )
            .unwrap()
        )
    );
    s.action(ActionsId(1), &[]).unwrap();
    let repeated = s.reader().child_order(next.node_at(0).unwrap().id);
    assert_eq!(visible(&s), ["a", "a"]);
    assert_eq!(repeated.get(0), order.get(0));
    assert_ne!(repeated.get(0), repeated.get(1));
}

#[test]
fn zero_list_padding_checks_every_eager_alternative() {
    let source = |attrs: &str| {
        format!(
            r#"component App:
  state on = true
  view:
    row:
      list listStyle="none" width=120 height=48 {attrs}:
        for i in range(4) key=i:
          view height=24
"#
        )
    };
    for attrs in [
        r#"padding-left="1%""#,
        r#"padding-left="calc(-1% + 2px)""#,
        r#"padding-right=(on ? "0%" : "1%")"#,
        "padding-left=(on ? 0 : 4) + 1",
        r#"virtualized=true padding-left="0%""#,
        r#"flex-basis="10%""#,
        r#"border-top-left-radius="10%""#,
    ] {
        let plan = contract::compile(&source(attrs)).unwrap();
        let gaps = admit(&Plan::decode(&plan.encode()).unwrap())
            .unwrap()
            .missing;
        assert_eq!(
            gaps.get("list.percentage-box"),
            Some(&1),
            "{attrs}: {gaps:?}"
        );
    }
    let plan = compile(&source(
        r#"padding-left=(on ? "0%" : "4px") padding-right="0%""#,
    ));
    exact_core_link::emit(&plan).unwrap();
}

#[test]
fn scroll_contains_the_retained_keyed_rows() {
    let p = compile(&EACH.replace("    view\n", "    scroll height=100\n"));
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    let root = s.reader().node_at(0).unwrap().id;
    let first = s.reader().child_order(root).get(0);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(visible(&s), ["c", "a", "new"]);
    assert_eq!(s.reader().child_order(root).get(1), first);
}

#[test]
fn eager_keyed_width_requires_a_positive_minimum_on_the_row_itself() {
    let source = r#"component App:
  state wide = true
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=120 height=24
"#;
    let missing = |source: &str| {
        let plan = contract::compile(source).unwrap();
        admit(&Plan::decode(&plan.encode()).unwrap())
            .unwrap()
            .missing
    };
    let minimum = "min-width=120";
    let reject = |candidate: &str| {
        let gaps = missing(candidate);
        assert_eq!(
            gaps.get("list.eager-cross-size"),
            Some(&1),
            "{candidate}: {gaps:?}"
        );
    };
    for replacement in [
        "",
        "min-width=0",
        "min-width=0.01",
        "width=120 max-width=0",
        "min-width=(wide ? 120 : 0)",
        r#"min-width=120 display="none""#,
        r#"min-width=120 position="absolute""#,
        "min-width=120 margin-left=-120",
        "min-width=120 margin-right=-120",
        r#"min-width=120 translate="-120px 0""#,
        "min-width=120 scale=0",
    ] {
        reject(&source.replace(minimum, replacement));
    }
    reject(&source.replace("height=40", r#"height=40 display="flex""#));
    for replacement in [
        "view:\n            view min-width=120 height=24",
        "view min-width=120 height=24\n          view height=24",
        "view min-width=120 height=24\n        view height=24",
        "view min-width=120 height=24\n          if wide:\n            view height=24",
    ] {
        reject(&source.replace("view min-width=120 height=24", replacement));
    }
    for width in ["120", r#""0.015625px""#, "(wide ? 120 : 80)"] {
        let gaps = missing(&source.replace(minimum, &format!("min-width={width}")));
        assert!(gaps.is_empty(), "{width}: {gaps:?}");
    }
}

#[test]
fn eager_keyed_width_checks_css_and_grid_bounds_on_every_write() {
    let source = r#"component App:
  state minimum = "120px"
  action change:
    minimum = "80px"
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=minimum height=24
      button "Change" press=change
"#;
    compile(source);
    for value in ["1.px", "0.01px", "33554431.984375px", "33554432px"] {
        let candidate = contract::compile(&source.replace("80px", value)).unwrap();
        let gaps = admit(&Plan::decode(&candidate.encode()).unwrap())
            .unwrap()
            .missing;
        assert_eq!(
            gaps.get("list.eager-cross-size"),
            Some(&1),
            "{value}: {gaps:?}"
        );
    }
}

#[test]
fn eager_keyed_width_requires_local_minimum_values() {
    for value in ["saved", "minimum"] {
        let mut plan = contract::compile(&format!(
            r#"component App:
  state saved = "120px"
  derive minimum = saved
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width={value} height=24
"#,
        ))
        .unwrap();
        plan.slots[0].persist = true;
        let wire = Plan::decode(&plan.encode()).unwrap();
        let gaps = admit(&wire).unwrap().missing;
        assert_eq!(
            gaps.get("list.eager-cross-size"),
            Some(&1),
            "{value}: {gaps:?}"
        );
    }
}

#[test]
fn eager_keyed_width_checks_the_scope_of_each_guard_slot() {
    let mut plan = compile(
        r#"component App:
  state wide = true
  view:
    view:
      if true:
        row:
          list listStyle="none" height=40:
            for i in range(3) key=i:
              view min-width=(wide ? 120 : 80) height=24:
                if true:
                  text "child"
"#,
    );
    let row = plan
        .regions
        .iter()
        .find(|r| r.kind == exact_plan::RegionKind::Each)
        .unwrap();
    let enclosing = row.arm.unwrap();
    let arm = row.arms.iter().next().unwrap();
    let child = plan
        .regions
        .iter()
        .find(|r| r.arm == Some(arm))
        .unwrap()
        .arms
        .iter()
        .next()
        .unwrap();
    for owner in [enclosing, arm, child] {
        plan.slots[0].owner = Some(owner);
        let wire = Plan::decode(&plan.encode()).unwrap();
        let gaps = admit(&wire).unwrap().missing;
        let session = boot(
            &wire,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Web,
        );
        if owner == child {
            assert_eq!(gaps.get("list.eager-cross-size"), Some(&1), "{gaps:?}");
            assert!(session.err().unwrap().contains("list.eager-cross-size"));
        } else {
            assert!(gaps.is_empty(), "{gaps:?}");
            session.unwrap();
        }
    }
}

#[test]
fn eager_keyed_width_needs_an_initialized_guard_at_mount() {
    use exact_plan::Opcode;
    let mut plan = compile(
        r#"component App:
  state wide = true
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=(wide ? 120 : 80) height=24
"#,
    );
    let reject = |p: &Plan| {
        let wire = Plan::decode(&p.encode()).unwrap();
        let gaps = admit(&wire).unwrap().missing;
        assert_eq!(gaps.get("list.eager-cross-size"), Some(&1), "{gaps:?}");
    };
    plan.slots[0].late = true;
    reject(&plan);
    plan.slots[0].late = false;
    let minimum = plan
        .bindings
        .iter()
        .position(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_schema::StyleId::MinWidth as u16
        })
        .unwrap();
    plan.bindings.to_mut()[minimum].written = false;
    reject(&plan);
    plan.bindings.to_mut()[minimum].written = true;
    let expr = plan.bindings.get(minimum).unwrap().expr;
    assert_eq!(plan.code(expr)[0], Opcode::LoadSlot as u8);
    let start = expr.offset as usize;
    for (op, depth) in [
        (Opcode::LoadParam, 0),
        (Opcode::LoadBound, 0),
        (Opcode::LoadItem, 1),
        (Opcode::LoadIndex, 1),
        (Opcode::LoadLocal, 0),
    ] {
        plan.code.to_mut()[start..start + 5].copy_from_slice(&[
            op as u8,
            depth,
            0,
            Opcode::Not as u8,
            Opcode::Not as u8,
        ]);
        reject(&plan);
    }
}

#[test]
fn eager_keyed_width_reads_the_matching_enclosing_frame() {
    let source = r#"component App:
  state limit = some(1)
  view:
    column:
      for group in [1] key=group:
        match limit:
          some(n):
            row:
              list listStyle="none" height=40:
                for item, index in range(3) key=item:
                  view min-width=(item > 0 ? 120 : 80) height=24
          none:
            text "Empty"
"#;
    for read in ["item", "index", "group", "n"] {
        let plan = compile(&source.replace("item >", &format!("{read} >")));
        boot(
            &plan,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
    }
}

#[test]
fn eager_keyed_width_accepts_the_same_positive_minimum_in_both_arms() {
    let plan = compile(
        r#"component App:
  state wide = true
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=(wide ? 120 : 120) height=24
"#,
    );
    boot(
        &plan,
        1,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
}

#[test]
fn eager_keyed_width_excludes_a_slot_written_by_route_guards() {
    let mut plan = compile(
        r#"routes nav:
  home "/" Home:
    when allowed else redirect other
  other "/other" Other
  notfound NotFound

component App:
  state allowed = true
  state minimum = "120px"
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=minimum height=24
      outlet

component Home:
  view:
    text "Home"
component Other:
  view:
    text "Other"
component NotFound:
  view:
    text "Missing"
"#,
    );
    let slot = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name).ends_with("minimum"))
        .unwrap();
    plan.route_guards[0].hold_slot = Some(exact_plan::SlotsId(slot as u32));
    let wire = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(
        admit(&wire).unwrap().missing.get("list.eager-cross-size"),
        Some(&1)
    );
}

#[test]
fn eager_keyed_width_needs_ordinary_block_placement() {
    for site in ["list", "view"] {
        let source = r#"component App:
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=120 height=24
"#;
        let mut plan = compile(&source.replace(
            &format!("{site} "),
            &format!("{site} testId=\"placeholder\" "),
        ));
        let index = plan
            .bindings
            .iter()
            .position(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_schema::PropId::TestId as u16
            })
            .unwrap();
        for prop in [
            exact_schema::PropId::NavigationSplit,
            exact_schema::PropId::NavigationKey,
            exact_schema::PropId::SemanticTag,
            exact_schema::PropId::Popover,
        ] {
            plan.bindings.to_mut()[index].id = prop as u16;
            let wire = Plan::decode(&plan.encode()).unwrap();
            let gaps = admit(&wire).unwrap().missing;
            assert_eq!(
                gaps.get("list.eager-cross-size"),
                Some(&1),
                "{site}: {gaps:?}"
            );
        }
    }
}

#[test]
fn eager_keyed_width_refuses_independent_translation_channels() {
    use exact_plan::BindingKind;
    use exact_schema::{PropId, StyleId};

    let mut plan = compile(
        r#"component App:
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view min-width=120 height=24 testId="-100% 0 12px"
"#,
    );
    // A wire plan can carry either component without the combined translate binding.
    let index = plan
        .bindings
        .iter()
        .position(|b| b.kind == BindingKind::Prop && b.id == PropId::TestId as u16)
        .unwrap();
    for style in [StyleId::TranslateZ, StyleId::TranslatePercent] {
        let b = &mut plan.bindings.to_mut()[index];
        b.kind = BindingKind::Style;
        b.id = style as u16;
        let wire = Plan::decode(&plan.encode()).unwrap();
        let gaps = admit(&wire).unwrap().missing;
        assert_eq!(
            gaps.get("list.eager-cross-size"),
            Some(&1),
            "{style:?}: {gaps:?}"
        );
    }
}

#[test]
fn eager_keyed_width_excludes_theme_overrides() {
    for (name, value) in [("120px", "0px"), ("block", "none"), ("static", "absolute")] {
        let plan = compile(
            r#"component App:
  view:
    row:
      list listStyle="none" height=40:
        for i in range(3) key=i:
          view display="block" position="static" min-width="120px" height=24
"#,
        );
        let mut themed = exact_plan::builder::PlanBuilder::from_plan(plan);
        themed.theme_token(name, "", value, 1, &[]);
        let gaps = admit(&themed.finish().unwrap()).unwrap().missing;
        assert_eq!(
            gaps.get("list.eager-cross-size"),
            Some(&1),
            "{name}: {gaps:?}"
        );
    }
}

#[test]
fn virtualized_list_distinguishes_a_sibling_of_the_loop_from_a_second_row_root() {
    let mut window = compile(
        r#"component App:
  view:
    list virtualized=true height=40 width=120:
      for i in range(3) key=i:
        view height=24:
          view height=12
"#,
    );
    // Move the inner view in the wire plan. The compiler rejects both source forms.
    let port = window.regions.iter().next().unwrap().parent;
    window.nodes.to_mut().last_mut().unwrap().parent = None;
    assert!(admit(&window)
        .unwrap()
        .missing
        .contains_key("list.row-root"));
    let child = window.nodes.to_mut().last_mut().unwrap();
    child.parent = port;
    child.arm = None;
    assert!(admit(&window)
        .unwrap()
        .missing
        .contains_key("list.window-content"));
}

#[test]
fn eager_keyed_width_excludes_component_siblings() {
    // The compiler inlines direct list children. Exercise a wire plan with separate uses.
    let source = r#"component App:
  view:
    row:
      view height=40:
        for i in range(3) key=i:
          view min-width=120 height=24
          Extra(n=i)
          Extra(n=i)

component Extra(n: number):
  view:
    text `item ${n}`
"#;
    let mut plan = contract::compile(source).unwrap();
    assert_eq!(plan.component_uses.len(), 2);
    let parent = plan
        .regions
        .iter()
        .find(|r| r.kind == exact_plan::RegionKind::Each)
        .unwrap()
        .parent
        .unwrap();
    plan.nodes.to_mut()[parent.0 as usize].node_type = exact_schema::NodeType::List as u8;
    let plan = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(
        admit(&plan).unwrap().missing.get("list.eager-cross-size"),
        Some(&1)
    );
}

#[test]
fn eager_keyed_width_excludes_a_slot_outlet_beside_the_loop() {
    let mut plan = contract::compile_at_tier(
        r#"component App:
  view:
    column:
      Panel():
        text "First"
      Panel():
        text "Second"
component Panel:
  slot
  view:
    row:
      view height=40:
        for i in range(3) key=i:
          view min-width=120 height=24
        children
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    let port = plan.component_slots[0].parent.unwrap();
    assert!(plan
        .regions
        .iter()
        .any(|r| r.kind == exact_plan::RegionKind::Each && r.parent == Some(port)));
    plan.nodes.to_mut()[port.0 as usize].node_type = exact_schema::NodeType::List as u8;
    let wire = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(
        admit(&wire).unwrap().missing.get("list.eager-cross-size"),
        Some(&1)
    );
}

#[test]
fn virtual_list_padding_follows_the_presenter_with_shared_metrics() {
    use exact_core_plan::{AdmissionHost as Host, StyleColumn as Column};
    let source = include_str!("fixtures/window-padding.contract");
    for (style, vertical) in [
        (r#"padding-top="max(12px, env(safe-area-inset-top))""#, true),
        ("padding-bottom=16", true),
        ("padding-left=16", false),
        ("padding-right=16", false),
    ] {
        let plan =
            contract::compile(&source.replace(r#"padding-left="0%" padding-right="0%""#, style))
                .unwrap();
        for (host, column, supported) in [
            (Host::UIKit, Column::Web, vertical),
            (Host::AppKit, Column::Web, vertical),
            (Host::AppKit, Column::Ios, vertical),
            (Host::Portable, Column::Web, false),
            (Host::Portable, Column::Ios, vertical),
        ] {
            let result = exact_core_link::DYNAMIC
                .in_column(column)
                .admit_on(host, &plan, |_, _| {})
                .unwrap();
            assert_eq!(
                result.missing.get("list.window-insets").copied(),
                (!supported).then_some(1),
                "{style}, host {}, column {}, {:?}",
                host as u8,
                column as u8,
                result.missing
            );
            if supported {
                assert!(result.missing.is_empty(), "{:?}", result.missing);
            }
        }
    }
}

#[test]
fn window_padding_accepts_only_literal_zero_percent_on_horizontal_edges() {
    use exact_plan::BindingKind;
    use exact_schema::StyleId;

    let source = include_str!("fixtures/window-padding.contract");
    let mut plan = compile(source);
    exact_core_link::emit(&plan).unwrap();
    let gaps = |p: &Plan| admit(&Plan::decode(&p.encode()).unwrap()).unwrap().missing;

    let edges = r#"padding-left="0%" padding-right="0%""#;
    for seed in [
        r#"padding-left="1%""#,
        r#"padding-left="0%" padding-right="1%""#,
        r#"padding-right="1px""#,
        r#"padding-left=(rows.length > 0 ? "0%" : "1%")"#,
        "padding-left=rows.length",
        "padding-top=1",
    ] {
        let missing = gaps(&contract::compile(&source.replace(edges, seed)).unwrap());
        assert_eq!(
            missing.get("list.window-insets"),
            Some(&1),
            "{seed}: {missing:?}"
        );
    }
    // Contract rejects percentages on the main axis and gaps before admission.
    let left = plan
        .bindings
        .iter()
        .position(|b| b.kind == BindingKind::Style && b.id == StyleId::PaddingLeft as u16)
        .unwrap();
    for style in [
        StyleId::PaddingTop,
        StyleId::PaddingBottom,
        StyleId::RowGap,
        StyleId::ColumnGap,
    ] {
        plan.bindings.to_mut()[left].id = style as u16;
        assert_eq!(gaps(&plan).get("list.window-insets"), Some(&1), "{style:?}");
    }
    let row = source.replace(
        r#"display="block""#,
        r#"display="flex" flex-direction="row""#,
    );
    assert_eq!(
        gaps(&contract::compile(&row).unwrap()).get("list.percentage-box"),
        Some(&2)
    );
}

#[test]
fn when_publishes_just_the_selected_arm() {
    let p = compile(WHEN);
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    assert_eq!(visible(&s), ["hidden"]);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(visible(&s), ["shown"]);
    let cold = compile(&WHEN.replace("state visible = false", "state visible = true"));
    assert_eq!(
        visible(&s),
        visible(
            &boot(
                &cold,
                2,
                Default::default(),
                exact_core_plan::StyleColumn::Web
            )
            .unwrap()
        )
    );
}

#[test]
fn window_start_requires_a_literal_and_a_presenter_for_end() {
    use exact_core_plan::AdmissionHost as Host;
    use exact_plan::{BindingKind, BindingsRow};
    use exact_schema::PropId;

    fn prop(p: &mut Plan, id: PropId) -> &mut BindingsRow {
        p.bindings
            .to_mut()
            .iter_mut()
            .find(|b| b.kind == BindingKind::Prop && b.id == id as u16)
            .unwrap()
    }

    let source = include_str!("fixtures/window-start.contract");
    let start = r#"scroll-start="start""#;
    exact_core_link::emit(&compile(source)).unwrap();
    compile(&source.replace(start, r#"scroll-start="start" display="block""#));
    let horizontal = source.replace(
        "estimated-item-height=40",
        r#"display="flex" flex-direction="row""#,
    );
    let gaps = admit(&contract::compile(&horizontal).unwrap())
        .unwrap()
        .missing;
    assert_eq!(gaps.get("list.window-axis"), Some(&1), "{gaps:?}");
    assert!(!gaps.contains_key("list.window-policy"));
    let refused = |plan: &Plan| {
        let missing = admit(&Plan::decode(&plan.encode()).unwrap())
            .unwrap()
            .missing;
        assert_eq!(missing.get("list.window-policy"), Some(&1), "{missing:?}");
    };
    let end = contract::compile(&source.replace(start, r#"scroll-start="end""#)).unwrap();
    let places = matches!(Host::CURRENT, Host::UIKit | Host::AndroidHybrid);
    assert_eq!(exact_core_link::emit(&end).is_ok(), places);
    assert_eq!(
        exact_core_link::emit_module_development(&end, false, false).is_ok(),
        places
    );
    if !places {
        refused(&end);
    }
    for option in [
        r#"scroll-start="start" scroll-restoration="manual""#,
        r#"scroll-start="start" keep-mounted=[79]"#,
    ] {
        refused(&contract::compile(&source.replace(start, option)).unwrap());
    }

    // Contract checks the start keyword and estimate axis before producing a plan.
    for value in [r#""block""#, r#"(rows.length > 0 ? "start" : "end")"#] {
        let mut p =
            contract::compile(&source.replace(r#"testId="list""#, &format!("testId={value}")))
                .unwrap();
        prop(&mut p, PropId::ScrollStart).expr = prop(&mut p, PropId::TestId).expr;
        refused(&p);
    }
    let mut p = contract::compile(source).unwrap();
    prop(&mut p, PropId::EstimatedItemHeight).id = PropId::EstimatedItemWidth as u16;
    refused(&p);
}

#[test]
fn zero_list_radius_requires_every_eager_choice_to_be_exact() {
    let source = |attrs: &str| {
        format!(
            r#"component App:
  state on = true
  view:
    list listStyle="none" height=48 {attrs}:
      for i in range(4) key=i:
        view height=24
"#
        )
    };
    for attrs in [
        r#"border-top-left-radius="1%""#,
        r#"border-bottom-right-radius=(on ? "0%" : "1%")"#,
        r#"border-top-left-radius=(on ? "0%" : "1em")"#,
        "border-top-right-radius=(on ? 0 : 4) + 1",
        r#"virtualized=true border-bottom-left-radius="0%""#,
    ] {
        let plan = contract::compile(&source(attrs)).unwrap();
        let gaps = admit(&Plan::decode(&plan.encode()).unwrap())
            .unwrap()
            .missing;
        assert_eq!(
            gaps.get("list.percentage-box"),
            Some(&1),
            "{attrs}: {gaps:?}"
        );
    }
    let plan = compile(&source(
        r#"border-top-left-radius="0%" border-bottom-right-radius=(on ? "8px" : "0%")"#,
    ));
    exact_core_link::emit(&plan).unwrap();
}

#[test]
fn nested_keyed_arms_share_the_parent_in_document_order() {
    let source = include_str!("fixtures/nested.contract");
    let p = compile(source);
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    assert_eq!(
        visible(&s),
        ["start", "a", "a", "detail", "b", "b", "detail", "shown", "end"]
    );
    let old = s.reader();
    let parent = old.node_at(0).unwrap().id;
    let before = old.child_order(parent);
    s.action(ActionsId(0), &[]).unwrap();
    let after = s.reader().child_order(parent);
    assert_eq!(
        visible(&s),
        ["start", "b", "b", "detail", "a", "a", "detail", "shown", "end"]
    );
    for (new, old) in [
        (0, 0),
        (1, 4),
        (2, 5),
        (3, 6),
        (4, 1),
        (5, 2),
        (6, 3),
        (7, 7),
        (8, 8),
    ] {
        assert_eq!(after.get(new), before.get(old));
    }
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(visible(&s), ["start", "b", "a", "end"]);
    let cold = compile(
        &source
            .replace("[\"a\", \"b\"]", "[\"b\", \"a\"]")
            .replace("visible = true", "visible = false"),
    );
    assert_eq!(
        visible(&s),
        visible(
            &boot(
                &cold,
                2,
                Default::default(),
                exact_core_plan::StyleColumn::Web
            )
            .unwrap()
        )
    );
}

#[test]
fn an_at_read_derive_uses_its_own_row_frame_after_reorder() {
    use exact_plan::{Code, DerivesRow, Opcode, TypeKind, TypesId};
    let mut p = compile(EACH);
    let row = p.nodes.iter().find(|n| n.arm.is_some()).unwrap();
    let binding = row
        .bindings
        .iter()
        .find(|b| p.code(p.binding(*b).expr)[0] == Opcode::LoadItem as u8)
        .unwrap();
    let expr = p.binding(binding).expr;
    let ty = TypesId(
        p.types
            .iter()
            .position(|r| r.kind == TypeKind::String)
            .unwrap() as u32,
    );
    p.derives.push(DerivesRow {
        name: p.slots[0].name,
        ty,
        body: expr,
        owner: row.arm,
        unsettled: true,
    });
    let read = Code {
        offset: p.code.len() as u32,
        len: 6,
    };
    p.code
        .to_mut()
        .extend([Opcode::LoadDerive as u8, 0, 0, 0, 0, Opcode::Return as u8]);
    p.bindings.to_mut()[binding.0 as usize].expr = read;
    let p = Plan::decode(&p.encode()).unwrap();
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    assert_eq!(visible(&s), ["a", "b", "c"]);
    assert!(s.derive(exact_plan::DerivesId(0)).is_none());
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(visible(&s), ["c", "a", "new"]);
    // A computed reader can invoke the same row twice in one expression.
    let mut computed = p.clone();
    let mut wire = vec![Opcode::LoadDerive as u8, 0, 0, 0, 0];
    wire.extend_from_within(..);
    wire.extend([Opcode::Concat as u8, Opcode::Return as u8]);
    computed.bindings.to_mut()[binding.0 as usize].expr = Code {
        offset: computed.code.len() as u32,
        len: wire.len() as u32,
    };
    computed.code.to_mut().extend(wire);
    let mut s = boot(
        &computed,
        2,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(visible(&s), ["aa", "bb", "cc"]);
    s.action(ActionsId(0), &[]).unwrap();
    assert_eq!(visible(&s), ["cc", "aa", "newnew"]);
    let mut bad = p.clone();
    bad.derives[0].owner = None;
    assert!(!admit(&bad).unwrap().missing.is_empty());
}

#[test]
fn derived_row_estimate_requires_a_positive_exact_literal() {
    let source = include_str!("fixtures/row-estimate.contract");
    for (pitch, maximum) in [("40", 3000.), ("40.015625", 3001.25), ("64", 4920.)] {
        let p = compile(&source.replace("pitch = 40", &format!("pitch = {pitch}")));
        exact_core_link::emit(&p).unwrap();
        let s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
        let list = s.virtualized_list_slots()[0];
        assert_eq!(s.window_position(list), Some((0., maximum)), "{pitch}");
    }

    let gaps = |p: &Plan| admit(&Plan::decode(&p.encode()).unwrap()).unwrap().missing;
    for (declaration, reason) in [
        ("state pitch = 40", "list.estimate"),
        ("derive pitch = rows.length / 2", "list.estimate"),
        ("derive base = 40\n  derive pitch = base", "list.estimate"),
        ("derive pitch = 0", "list.estimate"),
        ("derive pitch = -1", "list.estimate"),
        ("derive pitch = 40.01", "list.estimate-precision"),
        ("derive pitch = 33554432", "list.estimate-precision"),
    ] {
        let source = source.replace("derive pitch = 40", declaration);
        let p = contract::compile(&source).unwrap();
        let missing = gaps(&p);
        assert_eq!(missing.get(reason), Some(&1), "{declaration}: {missing:?}");
    }
    let mut p = contract::compile(source).unwrap();
    p.derives[0].unsettled = true;
    assert_eq!(gaps(&p).get("list.estimate"), Some(&1));
    p.derives[0].unsettled = false;
    p.derives[0].ty = p.slot(exact_plan::SlotsId(0)).ty;
    assert_eq!(gaps(&p).get("list.estimate"), Some(&1));
}

#[test]
fn other_window_options_still_require_literals() {
    use exact_core_plan::vocab::PropId;
    use exact_plan::BindingKind;

    let source = include_str!("fixtures/row-estimate.contract").replace(
        "virtualized=true",
        r#"virtualized=true initial-item-count=5 reach-margin="30px 10%" scrollFollowEnd=true"#,
    );
    let p = compile(&source);
    let prop =
        |b: &exact_plan::BindingsRow, id: PropId| b.kind == BindingKind::Prop && b.id == id as u16;
    let read = p
        .bindings
        .iter()
        .find(|b| prop(b, PropId::EstimatedItemHeight))
        .unwrap()
        .expr;
    for (id, reason) in [
        (PropId::InitialItemCount, "list.initial-count"),
        (PropId::ReachMargin, "list.reach-margin"),
        (PropId::ScrollFollowEnd, "list.follow-end"),
    ] {
        let mut bad = p.clone();
        let bindings = bad.bindings.to_mut();
        bindings.iter_mut().find(|b| prop(b, id)).unwrap().expr = read;
        let missing = admit(&bad).unwrap().missing;
        assert_eq!(missing.get(reason), Some(&1), "{reason}: {missing:?}");
    }
}

/// Rows share one evaluated string; the candidate's total is checked before
/// any row is materialized, at boot and in a turn, and a refused turn keeps
/// the published rows.
#[test]
fn rows_showing_one_large_string_are_bounded_together() {
    let big = "x".repeat(1 << 16);
    let source = format!(
        "component App\n  state big = \"{big}\"\n  state n = 10\n  action grow\n    n = 2000\n  view\n    view\n      for item in range(n) key=item\n        text big\n"
    );
    let p = compile(&source);
    let mut s = boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web).unwrap();
    assert_eq!(visible(&s).len(), 10);
    let refused = s.action(ActionsId(0), &[]).unwrap_err();
    assert!(
        format!("{refused:?}").contains("ValueTooLarge"),
        "{refused:?}"
    );
    assert_eq!(visible(&s).len(), 10);
    assert_eq!(
        s.slot(exact_plan::SlotsId(1)),
        Some(&exact_plan::Value::Number(10.))
    );
    let cold = compile(&source.replace("state n = 10", "state n = 2000"));
    let refused = boot(
        &cold,
        2,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .err()
    .unwrap();
    assert!(refused.contains("ValueTooLarge"), "{refused}");
}

#[test]
fn zero_row_insets_require_exact_values_on_every_eager_branch() {
    let source = r#"component App:
  state on = true
  view:
    list listStyle="none" width=101 height=40:
      for i in range(3) key=i:
        view height=24 padding-top="0%"
"#;
    let missing = |candidate: &str| {
        let plan = contract::compile(candidate).unwrap();
        admit(&Plan::decode(&plan.encode()).unwrap())
            .unwrap()
            .missing
    };
    for candidate in [
        source.replace(r#""0%""#, r#""1%""#),
        source.replace(r#""0%""#, r#"(on ? "0%" : "1%")"#),
        source.replace(r#""0%""#, r#""calc(1% + 2px)""#),
        source.replace(r#""0%""#, "(on ? 0 : 4) + 1"),
        source
            .replace("list listStyle", "list virtualized=true listStyle")
            .replace(r#""0%""#, r#"(on ? "0%" : "4px")"#),
    ] {
        let gaps = missing(&candidate);
        assert_eq!(
            gaps.get("list.row-percentage-inset"),
            Some(&1),
            "{candidate}: {gaps:?}"
        );
    }
    let plan = compile(&source.replace(r#""0%""#, r#"(on ? "0%" : "4px")"#));
    exact_core_link::emit(&plan).unwrap();
}

#[test]
fn window_row_padding_requires_literal_zero_percent() {
    let source = include_str!("fixtures/window-row-padding.contract");
    let plan = compile(source);
    exact_core_link::emit(&plan).unwrap();
    let mut eager = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    eager.property_mask &= !exact_core_plan::WINDOWS;
    let missing = eager.admit(&plan).unwrap().missing;
    assert_eq!(missing.get("list.window-unlinked"), Some(&1));

    let gap = |plan: &Plan| {
        let plan = Plan::decode(&plan.encode()).unwrap();
        let a = admit(&plan).unwrap();
        a.missing.get("list.row-percentage-inset").copied()
    };
    for candidate in [
        source.replace(r#"padding-top="0%""#, r#"padding-top="1%""#),
        source.replace(r#"padding-bottom="0%""#, r#"padding-bottom="0.5%""#),
        source.replace("padding-bottom", "margin-bottom"),
        source
            .replace("  view:", "  state inset = \"0%\"\n  view:")
            .replace(r#"padding-top="0%""#, "padding-top=inset"),
    ] {
        assert_eq!(
            gap(&contract::compile(&candidate).unwrap()),
            Some(1),
            "{candidate}"
        );
    }
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    builder.theme_token("0%", "", "1%", 1, &[]);
    assert_eq!(gap(&builder.finish().unwrap()), Some(2));
}

#[test]
fn a_nested_row_reads_a_derive_at_its_declared_depth() {
    use exact_plan::{Code, DerivesRow, Opcode, TypeKind, TypesId};
    let p = compile(
        r#"component App
  state rows = ["a", "b"]
  view
    view
      for outer in rows key=outer
        text outer
        for inner in ["x"] key=inner
          text inner
"#,
    );
    let mut p = p.clone();
    let mut rows = p
        .nodes
        .iter()
        .filter(|n| n.arm.is_some())
        .map(|n| {
            let binding = n
                .bindings
                .iter()
                .find(|id| p.code(p.binding(*id).expr)[0] == Opcode::LoadItem as u8)
                .unwrap();
            (n.arm.unwrap(), binding)
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(arm, _)| arm.0);
    let [(outer, original), (inner, target)] = rows[..] else {
        panic!("two authored bindings")
    };
    let ty = TypesId(
        p.types
            .iter()
            .position(|t| t.kind == TypeKind::String)
            .unwrap() as u32,
    );
    p.derives.push(DerivesRow {
        name: p.slots[0].name,
        ty,
        body: p.binding(original).expr,
        owner: Some(outer),
        unsettled: true,
    });
    p.bindings.to_mut()[target.0 as usize].expr = Code {
        offset: p.code.len() as u32,
        len: 6,
    };
    p.code
        .to_mut()
        .extend([Opcode::LoadDerive as u8, 0, 0, 0, 0, Opcode::Return as u8]);
    let render = |plan: &Plan| {
        visible(
            &boot(
                plan,
                13,
                Default::default(),
                exact_core_plan::StyleColumn::Web,
            )
            .unwrap(),
        )
    };
    assert_eq!(render(&p), ["a", "a", "b", "b"]);
    p.derives[0].owner = Some(inner);
    assert_eq!(
        render(&p),
        ["a", "x", "b", "x"],
        "the inner-owner seed must change the displayed text"
    );
}

#[test]
fn regions_under_separate_containers_keep_their_order_and_parent() {
    let source = r#"component App
  state rows = ["old"]
  action change
    rows = ["next","last"]
  view
    view
      text "before"
      view testId="left"
        for x in rows key=x
          text x
      text "middle"
      view testId="right"
        for x in rows key=x
          text x
      text "after"
"#;
    let p = compile(source);
    let mut s = boot(
        &p,
        17,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let left = s.target("left").unwrap();
    let right = s.target("right").unwrap();
    let children = |s: &exact_core_plan::Session, id| {
        let reader = s.reader();
        reader
            .texts(Some(id), |i| s.role(i).is_some_and(|r| r.0))
            .unwrap()
    };
    for id in [left, right] {
        assert_eq!(children(&s, id), ["old"]);
    }
    s.action(ActionsId(0), &[]).unwrap();
    for id in [left, right] {
        assert_eq!(children(&s, id), ["next", "last"]);
    }
    let whole = children(&s, s.reader().node_at(0).unwrap().id);
    assert_eq!(
        whole,
        ["before", "next", "last", "middle", "next", "last", "after"]
    );
    let cold = compile(&source.replace("rows = [\"old\"]", "rows = [\"next\",\"last\"]"));
    let rebuilt = boot(
        &cold,
        18,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(
        whole,
        children(&rebuilt, rebuilt.reader().node_at(0).unwrap().id)
    );
}

#[test]
fn each_with_index_updates_incrementally_on_reorder() {
    let source = r#"component App
  state rows = ["a", "b", "c", "d"]
  action reorder
    rows = ["c", "b", "a", "d"]
  action splice
    rows = ["x", "c", "a", "d"]
  view
    view
      for item, i in rows key=item
        text `${i}:${item}` testId="row"
"#;
    let p = compile(source);
    let mut s = boot(
        &p,
        19,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let parent = s.reader().node_at(0).unwrap().id;
    let handles = |s: &exact_core_plan::Session| -> Vec<_> {
        let r = s.reader();
        let order = r.child_order(parent);
        (0..order.len()).map(|i| order.get(i).unwrap()).collect()
    };
    let before = handles(&s);
    assert_eq!(visible(&s), ["0:a", "1:b", "2:c", "3:d"]);

    s.action(ActionsId(0), &[]).unwrap();
    let after = handles(&s);
    assert_eq!(visible(&s), ["0:c", "1:b", "2:a", "3:d"]);
    // Incremental reorder preserves every surviving row's handle in its new slot.
    assert_eq!(after[0], before[2]);
    assert_eq!(after[1], before[1]);
    assert_eq!(after[2], before[0]);
    assert_eq!(after[3], before[3]);

    // Insert + remove shifting indices also preserves surviving handles and matches cold boot.
    s.action(ActionsId(1), &[]).unwrap();
    let spliced = handles(&s);
    assert_eq!(visible(&s), ["0:x", "1:c", "2:a", "3:d"]);
    assert_ne!(spliced[0], before[0]);
    assert_eq!(spliced[1], before[2]);
    assert_eq!(spliced[2], before[0]);
    assert_eq!(spliced[3], before[3]);

    let cold = compile(&source.replace(
        "state rows = [\"a\", \"b\", \"c\", \"d\"]",
        "state rows = [\"x\", \"c\", \"a\", \"d\"]",
    ));
    let rebuilt = boot(
        &cold,
        20,
        Default::default(),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(visible(&s), visible(&rebuilt));
}

#[test]
fn full_height_cards_require_a_definite_strip_on_every_path() {
    let source = r#"component App:
  state alternate = false
  view:
    column:
      list display="flex" height="max(140px, 20cqh)" overflow-x="scroll" overflow-y="hidden":
        for i in range(3) key=i:
          view height="100%" flex-shrink=0:
            view height="100%" aspect-ratio=1.4
"#;
    for template in [
        source.to_owned(),
        source.replace("max(140px, 20cqh)", "140px"),
        source.replace("height=\"100%\"", "height=(alternate ? \"100%\" : 64)"),
    ] {
        let plan = compile(&template);
        exact_core_link::emit(&plan).unwrap();
    }
    for candidate in [
        source.replace("height=\"max(140px, 20cqh)\"", ""),
        source.replace(
            "height=\"max(140px, 20cqh)\"",
            "height=(alternate ? \"auto\" : 140)",
        ),
        source.replace(
            "display=\"flex\"",
            "display=\"flex\" flex-direction=\"column\"",
        ),
        source.replace(
            "display=\"flex\"",
            "display=\"flex\" flex-direction=(alternate ? \"row\" : \"column\")",
        ),
        source.replace("height=\"100%\" flex-shrink", "height=\"auto\" flex-shrink"),
        source.replace("100%", "33.33%"),
        source.replace("height=\"100%\"", "height=(alternate ? \"100%\" : \"50%\")"),
        source.replace("height=\"100%\"", "max-height=\"100%\""),
        source.replace("height=\"100%\"", "min-height=\"100%\""),
    ] {
        let plan = contract::compile(&candidate).unwrap();
        let gaps = admit(&plan).unwrap().missing;
        assert!(
            gaps.contains_key("list.row-percentage-height"),
            "{candidate}: {gaps:?}"
        );
    }
}

#[test]
fn fractional_percent_in_keyed_loop_beside_conditional_loop_updates_box_dimensions() {
    use exact_core::{layout_seam::Constraints, CoreFault, RefusalCause};
    use exact_core_plan::{ActionError, StyleColumn};
    use exact_plan::Value;

    let malformed = Err(ActionError::Core(exact_core::CoreVerdict::Refused(
        RefusalCause::Fault(CoreFault::MalformedStyle),
    )));
    let bounds = Constraints::new(400 * 64, 600 * 64);
    let source = r##"component App:
  state done = 0
  action setDone(n: number):
    done = n
  view:
    column width=300 padding=48 gap=12:
      button "Half" press=setDone(3) testId="half"
      button "Two thirds" press=setDone(4) testId="thirds"
      text `Done: ${done} of 6` testId="status"
      for k in [1, 2] key=k:
        row width=(k == 1 ? 2 : 1) height=4
      for id in [1] key=id:
        Meter(done=done)
component Meter:
  props:
    done: number
  view:
    row width=300 background-color="#CCCCCC":
      row width=`${done / 6 * 100}%` height=12 background-color="#0000FF" testId="bar"
"##;
    let plan = compile(source);
    let mut session = boot(&plan, 7, bounds, StyleColumn::Ios).unwrap();
    for (n, expected_px) in [(3., 150.), (4., 200.01), (5., 249.99)] {
        session.action(ActionsId(0), &[Value::Number(n)]).unwrap();
        let bar = session
            .reader()
            .get(session.target("bar").unwrap())
            .unwrap();
        let width = bar.layout.unwrap().rect.width as f64 / 64.;
        assert!((width - expected_px).abs() <= 1. / 64., "{n}: {width}");
    }
    for bad in [-1., 1e9] {
        assert_eq!(
            session.action(ActionsId(0), &[Value::Number(bad)]),
            malformed,
            "expected MalformedStyle for {bad:?}"
        );
    }
    for bad in [f64::NAN, f64::INFINITY] {
        assert!(
            matches!(
                session.action(ActionsId(0), &[Value::Number(bad)]),
                Err(ActionError::NonFiniteValue { .. })
            ),
            "expected NonFiniteValue for {bad:?}"
        );
    }
    let bad_str = "component App:\n  state raw = \"50%\"\n  action setRaw(s: string):\n    raw = s\n  view:\n    column width=300:\n      for k in [1, 2] key=k:\n        row width=(k == 1 ? 2 : 1) height=4\n      for id in [1] key=id:\n        row width=raw height=4\n";
    let mut bad_session = boot(&compile(bad_str), 7, bounds, StyleColumn::Ios).unwrap();
    for raw in ["-0.001%", "21474836.48%", "NaN%", "Infinity%", "-Infinity%"] {
        assert_eq!(
            bad_session.action(ActionsId(0), &[Value::str(raw)]),
            malformed,
            "expected MalformedStyle for {raw}"
        );
    }

    // Check every other box dimension family when an earlier keyed loop sets a
    // closed conditional value on the same property.
    for (prop, signed) in [
        ("height", false),
        ("min-width", false),
        ("max-width", false),
        ("min-height", false),
        ("max-height", false),
        ("flex-basis", false),
        ("padding-top", false),
        ("padding-left", false),
        ("margin-top", true),
        ("margin-left", true),
        ("top", true),
        ("right", true),
        ("bottom", true),
        ("left", true),
    ] {
        let contract = format!(
            "component App:\n  state n = 3\n  action setN(v: number):\n    n = v\n  view:\n    column width=300 height=300:\n      for k in [1, 2] key=k:\n        row {prop}=(k == 1 ? 2 : 1)\n      for id in [1] key=id:\n        row {prop}=`${{n / 6 * 100}}%`\n"
        );
        let plan = compile(&contract);
        let mut session = boot(&plan, 7, bounds, StyleColumn::Ios).unwrap();
        session.action(ActionsId(0), &[Value::Number(4.)]).unwrap();
        let neg = session.action(ActionsId(0), &[Value::Number(-4.)]);
        if signed {
            neg.unwrap();
        } else {
            assert_eq!(neg, malformed, "{prop}: negative percent must fail");
        }
    }

    // A closed conditional choice with a non-basis-point percentage still fails admission.
    let closed_bad = "component App:\n  state done = 3\n  action setDone(n: number):\n    done = n\n  view:\n    column width=300:\n      for k in [1, 2] key=k:\n        row width=(k == 1 ? \"33.333%\" : \"50%\") height=4\n      for id in [1] key=id:\n        row width=`${done / 6 * 100}%` height=4\n";
    let gaps = admit(&contract::compile(closed_bad).unwrap())
        .unwrap()
        .missing;
    assert!(
        gaps.contains_key("regions.style-binding.computed"),
        "{gaps:?}"
    );
}
