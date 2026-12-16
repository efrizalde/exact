use exact_plan::{ActionsId, Plan, SlotsId, Value};
#[test]
fn selected_bodies_boot_and_refuse_a_foreign_body() {
    let p = contract::compile(include_str!("fixtures/state.contract")).unwrap();
    let bytes = p.encode();
    let p = Plan::decode(&bytes).unwrap();
    let links = exact_core_link::emit(&p).unwrap();
    if let Some(path) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
        let dir = std::path::Path::new(&path);
        assert!(dir.is_dir());
        std::fs::write(dir.join("body.expr"), &links).unwrap();
        std::fs::write(dir.join("state.plan"), bytes).unwrap();
    }
    assert!(links.contains("calls::to_string"));
    assert_eq!(links, include_str!("fixtures/body.expr"));
    let mut linked = exact_core_plan::boot_selected(
        &p,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr").in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
    linked.action(ActionsId(0), &[]).unwrap();
    assert_eq!(linked.slot(SlotsId(1)), Some(&Value::str("3")));
    assert_eq!(linked.reader().node_at(0).unwrap().text, "3");
    let other =
        contract::compile("component App\n  state n = 7\n  view\n    text n.toString()\n").unwrap();
    assert!(exact_core_plan::boot_selected(
        &other,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr").in_column(exact_core_plan::StyleColumn::Web)
    )
    .err()
    .unwrap()
    .contains("evaluator.body-unlinked"));
}

#[test]
fn unselected_data_refuses_a_plan_with_sources_before_boot() {
    let plan = contract::compile(include_str!("fixtures/products/source.contract")).unwrap();
    let result = exact_core_plan::boot_product::<false>(
        &plan,
        7,
        Default::default(),
        "/",
        0.,
        include!("fixtures/body.expr").in_column(exact_core_plan::StyleColumn::Web),
    );
    assert!(result
        .err()
        .is_some_and(|e| e.contains("resources.unlinked")));
}

