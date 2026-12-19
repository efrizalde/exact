use super::*;

#[test]
fn inspection_keeps_solver_caption_and_binding_refusals_in_wire_order() {
    let plan = contract::compile(
        r#"component App:
  state on = true
  state axis = "auto"
  view:
    view display="flex" direction="rtl":
      view display="grid" grid-template-columns="1fr"
      button -exact-press-haptic="selection":
        text "Save" text-align="start"
      view overflow-x=axis overflow-y="hidden"
      view direction=(on ? "rtl" : "ltr"):
        button "Next"
"#,
    )
    .unwrap();
    let links = Links {
        product: Some(&Product {
            flex: false,
            grid: false,
            buttons: true,
            bound_edges: &[],
        }),
        ..DYNAMIC
    };
    let mut sites = Vec::new();
    let report = links
        .admit_on(AdmissionHost::AppKit, &plan, |at, key| {
            sites.push((at, key.to_owned()));
        })
        .unwrap();
    use exact_plan::{BindingsId, NodesId};
    use AdmissionSite::{Binding, NodeBinding};
    assert_eq!(
        report.missing,
        [
            ("layout.button-text-direction", 2),
            ("layout.solver.flex", 1),
            ("layout.solver.grid", 1),
            ("style-binding.computed", 1),
            ("style-binding.control-inheritance", 1),
            ("value.style.press_haptic", 1),
        ]
        .into_iter()
        .map(|(key, n)| (key.to_owned(), n))
        .collect()
    );
    let mut expected: Vec<_> = [4, 5, 6, 15, 16, 17]
        .map(|i| (Binding(BindingsId(i)), "style-binding.implied".to_owned()))
        .into();
    expected.extend([
        (
            NodeBinding(NodesId(2), BindingsId(9)),
            "value.style.press_haptic".to_owned(),
        ),
        (
            NodeBinding(NodesId(4), BindingsId(12)),
            "style-binding.computed".to_owned(),
        ),
    ]);
    assert_eq!(sites, expected);
}

#[test]
fn deferred_overflow_reports_once_per_used_wire_binding_across_pages() {
    let mut plan = contract::compile(
        r#"component App:
  state axis = "auto"
  view:
    view overflow-x=axis
"#,
    )
    .unwrap();
    let row = plan.binding(exact_plan::BindingsId(0));
    let page = inspection::PAGE as u32;
    plan.bindings.to_mut().resize(inspection::PAGE + 1, row);
    let mut node = plan.node(exact_plan::NodesId(0));
    for i in [page, 0, page - 1, page] {
        node.bindings.start = i;
        plan.nodes.to_mut().push(node);
    }
    let mut sites = Vec::new();
    let links = Links {
        styles: None,
        ..DYNAMIC
    };
    let report = links
        .admit_with_binding_sites(&plan, |id, key| sites.push((id.0, key.to_owned())))
        .unwrap();
    let key = "style-binding.computed";
    assert_eq!(sites, [0, page, page - 1].map(|i| (i, key.to_owned())));
    assert_eq!(report.missing, [(key.to_owned(), 3)].into());
}

#[test]
fn repeated_caption_styles_keep_the_same_verdict_across_binding_pages() {
    let mut plan = contract::compile(
        r#"component App:
  view:
    view direction="rtl" display="flex":
      button:
        text "First" text-align="center"
      view display="grid" grid-template-columns="1fr" text-align="start"
      button:
        text "Last" text-align="center"
"#,
    )
    .unwrap();
    let verdict = |plan: &Plan| {
        let mut sites = Vec::new();
        let report = DYNAMIC
            .admit_on(AdmissionHost::AppKit, plan, |site, key| {
                sites.push((site, key.to_owned()));
            })
            .unwrap();
        assert!(report.missing.is_empty(), "{:?}", report.missing);
        assert_eq!(report.used["layout.button-text-direction"], 2);
        (report.used, sites)
    };
    // The same declarations can be referenced on either side of a page boundary.
    let last = plan.nodes.len() - 1;
    let span = plan.nodes.to_mut()[last].bindings;
    let rows: Vec<_> = span.iter().map(|id| plan.binding(id)).collect();
    assert!(rows.len() >= 2);
    let (_, before) = state::work_tests::allocation_work(|| {
        verdict(&plan);
    });
    let initial = plan.bindings.len();
    plan.bindings.to_mut().resize(inspection::PAGE - 1, rows[0]);
    plan.bindings.to_mut().extend(rows);
    let within = verdict(&plan);
    plan.nodes.to_mut()[last].bindings.start = (inspection::PAGE - 1) as u32;
    let (_, after) = state::work_tests::allocation_work(|| {
        assert_eq!(within, verdict(&plan));
    });
    let additional = plan.bindings.len() - initial;
    println!("admission allocated {before} then {after} bytes with {additional} extra bindings");
    // Allow two bytes per index and two more on average for page headers and results.
    assert!(
        after <= before + 4 * additional,
        "{before} -> {after} bytes"
    );
}

