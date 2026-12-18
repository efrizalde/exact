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
    plan.bindings.to_mut().resize(4100, row);
    let mut node = plan.node(exact_plan::NodesId(0));
    for i in [4096, 0, 4095, 4096] {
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
    assert_eq!(sites, [0, 4096, 4095].map(|i| (i, key.to_owned())));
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
    plan.bindings.to_mut().resize(4095, rows[0]);
    plan.bindings.to_mut().extend(rows);
    let within = verdict(&plan);
    plan.nodes.to_mut()[last].bindings.start = 4095;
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