#[test]
fn a_product_without_sources_reads_an_unissued_mutation() {
    let plan = contract::compile(
        "component App\n  mutation saved as shape string\n  view\n    text `${pending(saved)} ${failed(saved)}`\n",
    )
    .unwrap();
    let linked = exact_core_plan::boot_product::<false>(
        &plan,
        7,
        Default::default(),
        "/",
        0.,
        exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
    assert_eq!(linked.reader().node_at(0).unwrap().text, "false false");
}

/// A product names no opcode: its bodies are its admission of instructions. A plan with
/// an instruction its plan lacks is refused by the body it is in, where the evaluator's
/// own names admit it.
#[test]
fn a_product_admits_an_instruction_by_its_bodies_and_names_none() {
    let links = include!("fixtures/body.expr");
    // The evaluator has a step for subtraction; this product's plan has none.
    assert!(exact_core_eval::supports("Sub") && !exact_core_eval::supports("NotAnOpcode"));
    assert!(exact_plan::Opcode::ALL
        .into_iter()
        .all(|op| (links.opcodes)(&format!("{op:?}"))));
    let other = "component App\n  state n = 7\n  view\n    text (n - 1).toString()\n";
    let other = contract::compile(other).unwrap();
    assert!(exact_core_link::admit(&other).unwrap().missing.is_empty());
    let missing = links
        .in_column(exact_core_plan::StyleColumn::Web)
        .admit_linked::<false, { u32::MAX }>(&other)
        .unwrap()
        .missing;
    assert_eq!(
        missing.keys().collect::<Vec<_>>(),
        ["evaluator.body-unlinked"]
    );
    let refused = exact_core_plan::boot_selected(
        &other,
        7,
        Default::default(),
        "/",
        0.,
        links.in_column(exact_core_plan::StyleColumn::Web),
    )
    .err()
    .unwrap();
    assert!(refused.contains("evaluator.body-unlinked"), "{refused}");
}

/// A direct-slot alias and a literal text take paths that do not run the
/// evaluator; each still refuses a body the product did not link.
#[test]
fn an_alias_and_a_literal_absent_from_the_links_are_refused() {
    let fixture = include_str!("fixtures/state.contract");
    assert_eq!(fixture.matches("  action refresh:").count(), 1);
    assert_eq!(fixture.matches("  view:\n    text label\n").count(), 1);
    let alias = fixture.replace("  action refresh:", "  derive copy = n\n  action refresh:");
    let literal = fixture.replace(
        "  view:\n    text label\n",
        "  view:\n    view:\n      text label\n      text \"literal\"\n",
    );
    for source in [alias, literal] {
        let p = contract::compile(&source).unwrap();
        assert!(exact_core_link::admit(&p).unwrap().missing.is_empty());
        exact_core_link::boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
            .unwrap();
        let mut links = include!("fixtures/body.expr");
        links.layout = exact_core_plan::needs_layout(&p)
            .then_some(exact_core_layout::driver_all_without_inline);
        let refused = exact_core_plan::boot_selected(
            &p,
            7,
            Default::default(),
            "/",
            0.,
            links.in_column(exact_core_plan::StyleColumn::Web),
        )
        .err()
        .unwrap();
        assert!(refused.contains("evaluator.body-unlinked"), "{refused}");
    }
}

/// Every plan selects the narrowest LLP 1186 driver it needs (block, flex, buttons, grid)
/// without linking the inline text shaper, and lays out identically to `driver_all_without_inline`.
/// A plan whose only solver is grid selects grid alone, and a display bound to an
/// expression selects the solvers its alternatives name.
#[test]
fn plans_select_the_narrowest_delegated_driver_without_inline() {
    type Driver = exact_core::layout_seam::LayoutDriverFactory;
    let shipped: [(&str, &str, Driver); 5] = [
        (
            include_str!("fixtures/products/flex.contract"),
            "exact_core_layout::driver_rows_without_inline",
            exact_core_layout::driver_rows_without_inline,
        ),
        (
            include_str!("fixtures/products/grid.contract"),
            "exact_core_layout::driver_grid_without_inline",
            exact_core_layout::driver_grid_without_inline,
        ),
        (
            include_str!("fixtures/products/scroll.contract"),
            "exact_core_layout::driver_block_without_inline",
            exact_core_layout::driver_block_without_inline,
        ),
        (
            include_str!("fixtures/products/style.contract"),
            "exact_core_layout::driver_block_without_inline",
            exact_core_layout::driver_block_without_inline,
        ),
        // A text marked as a grid is a measured leaf: its display names no solver.
        (
            include_str!("fixtures/products/textgrid.contract"),
            "exact_core_layout::driver_block_without_inline",
            exact_core_layout::driver_block_without_inline,
        ),
    ];
    for (source, expected, driver) in shipped {
        let p = contract::compile(source).unwrap();
        let p = Plan::decode(&p.encode()).unwrap();
        let links = exact_core_link::emit(&p).unwrap();
        assert!(links.contains(expected), "{source}: {links}");
        let frames = |layout: Driver| {
            let mut links = exact_core_link::DYNAMIC;
            links.layout = Some(layout);
            let session = exact_core_plan::boot_selected(
                &p,
                7,
                Default::default(),
                "/",
                0.,
                links.in_column(exact_core_plan::StyleColumn::Web),
            )
            .ok()?;
            let reader = session.reader();
            let frames = (0..).map_while(|at| reader.node_at(at));
            Some(
                frames
                    .map(|n| format!("{:?}", n.layout))
                    .collect::<Vec<_>>(),
            )
        };
        let full = frames(exact_core_layout::driver_all_without_inline).unwrap();
        assert!(
            full.iter().any(|f| f != "None"),
            "{source} lays nothing out"
        );
        assert_eq!(frames(driver), Some(full.clone()), "{expected}");
        if !expected.ends_with("driver_block_without_inline") {
            // Seed: the block driver alone refuses the flex or grid container.
            assert_ne!(
                frames(exact_core_layout::driver_block_without_inline),
                Some(full)
            );
        }
    }
}

/// A display bound to a slot whose values are `flex` and `none` names the flex solver
/// and no other, and its product binds the two keywords it can take: no guard of the
/// plan calls, so the links select nothing of the admission table's `guards` block.
#[test]
fn a_display_bound_to_an_expression_selects_the_solvers_its_forms_name() {
    let p = contract::compile(include_str!("fixtures/choice.contract")).unwrap();
    let p = Plan::decode(&p.encode()).unwrap();
    let forms = exact_core_plan::display_forms(&p).unwrap();
    assert_eq!(forms.into_iter().collect::<Vec<_>>(), ["flex", "none"]);
    assert_eq!(
        exact_core_link::layout_link(&p),
        "Some(exact_core_layout::driver_rows_without_inline)"
    );
    let links = exact_core_link::emit(&p).unwrap();
    for keyword in ["Flex", "None"] {
        let arm = format!("Some(Set(Display(exact_core::style_ir::Display::{keyword})))");
        assert!(links.contains(&arm), "{keyword}: {links}");
    }
    assert!(
        links.contains("bind: Some(exact_core_plan::bind_style)"),
        "{links}"
    );
    assert_eq!(exact_core_plan::guard_calls(&p), 0);
    assert!(links.contains("property_mask: 0,"), "{links}");
}

/// A flex container that may be a column takes the driver that lays one out again from the
/// layout it kept, and no other plan links it: a declared column, a direction or a display
/// bound to a value that may make one, and a list whose window makes columns of its rows.
/// The direction of a box that is no flex container, a measured leaf's among them, makes none.
#[test]
fn only_a_plan_with_a_column_selects_the_flex_driver_that_keeps_one() {
    let link = |source: &str| {
        let p = contract::compile(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        let p = Plan::decode(&p.encode()).unwrap();
        (
            exact_core_plan::flex_columns(&p),
            exact_core_link::layout_link(&p),
        )
    };
    let rows = "Some(exact_core_layout::driver_rows_without_inline)";
    for (source, why) in ROWS {
        assert_eq!(link(source), (false, rows), "{why}");
    }
    // So the product of the plan with the marked leaf is linked as the row-only product is.
    let leaves = exact_core_link::emit(&contract::compile(ROWS[2].0).unwrap()).unwrap();
    assert_eq!(leaves, include_str!("fixtures/products/flex.expr"));
    for (column, why) in COLUMNS {
        let (may_be_a_column, selected) = link(column);
        assert!(may_be_a_column, "{why}");
        // A display of any value links every solver.
        let solvers = if why == "a column of any display" {
            "grid_flex"
        } else {
            "flex"
        };
        let flex = format!("Some(exact_core_layout::driver_{solvers}_without_inline)");
        assert_eq!(selected, flex, "{why}");
    }
}

/// Sources whose every flex container is a row, whatever direction their other boxes declare.
const ROWS: [(&str, &str); 4] = [
    (
        include_str!("fixtures/products/flex.contract"),
        "a declared row",
    ),
    (
        "component App\n  view\n    row width=100\n      text \"a\" flex-direction=\"column\"\n",
        "a text's direction",
    ),
    (
        include_str!("fixtures/products/leaves.contract"),
        "a measured leaf's display and direction",
    ),
    (
        "component App\n  view\n    view flex-direction=\"column\"\n      row width=100\n        view height=10\n",
        "a block's direction",
    ),
];

/// Sources no row-only plan is: each has one container that may be a column.
const COLUMNS: [(&str, &str); 5] = [
    (
        "component App\n  view\n    column width=100\n      view height=10\n",
        "a declared column",
    ),
    (
        "component App\n  state way = \"row\"\n  action turn\n    way = \"column\"\n  view\n    view display=\"flex\" flex-direction=way width=100\n      view height=10\n",
        "a direction that may be a column",
    ),
    (
        "component App\n  state way = \"flex\"\n  action turn\n    way = \"block\"\n  view\n    view\n      row width=100\n        view height=10\n      view display=way flex-direction=\"column\" width=100\n        view height=10\n",
        "a column that may be flex",
    ),
    (
        "component App\n  state way = \"\"\n  action turn(v: string)\n    way = v\n  view\n    view\n      row width=100\n        view height=10\n      view display=way flex-direction=\"column\" width=100\n        view height=10\n",
        "a column of any display",
    ),
    (
        "component App\n  state count = 4\n  view\n    list listStyle=\"none\" virtualized=true estimated-item-height=24 height=96 width=120\n      for n in range(count) key=n\n        view height=24\n",
        "a window that makes columns of its rows",
    ),
];

fn generated_mask(p: &Plan) -> u32 {
    let links = exact_core_link::emit(p).unwrap();
    links
        .lines()
        .find_map(|line| {
            let mask = line.trim().strip_prefix("property_mask: ")?;
            mask.strip_suffix(',')?.parse().ok()
        })
        .unwrap_or_else(|| panic!("{links}"))
}

#[test]
fn scroll_actions_and_hidden_text_select_independent_links() {
    use exact_core_plan::{HIDDEN_TEXT, SCROLL_ACTIONS};
    for (scroll, callback) in [
        (false, ""),
        (true, " scroll=moved"),
        (true, " scrollend=settled"),
    ] {
        for (hidden, visibility) in [(false, ""), (true, r#" visibility="hidden""#)] {
            for wrapper in ["", "view height=200\n        "] {
                let source = format!(
                    r#"component App
  state y = 0
  action moved(x: number, v: number, e: ScrollEvent)
    y = v
  action settled
    y = 1
  view
    scroll height=100{callback}
      {wrapper}text "Label"{visibility}
"#
                );
                let mask = generated_mask(&contract::compile(&source).unwrap());
                assert_eq!(
                    (mask & SCROLL_ACTIONS != 0, mask & HIDDEN_TEXT != 0),
                    (scroll, hidden),
                    "{source}"
                );
            }
        }
    }
}

#[test]
fn only_a_virtualized_list_selects_the_window_runtime() {
    use exact_core_plan::{LISTS, WINDOWS};
    let positive = contract::compile(COLUMNS.last().unwrap().0).unwrap();
    let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    for (app, expected) in [("hello", 0), ("notes", 0)] {
        let plan = contract::compile_path(&apps.join(app).join("app.contract")).unwrap();
        assert_eq!(generated_mask(&plan) & (LISTS | WINDOWS), expected, "{app}");
    }
    assert_eq!(
        generated_mask(&positive) & (LISTS | WINDOWS),
        LISTS | WINDOWS
    );
    let plain = exact_core_link::emit(&positive).unwrap();
    assert!(plain.contains("exact_core_plan::keyed_regions_with::"));
    assert!(!plain.contains("exact_core_plan::tab_regions_"));
    const EAGER: exact_core_plan::Links = exact_core_plan::Links {
        property_mask: exact_core_link::DYNAMIC.property_mask & !WINDOWS,
        ..exact_core_link::DYNAMIC
    };
    let unlinked = EAGER.admit(&positive).unwrap();
    assert_eq!(unlinked.missing.get("list.window-unlinked"), Some(&1));
    let reason =
        exact_core_plan::require_supported::<{ EAGER.selection() }>(&unlinked).unwrap_err();
    assert!(
        reason.contains("Regenerate the product links with the virtual-window entry"),
        "{reason}"
    );
    for source in [
        r#"component App
  state count = 4
  action add
    count = count + 1
  view
    list width=120 height=96
      for n in range(count) key=n
        view height=24 testId=`row-${n}`
"#,
        r#"component App
  state count = 4
  action add
    count = count + 1
  view
    row
      list height=96
        for n in range(count) key=n
          view min-width=120 height=24 testId=`row-${n}`
"#,
    ] {
        let eager = contract::compile(source).unwrap();
        assert_eq!(generated_mask(&eager) & (LISTS | WINDOWS), LISTS);
        let mut session = exact_core_plan::boot_linked::<false, { EAGER.selection() }>(
            &eager,
            1,
            Default::default(),
            "/",
            0.,
            EAGER.in_column(exact_core_plan::StyleColumn::Web),
        )
        .unwrap();
        let first = session.target("row-0").unwrap();
        assert!(session.target("row-4").is_none());
        session.action(exact_plan::ActionsId(0), &[]).unwrap();
        assert_eq!(session.target("row-0"), Some(first));
        assert!(session.target("row-4").is_some());
    }
}

/// The links hold the navigation choices of the plan they are emitted for: the tabs' bit
/// where a route is a tab, and the bar's where a node sets a navigation key, with a bar mode
/// or scroller or without. A plan with neither is emitted with no bit.
#[test]
fn the_links_hold_the_navigation_choices_of_their_plan() {
    let (tabs, bar) = (exact_core_plan::TABS, exact_core_plan::NATIVE_BAR);
    let mask = |source: &str| {
        let p = contract::compile(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        generated_mask(&Plan::decode(&p.encode()).unwrap()) & (tabs | bar)
    };
    let routed = |tab: &str, key: &str| {
        format!("routes nav\n  {tab}home \"/\"\n  {tab}cart \"/cart\"\n  notfound\ncomponent App\n  view\n    main{key}\n      text top(nav).url\n")
    };
    let key = " navigationKey=`${top(nav).id}`";
    assert_eq!(mask(&routed("", "")), 0);
    assert_eq!(mask(&routed("tab ", "")), tabs);
    assert_eq!(mask(&routed("", key)), bar);
    assert_eq!(mask(&routed("tab ", key)), tabs | bar);
    for set in ["", " navigationBar=\"none\"", " navigationScroll=\"body\""] {
        let page = format!(
            "component App\n  view\n    main navigationBack=\"back\"\n      view navigationKey=\"1\"{set}\n        scroll id=\"body\" height=40\n"
        );
        assert_eq!(mask(&page), bar, "{set}");
    }
    let plain = "component App\n  view\n    main\n      scroll id=\"body\" height=40\n";
    assert_eq!(mask(plain), 0);
}

/// Unlinked layout (`layout: None`) refuses any plan with nodes.
#[test]
fn unlinked_layout_refuses_any_plan_with_nodes() {
    let p = contract::compile(include_str!("fixtures/products/style.contract")).unwrap();
    let p = Plan::decode(&p.encode()).unwrap();
    let links = exact_core_plan::Links {
        layout: None,
        ..exact_core_link::DYNAMIC
    };
    let missing = links.admit(&p).unwrap().missing;
    assert_eq!(
        missing.get("layout.container-unlinked"),
        Some(&1),
        "{missing:?}"
    );
}

/// Kept rows are selected by a keyed region alone.
#[test]
fn only_a_keyed_plan_selects_kept_rows() {
    let cases = [
        (
            "branch",
            include_str!("fixtures/products/branch.contract"),
            include_str!("fixtures/products/branch.expr"),
            false,
        ),
        (
            "keyed",
            include_str!("fixtures/products/keyed.contract"),
            include_str!("fixtures/products/keyed.expr"),
            true,
        ),
        (
            "textgrid",
            include_str!("fixtures/products/textgrid.contract"),
            include_str!("fixtures/products/textgrid.expr"),
            false,
        ),
    ];
    for (name, source, fixture, keyed) in cases {
        let p = contract::compile(source).unwrap();
        let links = exact_core_link::emit(&p).unwrap();
        if let Some(dir) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.expr")),
                &links,
            )
            .unwrap();
        }
        assert_eq!(links, fixture, "{name}: regenerate the fixture");
        assert_eq!(
            links.contains("keyed_regions_with"),
            keyed,
            "{name}: {links}"
        );
    }
    let branch = contract::compile(cases[0].1).unwrap();
    let links = include!("fixtures/products/branch.expr");
    assert!(links.regions.is_some_and(|r| r.kept.is_none()));
    let mut s = exact_core_plan::boot_selected(
        &branch,
        7,
        Default::default(),
        "/",
        0.,
        links.in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
    assert_eq!(s.reader().node_at(1).unwrap().text, "shown");
    s.action(ActionsId(0), &[]).unwrap();
    assert!(s.reader().node_at(1).is_none());
    let keyed = contract::compile(cases[1].1).unwrap();
    let links = include!("fixtures/products/keyed.expr");
    assert!(links.regions.is_some_and(|r| r.kept.is_some()));
    let mut s = exact_core_plan::boot_selected(
        &keyed,
        7,
        Default::default(),
        "/",
        0.,
        links.in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
    s.action(ActionsId(0), &[]).unwrap();
    let reader = s.reader();
    assert!((0..4).any(|i| reader.node_at(i).is_some_and(|n| n.text == "c")));
}

/// The carried columns' link is named by a plan that sets a carried property and by no
/// other: every product fixture without one emits none, and a product built without the
/// link refuses the plan before boot.
#[test]
fn only_a_plan_with_a_carried_property_selects_the_columns() {
    let carried = include_str!("fixtures/products/carried.contract");
    let p = contract::compile(carried).unwrap();
    let links = exact_core_link::emit(&p).unwrap();
    if let Some(dir) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
        std::fs::write(std::path::Path::new(&dir).join("carried.expr"), &links).unwrap();
    }
    assert_eq!(
        links,
        include_str!("fixtures/products/carried.expr"),
        "regenerate the fixture"
    );
    assert!(links.contains("columns: Some(&exact_core_plan::COLUMNS)"));
    for (name, source) in [
        ("state", include_str!("fixtures/state.contract")),
        ("colour", include_str!("fixtures/colour.contract")),
        ("branch", include_str!("fixtures/products/branch.contract")),
        ("fetch", include_str!("fixtures/products/fetch.contract")),
        ("field", include_str!("fixtures/products/field.contract")),
        ("flex", include_str!("fixtures/products/flex.contract")),
        ("grid", include_str!("fixtures/products/grid.contract")),
        ("keyed", include_str!("fixtures/products/keyed.contract")),
        ("link", include_str!("fixtures/products/link.contract")),
        ("scroll", include_str!("fixtures/products/scroll.contract")),
        ("source", include_str!("fixtures/products/source.contract")),
        ("style", include_str!("fixtures/products/style.contract")),
        (
            "textgrid",
            include_str!("fixtures/products/textgrid.contract"),
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let emitted = exact_core_link::emit(&plan).unwrap();
        assert!(emitted.contains("columns: None"), "{name}: {emitted}");
    }
    // The product's own links boot the plan and hold the bound column.
    let links =
        include!("fixtures/products/carried.expr").in_column(exact_core_plan::StyleColumn::Web);
    let mut s = exact_core_plan::boot_selected(&p, 7, Default::default(), "/", 0., links).unwrap();
    let held = |s: &exact_core_plan::Session| {
        let node = s.reader().node_at(1).unwrap();
        format!("{:?}", node.properties.carried().unwrap().rows())
    };
    let before = held(&s);
    s.action(ActionsId(0), &[]).unwrap();
    assert_ne!(held(&s), before);
    // Without the link the plan is refused by its key.
    let unlinked = exact_core_plan::Links {
        columns: None,
        ..links
    };
    let missing: Vec<_> = unlinked.admit(&p).unwrap().missing.into_keys().collect();
    assert_eq!(
        missing,
        ["prop.accessibilityBusy", "prop.accessibilityKeyShortcuts"]
    );
    assert!(exact_core_plan::boot_selected(&p, 7, Default::default(), "/", 0., unlinked).is_err());
}

/// A navigation tab's panel in a plan that sets no carried property is admitted as it was
/// before the columns: the product is emitted with no column link, boots and mounts the
/// panel. The same panel beside a carried property is emitted with the panel link, and no
/// tablist naming it, is made at boot; a column link without the panels refuses it by its
/// key.
#[test]
fn a_tab_panel_without_a_carried_property_is_emitted_and_mounts() {
    let panel = |carried: &str| {
        let source = format!("component App\n  view\n    view navigationKey=\"k\" navigationBack=\"back\"\n      view role=\"tabpanel\"{carried}\n        text \"panel\"\n");
        contract::compile(&source).unwrap()
    };
    let shown = |s: &exact_core_plan::Session| {
        let reader = s.reader();
        (0..reader.len()).any(|i| reader.node_at(i).is_some_and(|n| n.text == "panel"))
    };
    let plain = panel("");
    assert!(!exact_core_plan::needs_columns(&plain));
    let missing = exact_core_link::admit(&plain).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    let links = exact_core_link::emit(&plain).unwrap();
    assert!(links.contains("columns: None"), "{links}");
    let links = exact_core_plan::Links {
        columns: None,
        ..exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web)
    };
    let s = exact_core_plan::boot_selected(&plain, 7, Default::default(), "/", 0., links).unwrap();
    assert!(shown(&s));
    let carried = panel(" aria-busy=true");
    assert!(exact_core_plan::needs_columns(&carried));
    let missing = exact_core_link::admit(&carried).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    let emitted = exact_core_link::emit(&carried).unwrap();
    assert!(
        emitted.contains("columns: Some(&exact_core_plan::TAB_COLUMNS)"),
        "{emitted}"
    );
    let links = exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web);
    let s =
        exact_core_plan::boot_selected(&carried, 7, Default::default(), "/", 0., links).unwrap();
    assert!(shown(&s));
    let unlinked = exact_core_plan::Links {
        columns: Some(&exact_core_plan::COLUMNS),
        ..links
    };
    let missing = unlinked.admit(&carried).unwrap().missing;
    let keys: Vec<_> = missing.keys().map(String::as_str).collect();
    assert_eq!(keys, ["navigation.tab-panel"]);
    assert!(
        exact_core_plan::boot_selected(&carried, 7, Default::default(), "/", 0., unlinked).is_err()
    );
}

#[test]
fn data_roots_follow_the_instructions_the_plan_can_run() {
    let inputs = [
        (
            "source",
            include_str!("fixtures/products/source.contract"),
            "READS",
        ),
        (
            "fetch",
            include_str!("fixtures/products/fetch.contract"),
            "READS",
        ),
        (
            "send",
            include_str!("fixtures/products/send.contract"),
            "CALL_SENDS",
        ),
    ];
    for (name, source, root) in inputs.into_iter().chain([(
        "queued",
        include_str!("fixtures/products/queued.contract"),
        "SCHEDULED_HTTP_SENDS",
    )]) {
        let p = contract::compile(source).unwrap();
        let links = exact_core_link::emit(&p).unwrap();
        assert!(links.contains(&format!("data: Some(exact_core_plan::{root})")));
        if let Some(dir) = std::env::var_os("EXACT_CORE_LINK_OUTPUT") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}.expr")),
                links,
            )
            .unwrap();
        }
    }
    let source = format!(
        "source read(n: number) as shape number\n  url \"https://source.example/answer\"\n\n{}",
        inputs[2].1
    );
    let http = exact_core_link::emit(&contract::compile(&source).unwrap()).unwrap();
    assert!(http.contains("data: Some(exact_core_plan::HTTP_SENDS)"));
}

