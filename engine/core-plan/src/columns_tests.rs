use super::*;

#[test]
fn state_distinguishes_expanded_collapsed_omitted_and_live_off() {
    let src = r#"
component App
  view
    view
      text "Open" aria-expanded=true
      text "Closed" aria-expanded=false
      text "Plain"
      text "Muted" aria-live="off"
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let session = crate::boot(&plan, 1, Default::default()).unwrap();
    let reader = session.reader();
    let state_of = |label: &str| {
        for i in 0..reader.len() {
            if let Some(node) = reader.node_at(i) {
                if node.text == label {
                    return state(&node.properties).0;
                }
            }
        }
        panic!("missing node {label}");
    };
    let bit = |prop_name: &str, word: &str| {
        let prop_id = catalog::PROPS
            .iter()
            .find(|row| row.1 == prop_name)
            .expect("prop ordinal")
            .0;
        catalog::STATES
            .iter()
            .find(|row| row.0 == prop_id && row.2 == word)
            .expect("state bit")
            .1
    };
    let expanded = bit("accessibilityExpanded", "");
    let collapsed = bit("accessibilityExpanded", "false");
    let live_off = bit("accessibilityLive", "off");
    let live_polite = bit("accessibilityLive", "polite");
    let live_assertive = bit("accessibilityLive", "assertive");

    assert_eq!(state_of("Open") & (expanded | collapsed), expanded);
    assert_eq!(state_of("Closed") & (expanded | collapsed), collapsed);
    assert_eq!(state_of("Plain") & (expanded | collapsed), 0);
    assert_eq!(
        state_of("Muted") & (live_off | live_polite | live_assertive),
        live_off
    );
}

#[test]
fn a_vertical_splitter_carries_focus_orientation_and_a_fraction_of_its_range() {
    let src = r#"component App
  view
    column
      view role="separator" tabindex=0 aria-orientation="vertical" aria-valuemin=20 aria-valuemax=100 aria-valuenow=40
      view role="separator" aria-orientation="horizontal"
      view tabindex=-1 disabled=true
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let session = crate::boot(&plan, 1, Default::default()).unwrap();
    let reader = session.reader();
    let vertical = catalog::STATES
        .iter()
        .find(|row| row.2 == "vertical")
        .unwrap()
        .1;
    let rows: Vec<_> = (0..reader.len())
        .filter_map(|i| {
            let p = reader.node_at(i)?.properties;
            Some((flags(&p, 0, [1, 2]), state(&p)))
        })
        .collect();
    assert_eq!(
        rows[rows.len() - 3..],
        [
            (1, (vertical | catalog::VALUED, 250_000)),
            (0, (0, 0)),
            (3, (0, 0))
        ]
    );
}

#[test]
fn binding_ordinals_select_the_named_rules_without_allocating() {
    use crate::state::work_tests::allocations;
    let mut b = BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr: Default::default(),
        written: true,
    };
    for (kind, rows) in [
        (BindingKind::Style, catalog::STYLES),
        (BindingKind::Prop, catalog::PROPS),
    ] {
        b.kind = kind;
        for id in 0..=rows.last().unwrap().0 {
            b.id = id;
            let key = crate::binding_name(&b);
            let named = support::lookup(&key);
            assert_eq!(support::binding(kind, id), named, "{key}");
            let expected = named.or_else(|| crate::terminal_style(&key));
            let mut actual = None;
            let count = allocations(|| actual = rule_of(&b, None));
            assert_eq!(actual, expected, "{key}");
            if named.is_some() {
                assert_eq!(count, 0, "{key}");
            }
        }
        b.id = u16::MAX;
        assert_eq!(rule_of(&b, None), None);
    }
}
