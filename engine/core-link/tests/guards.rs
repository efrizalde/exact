//! The dynamic loader accepts the calls named in the admission table's `guards` block.
//! Only products that use such a guard link the block.
use exact_core_plan::{Links, StyleColumn, StyleUnit};
use exact_plan::Plan;

/// The panel's declaration in the product fixture.
const PANEL: &str = "display=(e.id == top(nav).id ? \"flex\" : \"none\")";
const INCLUDES: &str = r#"display=(e.name.includes("home") ? "flex" : "none")"#;
const VISIT: &str = r#"display=(e.id == 1 && ["home@1", "cart@3"].includes(`${e.name}@${e.id}`) ? "none" : "flex")"#;
const INDEX_OF: &str = r#"display=(e.name.indexOf(top(nav).name) == -1 ? "none" : "flex")"#;
const AT: &str = r#"display=(t.stack.at(-1)?.name == some(nav.tab) ? "flex" : "none")"#;
const STARTS_WITH: &str = r#"display=(e.name.startsWith("home") ? "flex" : "none")"#;
const ENDS_WITH: &str = r#"display=(e.name.endsWith("home") ? "flex" : "none")"#;
const LENGTH: &str = r#"display=(e.name.length > 0 ? "flex" : "none")"#;
const UNSUPPORTED: &str = r#"display=(e.name.toLowerCase() == "home" ? "flex" : "none")"#;

/// The fixture's page with `declaration` on each panel in place of [`PANEL`].
fn page(declaration: &str) -> Plan {
    let source = include_str!("fixtures/products/panel.contract");
    assert_eq!(source.matches(PANEL).count(), 1);
    let source = source.replace(PANEL, declaration);
    let plan = contract::compile(&source).unwrap_or_else(|e| panic!("{declaration}: {e:?}"));
    Plan::decode(&plan.encode()).unwrap()
}

/// A plan without regions whose one box is shown or hidden by the route's top entry.
fn plain(shown: &str, hidden: &str) -> Plan {
    let source = format!(
        "routes nav:\n  home \"/\"\n  cart \"/cart\"\n  notfound\ncomponent App:\n  view:\n    column display=(top(nav).name == \"home\" ? \"{shown}\" : \"{hidden}\"):\n      text \"home\"\n"
    );
    let plan = contract::compile(&source).unwrap_or_else(|e| panic!("{shown} {hidden}: {e:?}"));
    Plan::decode(&plan.encode()).unwrap()
}

/// The plan with each `unset` a word that no `display` is, which the compiler refuses.
fn reworded(plan: &Plan) -> Plan {
    let mut bytes = plan.encode();
    let words: Vec<_> = (bytes.windows(5).enumerate())
        .filter_map(|(at, word)| (word == b"unset").then_some(at))
        .collect();
    assert!(!words.is_empty(), "the plan holds the word");
    for at in words {
        bytes[at..at + 5].copy_from_slice(b"bogus");
    }
    Plan::decode(&bytes).unwrap()
}

/// The keys that refuse `plan` under the dynamic loader's links.
fn refused(plan: &Plan) -> Vec<String> {
    let admission = exact_core_link::admit(plan).unwrap();
    admission.missing.keys().cloned().collect()
}

/// The two keys of a computed style on a kept row.
const COMPUTED: [&str; 2] = ["regions.style-binding.computed", "style-binding.computed"];