#[test]
fn an_incompatible_data_link_refuses_a_send_before_the_action_can_run() {
    let plain = include_str!("fixtures/products/send.contract");
    let queued = include_str!("fixtures/products/queued.contract");
    for (source, link, key) in [
        (plain, exact_core_plan::READS, "send.unlinked"),
        (plain, exact_core_plan::HTTP_SENDS, "send.call-unlinked"),
        (
            queued,
            exact_core_plan::HTTP_SENDS,
            "send.schedule-unlinked",
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let links = exact_core_plan::Links {
            data: Some(link),
            ..exact_core_link::DYNAMIC.in_column(exact_core_plan::StyleColumn::Web)
        };
        let result = exact_core_plan::boot_selected(&plan, 7, Default::default(), "/", 0., links);
        assert!(
            result.err().as_deref().is_some_and(|s| s.contains(key)),
            "{key}"
        );
    }
}

#[test]
fn a_send_refuses_a_mismatched_wire_signature() {
    let plan = contract::compile(include_str!("fixtures/products/send.contract")).unwrap();
    let wrong = plan.slots[0].ty;
    assert_ne!(plan.sources[0].ty, wrong);
    for change_result in [true, false] {
        let mut p = plan.clone();
        if change_result {
            p.sources[0].ty = wrong;
        } else {
            p.sources[0].params.len = 0;
        }
        p.validate().unwrap();
        let missing = exact_core_link::admit(&p).unwrap().missing;
        assert_eq!(missing.get("send.signature"), Some(&1), "{missing:?}");
    }
}

#[path = "selected/resources.rs"]
mod resources;

/// What a metric column decides is emitted as an answer for each column that has one, and
/// none is taken from the column the building process shows: here a base length an author
/// names on a box. A base length on a corner, or chosen by state, has no place in the
/// links yet, and its plan is refused before a product is built.
/// The path of a delivered list, in the decoder, the regions and the session, is selected by
/// a plan with a keyed region that can match at the list's places, and by no other, and the
/// links name those regions and the resources they read; the regions are the plan's own, with
/// panels where it has them. No product holds the rule that decides it. Seed: the rule that
/// asks for a fetch and a keyed region anywhere in the plan selects it for each of the plans
/// that cannot use it.
#[test]
fn a_delivered_list_is_selected_by_a_plan_that_has_one() {
    let sources = "type Row = {\n  id: number,\n  title: string,\n}\nsource rows() -> Row[]:\n  url \"https://rows.example/rows\"\nsource count() -> number:\n  url \"https://rows.example/count\"\nsource part(id: number) -> Row[]:\n  url \"https://rows.example/{id}\"\n";
    let rooted = |routes: &str, state: &str, root: &str, view: &str| {
        let source = format!("{routes}{sources}component App\n{state}  view\n    {root}\n{view}");
        Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap()
    };
    let app = |routes: &str, state: &str, view: &str| rooted(routes, state, "column", view);
    let list = "  resource list = rows() as shape Row[] else empty()\n";
    let scalar = "  state items = [1, 2]\n  resource n = count() as shape number\n";
    let family = "  state ids = [1, 2]\n  resource parts = part(id) for id in ids as shape Row[]\n";
    let two = format!("{list}  resource more = rows() as shape Row[] else empty()\n");
    let rows = "      for item in list key=item.id\n        text item.title\n";
    let keyed = |key: &str| format!("      for item in list key={key}\n        text item.title\n");
    let unused = [
        (
            "a scalar beside a keyed region",
            app("", scalar, "      text `${n}`\n      for item in items key=item\n        text `${item}`\n"),
        ),
        (
            "a list no region reads",
            app("", &format!("{list}  state items = [1, 2]\n"), "      text `${list.length}`\n      for item in items key=item\n        text `${item}`\n"),
        ),
        (
            "a subject computed from the list",
            app("", list, "      for item in list.filter(i => i.id > 0) key=item.id\n        text item.title\n"),
        ),
        (
            "a branch that asks the list",
            app("", list, "      if list.length > 0\n        text \"some\"\n      for item in [1, 2] key=item\n        text `${item}`\n"),
        ),
        (
            "a family's members",
            app("", family, "      for part in parts key=part.length\n        text `${part.length}`\n"),
        ),
        (
            "a key that branches",
            app("", list, &keyed("(item.id > 5 ? item.id : 0 - item.id)")),
        ),
        (
            "a key that reads the list",
            app("", list, &keyed("(item.id + list.length)")),
        ),
        (
            "a region whose rows are not kept",
            app("", list, &format!("{rows}      for n in [1, 2] key=n\n        text `${{n}}`\n")),
        ),
    ];
    let given = "type Row = {\n  id: number,\n  title: string,\n}\ncomponent App:\n  resource list = rows() as shape Row[] else empty()\n  view:\n    column:\n      for item in list key=item.id:\n        text item.title\n";
    let given = Plan::decode(&contract::compile(given).unwrap().encode()).unwrap();
    let selected = |p: &Plan| {
        let links = exact_core_link::emit(p).unwrap();
        let mask = links.split("property_mask: ").nth(1).unwrap();
        let mask: u32 = mask.split(',').next().unwrap().parse().unwrap();
        let named = |call: &str| Some(links.split(call).nth(1)?.split(')').next()?.to_owned());
        assert!(
            !links.contains("delivered_regions"),
            "a product decides nothing"
        );
        (
            mask & exact_core_plan::DELIVERED != 0,
            named("|_, resource| matches!(resource, "),
            links.split("|_, region| match region { ").nth(1).map(|at| {
                let arms = at.split("_ => None").next().unwrap();
                (arms.to_owned(), links.contains("delivered_tabs("))
            }),
            links.contains("exact_core_plan::tab_regions_without_windows::"),
        )
    };
    for (name, plan) in &unused {
        assert_eq!(selected(plan), (false, None, None, false), "{name}");
        assert!(!exact_core_plan::delivers(plan), "{name}");
        let anywhere = !plan.fetches.is_empty() && !plan.regions.is_empty();
        assert!(anywhere, "{name}: the seeded rule selects it");
    }
    // A list no declared source answers, whose decoder is not this one.
    assert_eq!(selected(&given), (false, None, None, false), "a given list");
    let chosen = |resources: &str, arms: &str, tabs: bool| {
        let arms = Some((arms.to_owned(), tabs));
        (true, Some(resources.to_owned()), arms, tabs)
    };
    let panels = "routes nav\n  tab t0 \"/\"\n  tab t1 \"/t1\"\n  notfound\n";
    let plain = app("", list, rows);
    assert_eq!(selected(&plain), chosen("0", "0 => Some(0), ", false));
    let window = app(
        "",
        &format!("  state shown = true\n{list}"),
        r#"      if shown
        list listStyle="none" virtualized=true estimated-item-height=24 height=96 width=120
          for item in list key=item.id
            text item.title height=24
"#,
    );
    assert_eq!(selected(&window), chosen("0", "1 => Some(0), ", false));
    let computed = app("", list, &keyed("`k${max(item.id, 2)}`"));
    assert_eq!(selected(&computed), chosen("0", "0 => Some(0), ", false));
    let routed = app(panels, list, rows);
    assert_eq!(
        selected(&routed),
        chosen("0", "0 => Some(0), ", false),
        "no panel"
    );
    // Two resources of one source, each in a kept region, whose one key can use the places:
    // its resource alone asks.
    let nest = |keys: [&str; 2]| {
        let [first, second] = keys;
        app("", &two, &format!("      for n in [1, 2] key=n\n        column\n          for item in list key={first}\n            text item.title\n        column\n          for item in more key={second}\n            text item.title\n"))
    };
    let branching = "(item.id > 5 ? item.id : 0 - item.id)";
    assert_eq!(
        selected(&nest(["item.id", branching])),
        chosen("0", "1 => Some(0), ", false)
    );
    assert_eq!(
        selected(&nest([branching, "item.id"])),
        chosen("1", "2 => Some(1), ", false)
    );
    let both = chosen("0 | 1", "1 => Some(0), 2 => Some(1), ", false);
    assert_eq!(selected(&nest(["item.id", "item.id"])), both);
    let stack = "main navigationKey=`${top(nav).id}` navigationBack=\"back\" position=\"relative\"";
    let pick = format!("{list}  action pick(name: string)\n    nav = select(nav, name)\n");
    let tabbed = |inner: &[&str]| {
        let lines = [
            "      row role=\"tablist\"",
            "        button role=\"tab\" aria-controls=\"panel-t0\" aria-selected=(nav.tab == \"t0\") press=pick(\"t0\")",
            "          text \"0\"",
            "        button role=\"tab\" aria-controls=\"panel-t1\" aria-selected=(nav.tab == \"t1\") press=pick(\"t1\")",
            "          text \"1\"",
            "      for tab in nav.tabs key=tab.name",
            "        column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`",
        ];
        let view = [&lines[..], inner, &[""]].concat().join("\n");
        rooted(panels, &pick, stack, &view)
    };
    // A region reached through a panel is made with the panel's occurrence, shown or not, so
    // none is named: not one that is the only content of a node in the panel. Seed: the same
    // node beside the panel, in the row that holds both, is named, and its resource asks.
    let inner = [
        "          column",
        "            for item in list key=item.id",
        "              text item.title",
    ];
    let reached = (false, None, None, true);
    assert_eq!(selected(&tabbed(&inner)), reached, "a panel's column");
    let deeper = [
        "          column",
        "            column",
        "              for item in list key=item.id",
        "                text item.title",
    ];
    assert_eq!(selected(&tabbed(&deeper)), reached, "a column in it");
    let twice = [
        "          column",
        "            for n in [1, 2] key=n",
        "              column",
        "                for item in list key=item.id",
        "                  text item.title",
    ];
    assert_eq!(selected(&tabbed(&twice)), reached, "a row in it");
    let beside = [
        "          text tab.name",
        "        column",
        "          for item in list key=item.id",
        "            text item.title",
    ];
    let (mask, resources, arms, tabs) = selected(&tabbed(&beside));
    assert_eq!(
        (mask, resources, tabs),
        (true, Some("0".to_owned()), true),
        "panels"
    );
    let (arms, by_tabs) = arms.expect("the region");
    assert!(arms.ends_with("=> Some(0), ") && by_tabs, "{arms}");
    let unkept = tabbed(&[
        "          for item in list key=item.id",
        "            text item.title",
    ]);
    assert_eq!(
        selected(&unkept),
        (false, None, None, true),
        "the arm's root"
    );
    // A virtual list is retained independently, including when its port is the panel.
    let written = |role: &str| {
        let panel = format!("      list virtualized=true height=384 estimated-item-height=48{role}\n        for item in list key=item.id\n          row height=48\n            text item.title\n");
        rooted(panels, &pick, stack, &panel)
    };
    let shown = written(" role=\"tabpanel\" id=\"panel-t0\"");
    assert_eq!(
        selected(&shown),
        (
            true,
            Some("0".into()),
            Some(("0 => Some(0), ".into(), true)),
            false
        ),
        "a panel that owns a retained window"
    );
    assert_eq!(selected(&written("")), chosen("0", "0 => Some(0), ", false));
}

/// A served collection with a mapped field and a two-field key is off the path of a delivered
/// list. Its window's subject is no resource, so no region of its plan matches at places and
/// nothing is selected; its reply is asked for by the collection's own engine, under no
/// capability of a session, and decoded with no held list, so every row is built anew and the
/// answer is the list, which names no place. The window is matched whole. Seeds: the rule that
/// asks for a fetch and a keyed region takes the plan, and the same two fields key a fetched
/// list that is matched at places.
#[test]
fn a_served_collection_with_a_mapped_field_and_two_key_fields_names_no_place() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/served_two_key.contract");
    let compiled = contract::compile_path_collection_mapped(&path).unwrap();
    let declaration = compiled.plan.declaration();
    assert!(declaration.has_mapped_fields() && declaration.has_composite_key());
    assert_eq!(
        exact_core_link::emit_collection(&compiled.plan),
        "exact_engine_origin::CollectionLinks::FLAT.with_mapped_fields().with_composite_window()"
    );
    let plan = compiled.plan.plan();
    assert_eq!(exact_core_plan::delivered_regions(plan), []);
    assert!(!plan.fetches.is_empty() && !plan.regions.is_empty(), "seed");
    // The same rows as a fetched list, with the same two fields for a key.
    let fetched = "type Product = {\n  org: string,\n  id: number,\n  title: string,\n}\nsource products() -> Product[]:\n  url \"https://products.example/items\"\ncomponent Products:\n  resource items = products() as shape Product[] else empty()\n  view:\n    column:\n      list virtualized=true height=384 estimated-item-height=48 testId=\"items\":\n        for item in items key=`${item.org}:${item.id}`:\n          row height=48:\n            text item.title\n";
    let fetched = contract::compile(fetched).unwrap();
    assert_eq!(exact_core_plan::delivered_regions(&fetched), [(0, 0)]);
    let links = exact_core_link::emit(plan).unwrap();
    for name in ["delivering(", "listing(", "listed("] {
        assert!(!links.contains(name), "{name}");
    }
    let served = declaration.served.as_ref().unwrap();
    let row = &plan.fetches[served.source.0 as usize];
    let ty = plan.sources[row.source.0 as usize].ty;
    let body = br#"[{"org":"a","id":1,"name":"one"},{"org":"b","id":1,"name":"two"}]"#;
    let decode = || {
        let (value, _) =
            exact_core_fetch::decode_bound_mapped(plan, row, ty, &served.field_pointers, body);
        match value {
            Some(Ok(Value::List(rows))) => rows,
            other => panic!("the reply's list, beside no place: {other:?}"),
        }
    };
    let (first, second) = (decode(), decode());
    assert_eq!(first, second);
    for (a, b) in first.iter().zip(second.iter()) {
        let (Value::Record(a), Value::Record(b)) = (a, b) else {
            panic!("a record");
        };
        assert!(!exact_plan::Items::ptr_eq(a, b), "a row no list shares");
    }
    // A session of the plan issues no request, so no reply of the collection is decoded or
    // delivered by one.
    let links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
    let mut s =
        exact_core_plan::boot_selected(plan, 7, Default::default(), "/", 0., links).unwrap();
    assert!(s.take_http().is_empty());
}

