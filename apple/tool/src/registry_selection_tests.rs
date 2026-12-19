use super::emit;

#[test]
fn accessible_lists_select_row_pairs_without_affecting_other_accessible_apps() {
    let (_, list) = emit(&["lists"], true).unwrap();
    assert!(list.contains("exact_links_accessibility_row_pairs(links)"));
    let (_, routed) = emit(&["router"], true).unwrap();
    assert!(routed.contains("exact_links_accessibility_receipts(links)"));
    let (_, walk) = emit(&[], true).unwrap();
    assert!(walk.contains("exact_links_accessibility_walk(links)"));
}

#[test]
fn list_rows_are_selected_after_every_other_link() {
    // Every core row selects receipts; the list row's row-pair publisher is selected last.
    let order = |swift: &str, names: &[&str]| -> Vec<usize> {
        names
            .iter()
            .map(|name| {
                swift
                    .find(&format!("    exact_links_{name}(links)\n"))
                    .unwrap_or_else(|| panic!("{name} not selected: {swift}"))
            })
            .collect()
    };
    for accessible in [false, true] {
        let (_, swift) = emit(
            &["router", "lists", "list_seek", "format", "keyframes"],
            accessible,
        )
        .unwrap();
        let at = order(
            &swift,
            &["router", "format", "keyframes", "lists", "list_seek"],
        );
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{swift}");
    }
    // A product with no list keeps the table's order.
    let (_, plain) = emit(&["router", "format", "keyframes"], false).unwrap();
    let at = order(&plain, &["router", "format", "keyframes"]);
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{plain}");
}

#[test]
fn paged_role_and_style_selection_reads_only_the_binding_bodies() {
    use super::super::{
        appkit_viewport, required_plan_links, status_announcements, style_refusals,
    };
    use exact_plan::{table_id, Opcode, Plan};
    let mut plan = contract::compile(
        r#"component App
  view
    column padding-top="env(safe-area-inset-top)" box-shadow="0 2px 6px black"
      text "Loading item" role="status" hyphens="none" overflow-wrap="break-word"
"#,
    )
    .unwrap();
    plan.code_mut().resize(65_537, Opcode::Return as u8);
    let paged = Plan::decode_admitted::<{ table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(paged.is_code_paged());
    assert_eq!(required_plan_links(&paged), required_plan_links(&plan));
    assert_eq!(style_refusals(&paged), style_refusals(&plan));
    assert!(status_announcements(&paged));
    assert!(appkit_viewport(&paged));
    assert!(exact_core_link::plan_uses_box_shadow(&paged));
    assert!(!paged.is_code_materialized());
}