#[test]
fn repeated_boxes_replay_gaps_and_distinguish_nested_images() {
    use exact_plan::{BindingKind, NodesId};
    use vocab::StyleId;

    let mut source = String::from(
        r##"component App:
  state open = false
  state show = true
  state dir = "rtl"
  view:
    view display="flex" flex-direction="column":
"##,
    );
    for i in 0..130 {
        source.push_str(&format!(
            r##"      view padding=8 background-color="#ffffff":
        text "item-{i}" color="#111827"
"##
        ));
    }
    source.push_str(
        r##"      image "a.png" width=16 height=16
      view:
        image "b.png" width=16 height=16
        image "c.png" width=16 height=16
      view border-width=2 border-color="#112233"
      view border-width=2
      view direction=dir:
        button "Go"
      if open:
        view display=(show ? "flex" : "none"):
          text "arm-a"
      if !open:
        view display=(show ? "flex" : "none"):
          text "arm-b"
"##,
    );
    let mut plan = contract::compile(&source).unwrap();
    assert!(plan.nodes.len() >= 128);

    // Reuse a computed expression to give two boxes the same invalid declarations.
    let mut dup_row = plan
        .bindings
        .iter()
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::Direction as u16)
        .unwrap();
    dup_row.id = StyleId::Width as u16;
    let dup_start = plan.bindings.len() as u32;
    plan.bindings.to_mut().extend([dup_row; 2]);
    let mut dup_node = plan.node(NodesId(1));
    dup_node.bindings.start = dup_start;
    dup_node.bindings.len = 2;
    plan.nodes.to_mut().extend([dup_node; 2]);

    let encoded = plan.encode();
    let decoded = Plan::decode(&encoded).unwrap();
    let report = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &decoded, |_, _| {})
        .unwrap();
    assert_eq!(
        report.used.get("style-binding.duplicate-computed"),
        Some(&2),
        "cached BoxStyle gap must be replayed on every matching node"
    );
    assert_eq!(
        report.missing.get("style-binding.control-inheritance"),
        Some(&1),
        "control_ancestors must still refuse computed direction on a control ancestor"
    );
    assert_eq!(
        report.used.get("layout.image-paint-order"),
        Some(&2),
        "direct vs nested image distinction and cached gap replay must be preserved"
    );
    assert_eq!(
        report.used.get("node.Text"),
        Some(&133),
        "all 130 distinct text literals plus button caption and 2 arm texts must be counted"
    );
}