/// The links of `fixtures/delivered.contract`, whose region's subject is a resource read
/// whole and whose key is its index, with the subject and the key named beside it.
const DELIVERED: exact_core_plan::Links = include!("fixtures/delivered.expr");

/// The texts of the rows a plan shows after each of two lists is delivered, under `links`.
fn delivered_rows(
    plan: &Plan,
    links: exact_core_plan::Links,
    lists: [&str; 2],
) -> Result<Vec<String>, String> {
    let links = links.in_column(exact_core_plan::StyleColumn::Web);
    let mut s = exact_core_plan::boot_linked::<true, { DELIVERED.selection() }>(
        plan,
        7,
        Default::default(),
        "/",
        0.,
        links,
    )?;
    for (turn, list) in lists.into_iter().enumerate() {
        if turn > 0 {
            s.action(ActionsId(0), &[]).unwrap();
        }
        let cap = s.take_http().pop().expect("a request").capability;
        let list = s.decode_http(cap, list.as_bytes());
        s.settle_answer(cap, list).unwrap();
        while let Some(revision) = s.take_revision() {
            s.acknowledge(revision.epoch).unwrap();
        }
    }
    let reader = s.reader();
    let rows = reader.child_order(s.target("rows").unwrap());
    let text = |at| reader.get(rows.get(at).unwrap()).unwrap().text.try_string();
    Ok((0..rows.len()).map(|at| text(at).unwrap()).collect())
}