#[test]
fn includes_keeps_border_colour_choices_closed_on_every_side() {
    use exact_core_link::{emit_appkit, emit_uikit, plan_uses_colour_roles};

    for (derive, guard) in [
        ("", r#"query.includes("a")"#),
        (r#"  derive picked = query.includes("a")"#, "picked"),
    ] {
        for side in ["top", "right", "bottom", "left"] {
            let source = format!(
                r##"component App:
  state query = "a"
  action edit(value: string):
    query = value
{derive}
  view:
    view border-{side}-width=1 border-{side}-style="solid" border-{side}-color=({guard} ? "#1C1B19" : "#E6E1D9")
"##
            );
            let explicit = contract::compile(&source).unwrap();
            let current = contract::compile(&source.replace("#E6E1D9", "currentcolor")).unwrap();
            let open = contract::compile(&source.replace(r##""#E6E1D9""##, "query")).unwrap();
            let case = format!("{side} {guard}");
            assert!(!plan_uses_colour_roles(&explicit), "{case}");
            assert!(plan_uses_colour_roles(&current), "{case}");
            assert!(plan_uses_colour_roles(&open), "{case}");
            for emit in [emit_uikit, emit_appkit] {
                let refusal = emit(&current, false, false, true, false);
                assert!(
                    refusal.is_err_and(|error| error.contains("paint.border-current-colour")),
                    "{case} should refuse currentcolor"
                );
                let links = emit(&explicit, false, false, true, false).unwrap();
                assert!(!links.contains("parse_scalar_open"), "{case}");
                assert_eq!(links.matches("PaintOp::border(").count(), 2, "{case}");
                let links = emit(&open, false, false, true, false).unwrap();
                assert!(links.contains("parse_scalar_open_with::<true>"), "{case}");
            }
        }
    }
}

#[test]
fn uikit_links_the_press_cue_behind_each_supported_guard_call() {
    for guard in [
        "query.isEmpty()",
        r#"query.includes("a")"#,
        r#"query.startsWith("a")"#,
        r#"query.endsWith("a")"#,
        r#"query.indexOf("a") == 0"#,
        r#"query.trim() == """#,
        "query.length > 0",
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state query = ""
  view:
    button "Choose" -exact-press-haptic=({guard} ? "selection" : "none")
"#
        ))
        .unwrap();
        assert_eq!(
            exact_core_plan::guard_calls(&plan),
            exact_core_plan::GUARD_CALLS
        );
        let links = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        assert!(links.contains("PaintOp::press_haptic(1)"), "{guard}");
    }
}

#[test]
fn a_panel_requires_a_supported_guard_and_closed_display_values() {
    let nested =
        "display=(e.id == top(nav).id ? \"flex\" : (e.name == \"cart\" ? \"none\" : \"flex\"))";
    let seeds = [
        UNSUPPORTED,
        r#"display=(["home@1", "cart@3"].includes(`${e.name}@${e.id}`) ? `${e.id}` : "flex")"#,
        r#"overflow-x=(`${e.id}` == "1" ? "hidden" : "visible")"#,
        r#"overflow-x=(e.name.indexOf("om") == 1 ? "hidden" : "visible")"#,
        r#"overflow-x=(t.stack.at(-1) == none ? "hidden" : "visible")"#,
        "overflow-x=(e.id == top(nav).id ? \"hidden\" : \"visible\")",
    ];
    for seed in seeds {
        assert_eq!(refused(&page(seed)), COMPUTED, "{seed}");
    }
    // Dynamic loader admits open/guarded layout styles such as width.
    assert!(refused(&page("width=(e.id == top(nav).id ? 10 : 20)")).is_empty());
    // The two words are a flex box shown and a box hidden: the same guard choosing a
    // grid is refused by its value, as a bound grid is under any guard.
    for grid in [
        "display=(e.id == top(nav).id ? \"grid\" : \"none\")",
        "display=(e.id == top(nav).id ? \"flex\" : (e.name == \"cart\" ? \"none\" : \"grid\"))",
    ] {
        assert_eq!(refused(&page(grid)), COMPUTED[1..], "{grid}");
    }
    // So is one that unsets `display`, and one that is no word of it, on a kept row and on
    // a plan without regions, where an invalid value is else an admitted diagnostic.
    for words in [["unset", "none"], ["flex", "unset"]] {
        let [shown, hidden] = words;
        let seed = format!("display=(e.id == top(nav).id ? \"{shown}\" : \"{hidden}\")");
        for (kept, plain) in [
            (page(&seed), plain(shown, hidden)),
            (reworded(&page(&seed)), reworded(&plain(shown, hidden))),
        ] {
            assert!(refused(&kept).contains(&COMPUTED[1].to_owned()), "{seed}");
            assert_eq!(refused(&plain), COMPUTED[1..], "{words:?}");
        }
    }
    assert_eq!(refused(&plain("flex", "none")), [""; 0]);
    for admitted in [
        PANEL,
        nested,
        INCLUDES,
        VISIT,
        INDEX_OF,
        AT,
        STARTS_WITH,
        ENDS_WITH,
        LENGTH,
    ] {
        let plan = page(admitted);
        assert!(refused(&plan).is_empty(), "{admitted}");
        assert_eq!(
            exact_core_plan::guard_calls(&plan),
            exact_core_plan::GUARD_CALLS
        );
    }
    for seed in seeds {
        assert_eq!(exact_core_plan::guard_calls(&page(seed)), 0, "{seed}");
    }
}

/// The dynamic loader's links as a product whose plan has no such guard is given them:
/// the block's bit unset, and each link that reads a guard the one that admits no call.
const WITHOUT: Links = Links {
    property_mask: exact_core_plan::PROPERTY_WORDS
        | exact_core_plan::LISTS
        | exact_core_plan::UNREAD_ROWS,
    styles: Some(&StyleUnit {
        bind: Some(exact_core_plan::bind_style),
        baked: Some(exact_core_plan::baked::prepare),
        ..*match exact_core_link::DYNAMIC.styles {
            Some(unit) => unit,
            None => panic!("the dynamic loader links the styles"),
        }
    }),
    regions: Some(exact_core_plan::tab_regions_with::<
        { exact_core_plan::UNREAD_ROWS },
    >()),
    ..exact_core_link::DYNAMIC
};

/// Links that do not select the block refuse the panel by the keys of a computed style,
/// before anything is mounted, and admit the page whose panels are always shown.
#[test]
fn links_without_the_block_refuse_the_guard_by_its_keys() {
    let links = WITHOUT.in_column(StyleColumn::Web);
    for guard in [
        PANEL,
        INCLUDES,
        VISIT,
        INDEX_OF,
        AT,
        STARTS_WITH,
        ENDS_WITH,
        LENGTH,
    ] {
        let admission = links
            .admit_linked::<true, { WITHOUT.selection() }>(&page(guard))
            .unwrap();
        assert_eq!(admission.missing.keys().collect::<Vec<_>>(), COMPUTED);
    }
    let shown = links
        .admit_linked::<true, { WITHOUT.selection() }>(&page("display=\"flex\""))
        .unwrap();
    assert!(shown.missing.is_empty(), "{:?}", shown.missing);
}

#[test]
fn empty_panel_guards_require_the_selected_calls_on_kept_rows() {
    for (guard, trim, empty) in [
        (r#"e.name.trim() == """#, true, false),
        ("e.name.isEmpty()", false, true),
        ("e.name.trim().isEmpty()", true, true),
    ] {
        let kept = page(&format!(r#"display=({guard} ? "none" : "flex")"#));
        let emitted = exact_core_link::emit(&kept).unwrap();
        assert!(emitted.contains("bind_guarded_style"));
        assert_eq!(emitted.contains("calls::trim"), trim, "{guard}");
        assert_eq!(emitted.contains("calls::is_empty"), empty, "{guard}");
    }
    let plan = page(r#"display=(e.name.trim().isEmpty() ? "none" : "flex")"#);
    let missing = WITHOUT
        .in_column(StyleColumn::Web)
        .admit_linked::<true, { WITHOUT.selection() }>(&plan)
        .unwrap()
        .missing;
    assert_eq!(missing.keys().collect::<Vec<_>>(), COMPUTED);
    let unsupported = page(r#"display=(e.name.trim().toLowerCase() == "home" ? "none" : "flex")"#);
    assert_eq!(refused(&unsupported), COMPUTED);
}

/// The product generator selects the block only for a plan whose guard calls: the links
/// it emits hold the block's bit in their mask and in their region link, and name the
/// binder and the baked values that admit the call; a plan whose `display` is a literal,
/// or is bound to a slot, is given none of the three.
#[test]
fn the_generator_selects_the_block_only_for_a_plan_whose_guard_calls() {
    let mask = |links: &str| {
        let mask = links
            .lines()
            .find_map(|line| line.trim().strip_prefix("property_mask: "))
            .and_then(|mask| mask.trim_end_matches(',').parse::<u32>().ok());
        mask.unwrap_or_else(|| panic!("{links}"))
    };
    let block = exact_core_plan::GUARD_CALLS;
    let selected = [
        "exact_core_plan::bind_guarded_style".to_owned(),
        "exact_core_plan::baked::prepare_guarded".to_owned(),
        format!("_with::<{block}>()"),
    ];
    for guard in [
        PANEL,
        INCLUDES,
        VISIT,
        INDEX_OF,
        AT,
        STARTS_WITH,
        ENDS_WITH,
        LENGTH,
    ] {
        let links = exact_core_link::emit(&page(guard)).unwrap();
        assert_eq!(mask(&links) & block, block);
        assert_eq!(
            links.contains("calls::includes"),
            matches!(guard, INCLUDES | VISIT)
        );
        assert_eq!(links.contains("calls::index_of"), guard == INDEX_OF);
        assert_eq!(links.contains("calls::at"), guard == AT);
        assert_eq!(links.contains("calls::starts_with"), guard == STARTS_WITH);
        assert_eq!(links.contains("calls::ends_with"), guard == ENDS_WITH);
        assert_eq!(links.contains("calls::length"), guard == LENGTH);
        for name in &selected {
            assert!(links.contains(name), "{name}: {links}");
        }
    }
    let plain = contract::compile(include_str!(
        "../../core-plan/tests/fixtures/display-includes.contract"
    ))
    .unwrap();
    let links = exact_core_link::emit(&plain).unwrap();
    assert!(links.contains("calls::includes"));
    assert!(!links.contains("calls::to_string"));
    let choice = contract::compile(include_str!("fixtures/choice.contract")).unwrap();
    let choice = Plan::decode(&choice.encode()).unwrap();
    let derived = contract::compile(
        r#"component App:
  state items: string[2] = ["shop", "news"]
  derive last = items.at(-1)
  view:
    view display=(last == none ? "none" : "flex")
"#,
    )
    .unwrap();
    for (plan, indexed) in [
        (page("display=\"flex\""), false),
        (choice, false),
        (derived, true),
    ] {
        let links = exact_core_link::emit(&plan).unwrap();
        assert_eq!(links.contains("calls::at"), indexed);
        assert_eq!(mask(&links) & block, 0, "{links}");
        for name in &selected {
            assert!(!links.contains(name), "{name}: {links}");
        }
    }
}

fn check_tab_switch<const DATA: bool, const SELECT: u32>(
    mut session: exact_core_plan::Session<DATA, SELECT>,
) {
    // A panel's text has its lines' height where its panel is shown, and none where hidden.
    let laid_out = |session: &exact_core_plan::Session<DATA, SELECT>| {
        let reader = session.reader();
        let mut panels = Vec::new();
        for node in (0..).map_while(|at| reader.node_at(at)) {
            for name in ["home", "cart"] {
                if node.text == name {
                    let frame = node.layout.expect("each panel's text is laid out");
                    panels.push((name, frame.rect.height != 0));
                }
            }
        }
        panels
    };
    assert_eq!(laid_out(&session), [("cart", false), ("home", true)]);
    session
        .action(exact_plan::ActionsId(0), &[])
        .expect("the cart tab is selected");
    assert_eq!(laid_out(&session), [("cart", true), ("home", false)]);
}

#[test]
fn retained_panels_follow_index_of_and_at_on_a_tab_change() {
    for guard in [INDEX_OF, AT] {
        check_tab_switch(
            exact_core_link::boot(&page(guard), 7, Default::default(), StyleColumn::Web).unwrap(),
        );
    }
}

#[test]
fn retained_panels_follow_prefix_and_suffix_guards_on_a_tab_change() {
    let guard = concat!(
        r#"display=(e.name.trim().startsWith("ho") && top(nav).name == "home" ? "flex" : "#,
        r#"(e.name.endsWith("rt") && top(nav).name == "cart" ? "flex" : "none"))"#,
    );
    let plan = page(guard);
    let emitted = exact_core_link::emit(&plan).unwrap();
    for call in ["calls::trim", "calls::starts_with", "calls::ends_with"] {
        assert!(emitted.contains(call), "{call}");
    }
    check_tab_switch(
        exact_core_link::boot(&plan, 7, Default::default(), StyleColumn::Web).unwrap(),
    );
    let unsupported = guard.replace(r#"endsWith("rt")"#, r#"toLowerCase() == "cart""#);
    assert_eq!(refused(&page(&unsupported)), COMPUTED);
    let grid = guard.replace(r#""none""#, r#""grid""#);
    assert_eq!(refused(&page(&grid)), COMPUTED[1..]);
}

/// The product of the panel page: its emitted links are the fixture's, they boot its plan
/// with the home panel shown and the cart's hidden, and after the route's other tab is
/// selected the two are exchanged. They refuse a guard that calls another function, and an entry
/// compiled without the block refuses the panel whatever its links say.
#[test]
fn a_product_shows_the_panel_its_route_selects() {
    const LINKS: Links = include!("fixtures/products/panel.expr");
    const SELECT: u32 = LINKS.selection();
    let plan = page(PANEL);
    let emitted = exact_core_link::emit(&plan).unwrap();
    if let Some(dir) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
        std::fs::write(std::path::Path::new(&dir).join("panel.expr"), &emitted).unwrap();
    }
    assert_eq!(emitted, include_str!("fixtures/products/panel.expr"));
    assert_eq!(
        SELECT & exact_core_plan::GUARD_CALLS,
        exact_core_plan::GUARD_CALLS
    );
    let links = LINKS.in_column(StyleColumn::Web);
    let session =
        exact_core_plan::boot_linked::<false, SELECT>(&plan, 7, Default::default(), "/", 0., links)
            .unwrap();
    check_tab_switch(session);
    for guard in [INCLUDES, INDEX_OF, AT, STARTS_WITH, ENDS_WITH, LENGTH] {
        let refused = links.admit_linked::<false, SELECT>(&page(guard)).unwrap();
        assert_eq!(
            refused.missing.keys().collect::<Vec<_>>(),
            ["evaluator.body-unlinked"],
            "{guard}"
        );
    }
    let unsupported = links
        .admit_linked::<false, SELECT>(&page(UNSUPPORTED))
        .unwrap();
    assert!(unsupported.missing.contains_key("style-binding.computed"));
    // The entry's own selection: these links, with both solvers, in an entry compiled
    // without the block. With one solver an unknown display would be refused for want of
    // the other, and the binding's own refusal would not be seen.
    static BOTH: exact_core_plan::Product = exact_core_plan::Product {
        grid: true,
        ..*LINKS.product.expect("a product's links")
    };
    assert!(BOTH.flex && BOTH.grid);
    let both = Links {
        product: Some(&BOTH),
        layout: Some(exact_core_layout::driver_all_without_inline),
        ..links
    };
    let admitted = both.admit_linked::<false, SELECT>(&plan).unwrap();
    assert!(admitted.missing.is_empty(), "{:?}", admitted.missing);
    let refused = both
        .admit_linked::<false, { SELECT & !exact_core_plan::GUARD_CALLS }>(&plan)
        .unwrap();
    assert_eq!(refused.missing.keys().collect::<Vec<_>>(), COMPUTED[1..]);
}

#[test]
fn display_first_matches_the_first_entry_to_the_selected_tab() {
    let panel = page(r#"display=(first(t.stack)?.name == some(nav.tab) ? "flex" : "none")"#);
    let links = exact_core_link::emit(&panel).unwrap();
    assert!(links.contains("calls::first"));
    check_tab_switch(
        exact_core_link::boot(&panel, 7, Default::default(), StyleColumn::Web).unwrap(),
    );
    let missing = WITHOUT
        .in_column(StyleColumn::Web)
        .admit_linked::<true, { WITHOUT.selection() }>(&panel)
        .unwrap()
        .missing;
    assert_eq!(missing.keys().collect::<Vec<_>>(), COMPUTED);
}