#[test]
fn a_closed_arm_reads_live_width_and_line_height_when_opened() {
    use exact_core::{
        layout_seam::Constraints,
        style_ir::{literal::Literal, StylePropId, StyleValue},
    };
    use exact_plan::{ActionsId, BindingKind, Value};
    use vocab::StyleId;

    let plan = contract::compile(
        r##"component App:
  state open = false
  state raw = "33.33%"
  state lh = 1.5
  action toggle:
    open = !open
  action setRaw(s: string):
    raw = s
  action setLh(v: number):
    lh = v
  view:
    column width=300:
      text "Header" color="#112233" testId="header"
      if open:
        column width=300:
          row width=raw height=12 testId="cold-bar"
          text "Body" line-height=lh testId="cold-text"
"##,
    )
    .unwrap();
    let encoded = plan.encode();
    let decoded = Plan::decode(&encoded).unwrap();
    let bounds = Constraints::new(400 * 64, 600 * 64);

    let admitted = state::Admitted::<true, { u32::MAX }>::new(decoded.clone(), DYNAMIC).unwrap();
    let mut session = admitted.boot(1, bounds, "/", 0.0).unwrap();
    assert!(session.target("cold-bar").is_none());

    let root = session.reader().node_at(0).unwrap().id;
    let snapshot = |session: &Session| {
        let mut bytes = Vec::new();
        let mut work = 0;
        session.canonical_encode(
            &[root],
            Default::default(),
            &mut bytes,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut work,
        );
        assert!(bytes.starts_with(b"EXC1"));
        assert!(work > 0);
        bytes
    };
    let before = snapshot(&session);

    session.action(ActionsId(0), &[]).unwrap();
    let bar = session.target("cold-bar").unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Percent(3333)
    );

    session
        .action(ActionsId(1), &[Value::str("unset")])
        .unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Auto
    );
    session.action(ActionsId(1), &[Value::str("75%")]).unwrap();
    assert_eq!(
        session.core().computed_style(bar).unwrap().width,
        StyleValue::Percent(7500)
    );

    session.action(ActionsId(2), &[Value::Number(2.0)]).unwrap();
    let cold_text = session.target("cold-text").unwrap();
    assert_eq!(
        session
            .core()
            .computed_style(cold_text)
            .unwrap()
            .text
            .start
            .line_height(16.0),
        Some(32.0)
    );

    let after = snapshot(&session);
    assert_ne!(before, after);
    assert_eq!(after, snapshot(&session));

    let width_site = |literal| {
        decoded
            .nodes
            .iter()
            .enumerate()
            .find_map(|(i, n)| {
                let id = n.bindings.iter().find(|&id| {
                    let b = decoded.binding(id);
                    b.kind == BindingKind::Style
                        && b.id == StyleId::Width as u16
                        && code::Scan::scalar(&decoded.code_at(b.expr)).is_some() == literal
                })?;
                n.arm.is_some().then_some((i, decoded.binding(id)))
            })
            .unwrap()
    };
    let (lit_node, literal) = width_site(true);
    let (bar_node, dynamic) = width_site(false);
    let mount = |p| baked::mount_operands(&PlanRef::new(p), DYNAMIC, true).unwrap();
    let operands = mount(decoded.clone());
    let values = operands.values().unwrap();
    let read = |values: &dyn exact_core::style_ir::literal::Baked, node: usize| {
        values.get(
            Some(node as u32),
            StylePropId::WIDTH,
            true,
            Literal::Str("66.67%"),
        )
    };
    assert_eq!(read(values, lit_node), None);
    assert_eq!(read(values, bar_node), Some(StyleValue::Percent(6667)));
    assert!(values.clears(
        Some(bar_node as u32),
        StylePropId::WIDTH,
        true,
        Literal::Str("unset")
    ));

    // A later literal shadows only declarations with the same written bit.
    for (written, expected) in [(true, None), (false, Some(StyleValue::Percent(6667)))] {
        let mut p = decoded.clone();
        let start = p.bindings.len() as u32;
        p.bindings
            .to_mut()
            .extend([dynamic, exact_plan::BindingsRow { written, ..literal }]);
        let span = &mut p.nodes.to_mut()[bar_node].bindings;
        span.start = start;
        span.len = 2;
        let operands = mount(p);
        assert_eq!(read(operands.values().unwrap(), bar_node), expected);
    }
}

#[test]
fn scalar_text_admission_leaves_the_dispatch_cache_cold() {
    let mut plan = hello();
    plan.code_mut().resize(64 * 1024, 0);
    let input =
        PlanInput::decode::<{ DYNAMIC.inspection_tables::<{ u32::MAX }>() }>(&plan.encode())
            .unwrap();
    assert!(input.plan().is_code_paged());
    let admitted = Admitted::<true, { u32::MAX }>::new(input, DYNAMIC).unwrap();
    assert_eq!(admitted.used()["prop.text"], 1);
    assert_eq!(admitted.plan().code_cache_pages(), 0);
    assert!(!admitted.plan().is_code_materialized());
}

#[test]
fn closed_arm_operand_storage_is_independent_of_node_count() {
    use exact_core::style_ir::{literal::Literal, StylePropId, StyleValue};
    let measure = |n| {
        let rows = "        view width=raw\n".repeat(n);
        let plan = contract::compile(&format!(
            "component App:\n  state open = false\n  state raw = \"20%\"\n  view:\n    view:\n      if open:\n{rows}"
        ))
        .unwrap();
        // Isolate the dynamic reader from the separate paint and constant tables.
        let links = Links {
            styles: Some(&StyleUnit {
                parse: dynamic_style::parse,
                ..SCALAR_STYLES
            }),
            ..DYNAMIC
        };
        let plan = PlanRef::new(plan);
        let mut mounted = None;
        let work = state::work_tests::allocation_work(|| {
            mounted = baked::mount_operands(&plan, links, true);
        });
        let operands = mounted.unwrap();
        let values = operands.values().unwrap();
        let last = (plan.nodes.len() - 1) as u32;
        assert_eq!(
            values.get(Some(last), StylePropId::WIDTH, true, Literal::Str("75%")),
            Some(StyleValue::Percent(7500))
        );
        println!("closed nodes={n} allocations={work:?} (blocks, bytes)");
        work
    };
    assert_eq!(measure(1), measure(256));
}

#[test]
fn a_short_body_does_not_expand_a_large_paged_pool() {
    let mut plan = hello();
    plan.code_mut().resize(1024 * 1024, 0);
    let input = PlanInput::decode::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(input.plan().is_code_paged());
    let (_, bytes) = state::work_tests::allocation_work(|| {
        Admitted::<true, { u32::MAX }>::new(input, DYNAMIC).unwrap();
    });
    println!("sparse pool admission allocated {bytes} bytes");
    assert!(bytes < plan.code_len() / 2, "{bytes} bytes");
}