/// A product's links name its delivered regions by number, with the subject and the key each
/// has in the product's plan. A plan loaded later by the same links whose region of that
/// number has another is refused by name, though each of its bodies is linked: matching at
/// places would keep a row its own subject leaves out. One with no region is admitted, and so
/// is the product's own. Seed: the same links without that check show the stale row.
#[test]
fn a_delivered_region_of_another_subject_or_key_is_refused() {
    let source = include_str!("fixtures/delivered.contract");
    let compiled = |source: &str| {
        let plan = contract::compile(source).unwrap();
        Plan::decode(&plan.encode()).unwrap()
    };
    let own = compiled(source);
    assert_eq!(exact_core_plan::delivered_regions(&own), [(0, 0)]);
    let lists = ["[1]", "[-1]"];
    let header = "for x, i in xs key=i";
    assert_eq!(source.matches(header).count(), 1);
    let filtered = source.replace(header, "for x, i in xs.filter(x => x > 0) key=i");
    let keyed = source.replace(header, "for x, i in xs key=`${x}`");
    let refusal = "regions.delivered-unlinked";
    for (name, other, rows) in [("subject", &filtered, vec![]), ("key", &keyed, vec!["-1"])] {
        match delivered_rows(&compiled(other), DELIVERED, lists) {
            Err(refused) => assert!(refused.contains(refusal), "{name}: {refused}"),
            Ok(shown) => {
                assert_eq!(shown, rows, "{name}: the rows shown");
                panic!("{name}: the plan is not refused");
            }
        }
    }
    assert_eq!(delivered_rows(&own, DELIVERED, lists).unwrap(), ["-1"]);
    let links = exact_core_link::emit(&own).unwrap();
    assert_eq!(links, include_str!("fixtures/delivered.expr"));
    let (head, rows) = source.split_once("        for x").unwrap();
    assert!(rows.ends_with("text `${x}`\n"));
    let none = compiled(&format!("{head}        text `${{positive.length}}`\n"));
    assert!(none.regions.is_empty());
    assert_eq!(delivered_rows(&none, DELIVERED, lists).unwrap(), ["0"]);
    // A region the plan does not have is matched nowhere.
    assert!(exact_core_plan::delivered_interval(&own, &[(1, &[], &[])]).is_some());
    // Seed: the interval of any plan's regions, which checks none of them.
    let regions = DELIVERED.regions.unwrap();
    let unchecked = exact_core_plan::Links {
        regions: Some(exact_core_plan::RegionLinks {
            interval: exact_core_plan::KEYED_REGIONS.interval,
            ..regions
        }),
        ..DELIVERED
    };
    let stale = delivered_rows(&compiled(&filtered), unchecked, lists).unwrap();
    assert_eq!(stale, ["-1"], "the seed shows the stale row");
}

