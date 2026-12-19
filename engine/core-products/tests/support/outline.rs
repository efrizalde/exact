use super::*;

const OUTLINE: Links = include!(concat!(env!("OUT_DIR"), "/outline.with.rs"));
pub(super) const ROW: u32 = OUTLINE.selection() & exact_core_plan::UNREAD_ROWS;

#[test]
fn an_outline_only_product_skips_selection_lookups() {
    use exact_kernel_style::StyleId;
    assert_eq!(ROW.count_ones(), 1);
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/outline.plan"))).unwrap();
    let (node, mut binding) = plan
        .nodes
        .iter()
        .find_map(|node| {
            node.bindings
                .iter()
                .map(|id| plan.binding(id))
                .find(|b| {
                    b.kind == exact_plan::BindingKind::Style && b.id == StyleId::OutlineStyle as u16
                })
                .map(|binding| (node, binding))
        })
        .unwrap();
    let opt_outs = exact_core_plan::StyleOptOuts::<{ OUTLINE.selection() }>::new(
        &plan,
        exact_core_plan::AdmissionHost::UIKit,
    );
    let opt_out = opt_outs.for_node(node);
    assert_eq!(opt_out(&binding), Some(true));
    binding.id = StyleId::UserSelect as u16;
    assert_eq!(opt_out(&binding), None);
    // An out-of-range declaration makes any lookup observable.
    assert!(
        !exact_core_plan::selectable_text::<{ OUTLINE.selection() }>(
            &plan,
            exact_plan::NodesId(u32::MAX)
        )
    );
}

#[cfg(exact_native)]
#[test]
fn a_selection_group_requires_native_presentation_only_with_its_row() {
    use exact_core_plan::UNREAD_ROWS;
    use exact_kernel_style::StyleId;
    let mut plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/outline.plan"))).unwrap();
    let mut links = OUTLINE.in_column(StyleColumn::Ios);
    assert!(links.native.is_none());
    let outline = links
        .admit_linked::<false, { OUTLINE.selection() }>(&plan)
        .unwrap();
    assert!(outline.missing.is_empty(), "{:?}", outline.missing);
    let mut pan = plan.clone();
    pan.handlers[0].event = exact_plan::EventKind::Pan;
    let pan = links
        .admit_linked::<false, { OUTLINE.selection() }>(&pan)
        .unwrap();
    let none = plan.strings.iter().position(|word| word == "none").unwrap();
    plan.strings.set(none, "text");
    plan.bindings
        .to_mut()
        .iter_mut()
        .find(|row| {
            row.kind == exact_plan::BindingKind::Style && row.id == StyleId::OutlineStyle as u16
        })
        .unwrap()
        .id = StyleId::UserSelect as u16;
    let group = Plan::decode(&plan.encode()).unwrap();
    let missing = links
        .admit_linked::<false, { OUTLINE.selection() }>(&group)
        .unwrap()
        .missing;
    assert_eq!(
        links.admit_selected::<false>(&group).unwrap().missing,
        missing
    );
    assert_eq!(links.admit(&group).unwrap().missing, missing);
    links.property_mask |= UNREAD_ROWS;
    let enabled = links
        .admit_linked::<false, { OUTLINE.selection() | UNREAD_ROWS }>(&group)
        .unwrap()
        .missing;
    let key = "prop.native-tables-unlinked";
    assert_eq!(
        links.admit_selected::<false>(&group).unwrap().missing,
        enabled
    );
    assert_eq!(links.admit(&group).unwrap().missing, enabled);
    assert_eq!(pan.missing.get(key), Some(&1), "{:?}", pan.missing);
    assert_eq!(enabled.get(key), Some(&1), "{enabled:?}");
    assert!(missing.contains_key("style.user_select"), "{missing:?}");
    assert!(!missing.contains_key(key), "{missing:?}");
}