#[test]
fn grid_insets_and_native_tables_are_selected_by_use() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps");
    for app in ["hello", "notes"] {
        let plan = contract::compile_path(&root.join(app).join("app.contract")).unwrap();
        let generated = exact_core_link::emit(&plan).unwrap();
        for entry in [
            "driver_grid",
            "templates::install",
            "enable_insets",
            "NativeTables::select",
        ] {
            assert!(!generated.contains(entry), "{app} selected {entry}");
        }
    }

    let grid = contract::compile(
        "component App\n  view\n    view display=\"grid\" grid-template-columns=\"minmax(0, 1fr) 2fr\"\n      view height=18\n",
    )
    .unwrap();
    let generated = exact_core_link::emit(&grid).unwrap();
    assert!(generated.contains("templates::install"));
    assert!(generated.contains("driver_grid_without_inline"));
    assert!(!generated.contains("enable_insets"));

    let inset = contract::compile(
        "component App\n  view\n    view padding-top=\"env(safe-area-inset-top)\"\n      view height=18\n",
    )
    .unwrap();
    let generated = exact_core_link::emit(&inset).unwrap();
    assert!(generated.contains("enable_insets"));
    assert!(!generated.contains("templates::install"));
    let mut unlinked = exact_core_link::DYNAMIC;
    let mut styles = *unlinked.styles.unwrap();
    styles.insets = None;
    unlinked.styles = Some(Box::leak(Box::new(styles)));
    let missing = unlinked.admit(&inset).unwrap().missing;
    assert!(
        !missing.is_empty(),
        "refuse an inset declaration before boot"
    );

    if cfg!(exact_native) {
        for (markup, bit) in [
            ("input aria-label=\"Name\" enterkeyhint=\"next\"", 1),
            ("main viewport-fit=\"cover\"", 2),
            ("view opacity=0.5", 8),
            ("scroll height=100 scroll-snap-type=\"x mandatory\"", 64),
        ] {
            let plan =
                contract::compile(&format!("component App\n  view\n    {markup}\n")).unwrap();
            assert_eq!(exact_core_plan::native_tables::selection(&plan), bit);
            let generated = exact_core_link::emit(&plan).unwrap();
            assert!(
                generated.contains(&format!("NativeTables::select::<{bit}>")),
                "{markup}"
            );
            if bit == 8 {
                assert!(!exact_core_plan::needs_columns(&plan));
                assert!(generated.contains("columns: None"));
            }
        }
    }
}

#[test]
fn only_measurement_typography_selects_the_layout_payload() {
    for (property, attaches) in [
        ("", false),
        (" text-decoration-line=\"underline\"", false),
        (" letter-spacing=2", true),
        (" letter-spacing=\"0.125rem\"", true),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"sample\"{property}\n"
        ))
        .unwrap();
        let generated = exact_core_link::emit(&plan).unwrap();
        assert_eq!(generated.contains("BODY_READERS"), property.contains("rem"));
        assert_eq!(
            generated.contains("exact_core_layout::with_typography"),
            attaches
        );
        let mut links = exact_core_link::DYNAMIC;
        let mut styles = *links.styles.unwrap();
        styles.typography = None;
        links.styles = Some(Box::leak(Box::new(styles)));
        let admission = links.admit(&plan).unwrap();
        assert_eq!(
            admission.missing.contains_key("layout.typography-unlinked"),
            attaches
        );
    }
}

#[test]
fn review_standalone_translation_refuses_session_layout_operands() {
    for (style, operand) in [
        ("grid-template-columns=\"1fr 1fr\"", "grid template"),
        (
            "padding-top=\"env(safe-area-inset-top)\"",
            "safe-area inset",
        ),
        ("line-clamp=1", "measurement typography"),
        ("letter-spacing=2", "measurement typography"),
        ("white-space=\"nowrap\"", "measurement typography"),
        ("text-overflow=\"ellipsis\"", "measurement typography"),
    ] {
        let source = format!("component App\n  view\n    view {style}\n      text \"abc\"\n");
        let plan = contract::compile(&source).unwrap();
        assert!(
            exact_core_link::admit(&plan).unwrap().missing.is_empty(),
            "{style}"
        );
        let error = exact_core_link::translate(&plan, Default::default()).unwrap_err();
        assert!(
            error.contains(operand) && error.contains("use boot"),
            "{error}"
        );
        exact_core_link::boot(
            &plan,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
    }
}

#[test]
fn review_emitter_selects_styles_for_a_template_without_other_styles() {
    let plan =
        contract::compile("component App\n  view\n    view grid-template-columns=\"1fr 1fr\"\n")
            .unwrap();
    assert_eq!(plan.bindings.len(), 1);
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(links.contains("styles: Some"), "{links}");
    assert!(links.contains("templates::install"), "{links}");
}

#[test]
fn review_admission_refuses_dormant_safe_area_operands_without_their_link() {
    let mut unlinked = exact_core_link::DYNAMIC;
    let mut styles = *unlinked.styles.unwrap();
    styles.insets = None;
    unlinked.styles = Some(Box::leak(Box::new(styles)));
    for (setup, body) in [
        ("", "    view padding-top=(covered ? \"env(safe-area-inset-top)\" : \"0px\")\n"),
        ("  state items = [1, 2]\n", "    column\n      for item in items key=item\n        view padding-top=(covered ? \"env(safe-area-inset-top)\" : \"0px\")\n"),
    ] {
        let source = format!("component App\n  state covered = false\n{setup}  view\n{body}");
        let plan = contract::compile(&source).unwrap();
        assert!(exact_core_link::admit(&plan).unwrap().missing.is_empty(), "{source}");
        let missing = unlinked.admit(&plan).unwrap().missing;
        assert_eq!(missing.get("style.inset-unlinked"), Some(&1), "{source}\n{missing:?}");
    }
}

#[test]
fn review_constrained_static_root_retains_the_positioned_viewport_refusal() {
    for limit in [
        "max-width=100",
        "max-height=100",
        "min-width=500",
        "min-height=800",
    ] {
        let source = format!("component App\n  view\n    view width=\"100%\" height=\"100%\" {limit}\n      view position=\"absolute\" right=0 bottom=0 width=20 height=20\n");
        let plan = contract::compile(&source).unwrap();
        let missing = exact_core_link::admit(&plan).unwrap().missing;
        assert_eq!(
            missing.get("layout.positioned-viewport-geometry"),
            Some(&1),
            "{limit}: {missing:?}"
        );
    }
}

#[test]
fn review_computed_root_edge_retains_the_positioned_viewport_refusal() {
    // A root whose edge can change after mount cannot be proven to keep the viewport's
    // geometry; the same edge written as a fixed zero can.
    for (computed, fixed) in [
        ("margin-top=(wide ? 10 : 0)", "margin-top=0"),
        ("padding-left=(wide ? 8 : 0)", "padding-left=0"),
        ("border-top-width=(wide ? 2 : 0)", "border-top-width=0"),
        ("padding=(wide ? 4 : 0)", "padding=0"),
    ] {
        for (edge, refused) in [(computed, Some(&1)), (fixed, None)] {
            let source = format!("component App\n  state wide = false\n  view\n    view width=\"100%\" height=\"100%\" {edge}\n      view\n        view position=\"absolute\" right=0 bottom=0 width=20 height=20\n      text \"after\"\n");
            let plan = contract::compile(&source).unwrap();
            let missing = exact_core_link::admit(&plan).unwrap().missing;
            assert_eq!(
                missing.get("layout.positioned-viewport-geometry"),
                refused,
                "{edge}: {missing:?}"
            );
        }
    }
    // The root's only child is the absolute box: no sibling decides the refusal.
    for (edge, refused) in [
        ("margin-left=(wide ? 10 : 0)", Some(&1)),
        ("margin-left=0", None),
    ] {
        let source = format!("component App\n  state wide = false\n  view\n    view width=\"100%\" height=\"100%\" {edge}\n      view position=\"absolute\" right=0 bottom=0 width=20 height=20\n");
        let plan = contract::compile(&source).unwrap();
        let missing = exact_core_link::admit(&plan).unwrap().missing;
        assert_eq!(
            missing.get("layout.positioned-viewport-geometry"),
            refused,
            "direct child, {edge}: {missing:?}"
        );
    }
}

#[test]
fn hostless_text_measurement_honors_line_clamp() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::StyleColumn;
    for (clamp, height) in [(0, 128.), (1, 16.)] {
        let style = if clamp == 0 {
            String::new()
        } else {
            format!(" line-clamp={clamp}")
        };
        let source =
            format!("component App\n  view\n    text \"abcdefgh\" font-size=16 width=8{style}\n");
        let plan = contract::compile(&source).unwrap();
        let session = exact_core_link::boot(
            plan,
            7,
            Constraints::new(8 * 64, 256 * 64),
            StyleColumn::Web,
        )
        .unwrap();
        let row = session.reader().node_at(0).unwrap();
        let layout = session.core().layout_output(row.id).unwrap();
        assert_eq!(layout.rect.width, 8 * 64);
        assert_eq!(layout.rect.height, (height * 64.) as i32, "clamp {clamp}");
    }
}

#[test]
fn hostless_text_measurement_honors_nowrap_and_letter_spacing() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::StyleColumn;
    // Sixteen-pixel monospace advances eight pixels a character.
    for (style, width, height) in [
        ("", 8, 128),
        (" white-space=\"nowrap\"", 8, 16),
        (" white-space=\"pre\"", 8, 16),
        (" white-space=\"normal\"", 8, 128),
        ("", 32, 32),
        (" letter-spacing=8", 32, 64),
        (" letter-spacing=8 white-space=\"nowrap\"", 32, 16),
    ] {
        let source = format!(
            "component App\n  view\n    text \"abcdefgh\" font-size=16 width={width}{style}\n"
        );
        let plan = contract::compile(&source).unwrap();
        let session = exact_core_link::boot(
            plan,
            7,
            Constraints::new(64 * 64, 256 * 64),
            StyleColumn::Web,
        )
        .unwrap();
        let row = session.reader().node_at(0).unwrap();
        let layout = session.core().layout_output(row.id).unwrap();
        assert_eq!(layout.rect.width, width * 64, "{style}");
        assert_eq!(layout.rect.height, height * 64, "{style}");
    }
}

#[test]
fn rem_letter_spacing_tracks_the_root_below_a_fixed_font() {
    use exact_core::{layout_seam::Constraints, style_ir::BodyFont};
    use exact_core_plan::StyleColumn;
    let plan = contract::compile(
        r#"component App:
  state tight = true
  action toggle:
    tight = !tight
  view:
    column font-size=16 align-items="start" letter-spacing="0.125rem":
      text "ABCD" testId="root"
      text "ABCD" letter-spacing=(tight ? "-0.0625rem" : "2px") testId="choice"
      text "ABCD" letter-spacing="0.125em" testId="local"
"#,
    )
    .unwrap();
    let space = Constraints::new(320 * 64, 640 * 64);
    for column in [StyleColumn::Mac, StyleColumn::Ios, StyleColumn::Web] {
        let mut app = exact_core_link::boot(&plan, 1, space, column).unwrap();
        let root = app.reader().node_at(0).unwrap().id;
        for (size, choice) in [(16., -1.), (32., -2.), (24., 2.)] {
            if size == 24. {
                app.action(ActionsId(0), &[]).unwrap();
            }
            let body = BodyFont::from_points(size).unwrap();
            app.resize_session(&[root], space, body).unwrap();
            for (name, expected) in [("root", size / 8.), ("choice", choice), ("local", 2.)] {
                let id = app.target(name).unwrap();
                let row = app.core().computed_style(id).unwrap().typography();
                assert_eq!(f32::from_bits(row.spacing), expected, "{column:?} {name}");
                let width = app.core().layout_output(id).unwrap().rect.width;
                let expected_width = ((8. + expected) * 4. * 64.) as i32;
                assert_eq!(width, expected_width, "{column:?} {name} {size}");
            }
        }
    }
}

#[test]
fn hostless_nowrap_intrinsic_width_collapses_white_space() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::StyleColumn;
    // Sixteen-pixel monospace advances eight pixels a character. A row sizes its text at
    // the text's own max-content width, which no declared width replaces.
    for (text, width) in [("a b", 24), ("a   b", 24), ("  a    b  ", 24), ("ab", 16)] {
        let source = format!(
            "component App\n  view\n    row\n      text \"{text}\" font-size=16 white-space=\"nowrap\"\n"
        );
        let plan = contract::compile(&source).unwrap();
        let session = exact_core_link::boot(
            plan,
            7,
            Constraints::new(64 * 64, 256 * 64),
            StyleColumn::Web,
        )
        .unwrap();
        let reader = session.reader();
        let row = reader.node_at(1).unwrap();
        let layout = session.core().layout_output(row.id).unwrap();
        assert_eq!(layout.rect.width, width * 64, "{text:?}");
    }
}

/// Android builds without `exact_typography` unless the plan binds a style that needs it.
#[test]
fn a_style_only_a_typography_build_carries_selects_it_on_android() {
    let selects = |style: &str| {
        let source = format!("component App:\n  view:\n    text \"1\" {style}\n");
        exact_core_link::plan_uses_android_typography(&contract::compile(&source).unwrap())
    };
    for style in [
        "font-family=\"monospace\"",
        "font-style=\"italic\"",
        "font-variant-numeric=\"tabular-nums\"",
        "line-height=20",
    ] {
        assert!(selects(style), "{style} is dropped");
    }
    assert!(!selects("font-size=20 font-weight=600"));
}

#[test]
fn development_links_do_not_embed_app_operands_or_change_other_selections() {
    let app = |n: u32| {
        contract::compile(&format!(
            "component App:\n  state n = 0\n  action increment:\n    n = n + {n}\n  view:\n    button n.toString() press=increment\n"
        )).unwrap()
    };
    let first = app(1);
    let second = app(7);
    assert_ne!(
        exact_core_link::emit(&first).unwrap(),
        exact_core_link::emit(&second).unwrap()
    );
    for emit in [
        exact_core_link::emit_appkit_development,
        exact_core_link::emit_uikit_development,
    ] {
        let dev = emit(&first, false, false, false, false).unwrap();
        assert_eq!(dev, emit(&second, false, false, false, false).unwrap());
        assert!(dev.contains("body: exact_core_eval::lower"));
        assert!(dev.contains("opcodes: exact_core_eval::supports"));
    }
    let android = |p: &Plan| exact_core_link::emit_module_development(p, false, false).unwrap();
    assert_eq!(android(&first), android(&second));
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert_ne!(android(&first), android(&plain));
    assert!(!android(&plain).contains("body: exact_core_eval::lower"));
}
