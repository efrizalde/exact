use super::{admit, boot, compile};

const PORT: &str = r#"component App:
  state automatic = true
  state mode = "auto"
  action toggle:
    automatic = !automatic
  view:
    list listStyle="none" display="flex" flex-direction="row" width=100 height=40 overflow-x=(automatic ? "auto" : "scroll") overflow-y="hidden":
      view width=240 height=20 flex-shrink=0
"#;

#[test]
fn bound_scroll_overflow_requires_a_clipped_horizontal_port() {
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for (from, to) in [
        (r#""scroll""#, r#""visible""#),
        (r#""scroll""#, r#""clip""#),
        (r#""scroll""#, "mode"),
        (r#"overflow-y="hidden""#, r#"overflow-y="visible""#),
        (r#"flex-direction="row""#, r#"flex-direction="column""#),
        (r#"display="flex""#, r#"display="block""#),
        (r#"list listStyle="none""#, "view"),
    ] {
        let plan = compile(&PORT.replace(from, to));
        for links in [&exact_core_link::DYNAMIC, &controls] {
            let missing = links.admit(&plan).unwrap().missing;
            assert_eq!(
                missing.get("style-binding.computed"),
                Some(&1),
                "{to}: {missing:?}"
            );
        }
    }
    let derived = PORT
        .replace(r#"(automatic ? "auto" : "scroll")"#, "axis")
        .replace(
            "  action toggle:",
            "  derive axis = automatic ? \"auto\" : \"scroll\"\n  action toggle:",
        );
    for source in [
        derived,
        PORT.replace("list listStyle", "list navigationSplit=100 listStyle"),
    ] {
        let missing = admit(&compile(&source)).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{source}: {missing:?}"
        );
    }
    for (name, value) in [
        ("auto", "visible"),
        ("scroll", "hidden"),
        ("row", "column"),
        ("flex", "block"),
        ("hidden", "visible"),
    ] {
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(compile(PORT));
        builder.theme_token(name, "", value, 1, &[]);
        let missing = admit(&builder.finish().unwrap()).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{name}: {missing:?}"
        );
    }
    let mut late = compile(PORT);
    late.slots[0].late = true;
    let missing = admit(&late).unwrap().missing;
    assert_eq!(
        missing.get("style-binding.computed"),
        Some(&1),
        "{missing:?}"
    );
    let sibling = PORT
        .replace(
            "    list listStyle",
            "    view:\n      list flex-shrink=0 listStyle",
        )
        .replace("      view width", "        view width");
    let mut scoped = compile(&format!("{sibling}      if true:\n        view\n"));
    assert!(admit(&scoped).unwrap().missing.is_empty());
    scoped.slots[0].owner = Some(scoped.regions[0].arms.iter().next().unwrap());
    let wire = exact_plan::Plan::decode(&scoped.encode()).unwrap();
    let mut refused_ids = Vec::new();
    let missing = exact_core_link::DYNAMIC
        .admit_with_binding_sites(&wire, |id, key| {
            if key == "style-binding.computed" {
                refused_ids.push(wire.binding(id).id);
            }
        })
        .unwrap()
        .missing;
    assert_eq!(refused_ids, [exact_kernel_style::StyleId::OverflowX as u16]);
    assert_eq!(
        missing.get("style-binding.computed"),
        Some(&1),
        "{missing:?}"
    );
    let refused = exact_core_link::boot_at_with_facts(
        &wire,
        1,
        Default::default(),
        "/",
        0.0,
        exact_core_plan::StyleColumn::Web,
        None,
    )
    .err();
    assert!(
        refused
            .as_deref()
            .is_some_and(|s| s.contains("style-binding.computed")),
        "{refused:?}"
    );
    for port in [r#"list listStyle="none""#, "scroll"] {
        let plan = compile(&PORT.replace(r#"list listStyle="none""#, port));
        let missing = admit(&plan).unwrap().missing;
        assert!(missing.is_empty(), "{port}: {missing:?}");
        let links = exact_core_link::emit(&plan).unwrap();
        let lists = port != "scroll";
        assert!(
            links.contains(&format!("bound_clips::<{lists}>()")),
            "{port}"
        );
        let mut stripped = exact_core_link::DYNAMIC;
        stripped.clips = Some(exact_core_plan::CLIPS);
        let missing = stripped.admit(&plan).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
        let mut s = boot(
            &plan,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
        let id = s.reader().node_at(0).unwrap().id;
        assert_eq!(s.core().computed_style(id).unwrap().overflow, [3, 1]);
        for x in [2, 3] {
            s.action(exact_plan::ActionsId(0), &[]).unwrap();
            assert_eq!(s.core().computed_style(id).unwrap().overflow, [x, 1]);
        }
    }
}

#[test]
fn bound_scroll_overflow_requires_a_proven_eager_list_even_with_host_controls() {
    let mut plan = compile(&PORT.replace("list ", "list virtualized=false "));
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    let flag = plan
        .bindings
        .iter()
        .position(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_schema::PropId::Virtualized as u16
        })
        .unwrap();
    let computed = plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::OverflowX as u16
        })
        .unwrap()
        .expr;
    assert!(admit(&plan).unwrap().missing.is_empty());
    assert!(controls.admit(&plan).unwrap().missing.is_empty());
    // The compiler rejects computed overflow-x on a virtual list. Exercise the wire boundary too.
    for expr in [plan.slots[0].init, plan.slots[1].init, computed] {
        plan.bindings.to_mut()[flag].expr = expr;
        let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
        let missing = controls.admit(&wire).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
        let missing = admit(&wire).unwrap().missing;
        assert!(
            missing.contains_key("style-binding.computed"),
            "{missing:?}"
        );
    }
}

#[test]
fn bound_scroll_overflow_needs_an_explicit_hidden_y_axis() {
    use exact_kernel_style::StyleId;
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for port in [r#"list listStyle="none""#, "scroll"] {
        let mut plan = compile(&PORT.replace(r#"list listStyle="none""#, port));
        let y = plan
            .bindings
            .to_mut()
            .iter_mut()
            .find(|b| b.kind == exact_plan::BindingKind::Style && b.id == StyleId::OverflowY as u16)
            .unwrap();
        assert!(y.written);
        y.written = false;
        let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
        for links in [&exact_core_link::DYNAMIC, &controls] {
            let mut sites = Vec::new();
            let missing = links
                .admit_with_binding_sites(&wire, |id, key| {
                    if key == "style-binding.computed" {
                        sites.push(wire.binding(id).id);
                    }
                })
                .unwrap()
                .missing;
            assert_eq!(sites, [StyleId::OverflowX as u16], "{port}");
            assert_eq!(
                missing.get("style-binding.computed"),
                Some(&1),
                "{port}: {missing:?}"
            );
        }
    }
}

#[test]
fn bound_scroll_overflow_excludes_a_second_writer_with_host_controls() {
    use exact_kernel_style::StyleId;
    let mut plan = compile(PORT);
    let mut rows: Vec<_> = plan
        .nodes
        .get(0)
        .unwrap()
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .collect();
    let mut hidden = rows
        .iter()
        .find(|b| b.kind == exact_plan::BindingKind::Style && b.id == StyleId::OverflowY as u16)
        .copied()
        .unwrap();
    hidden.id = StyleId::OverflowX as u16;
    rows.push(hidden);
    plan.nodes.to_mut()[0].bindings = exact_plan::BindingsRange {
        start: plan.bindings.len() as u32,
        len: rows.len() as u32,
    };
    plan.bindings.to_mut().extend(rows);
    let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    let missing = controls.admit(&wire).unwrap().missing;
    assert_eq!(
        missing.get("style-binding.computed"),
        Some(&1),
        "{missing:?}"
    );
}

#[test]
fn bound_scroll_overflow_excludes_a_route_hold_slot() {
    let mut plan = compile(&format!(
        r#"routes nav:
  tab home "/"
  tab cart "/cart"
    when automatic else redirect home
  notfound

{PORT}"#
    ));
    assert!(admit(&plan).unwrap().missing.is_empty());
    let slot = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name).ends_with("automatic"))
        .unwrap();
    plan.route_guards[0].hold_slot = Some(exact_plan::SlotsId(slot as u32));
    let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let missing = admit(&wire).unwrap().missing;
    assert_eq!(
        missing.get("style-binding.computed"),
        Some(&1),
        "{missing:?}"
    );
}

#[test]
fn bound_scroll_overflow_needs_the_list_entry_for_list_ports() {
    use exact_core_plan::{Links, StyleColumn, CONTROLS, LISTS};

    const HOST: Links = Links {
        property_mask: exact_core_link::DYNAMIC.property_mask | CONTROLS,
        ..exact_core_link::DYNAMIC
    };
    let port = compile(PORT);
    let links = HOST.in_column(StyleColumn::Web);
    let stripped = Links {
        property_mask: HOST.property_mask & !LISTS,
        ..links
    };
    for missing in [
        links
            .admit_linked::<true, { HOST.selection() & !LISTS }>(&port)
            .unwrap()
            .missing,
        stripped.admit(&port).unwrap().missing,
    ] {
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
    }
    let scroll = compile(&PORT.replace(r#"list listStyle="none""#, "scroll"));
    assert!(stripped.admit(&scroll).unwrap().missing.is_empty());
}

#[test]
fn bound_scroll_overflow_needs_styles_even_with_host_controls() {
    use exact_core_plan::{Links, StyleColumn, CONTROLS};

    const HOST: Links = Links {
        styles: None,
        property_mask: exact_core_link::DYNAMIC.property_mask | CONTROLS,
        ..exact_core_link::DYNAMIC
    };
    let gaps = |source: &str| {
        HOST.in_column(StyleColumn::Web)
            .admit_linked::<true, { HOST.selection() }>(&compile(source))
            .unwrap()
            .missing
    };
    let literal = PORT.replace(r#"(automatic ? "auto" : "scroll")"#, r#""auto""#);
    assert!(gaps(&literal).is_empty());
    for source in [literal.as_str(), PORT] {
        let missing = HOST
            .in_column(StyleColumn::Web)
            .admit_linked::<true, { HOST.selection() & !CONTROLS }>(&compile(source))
            .unwrap()
            .missing;
        assert!(missing.contains_key("style.unlinked"), "{missing:?}");
    }
    for candidate in [PORT.to_owned(), PORT.replace(r#""scroll""#, r#""visible""#)] {
        let missing = gaps(&candidate);
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
    }
}

#[test]
fn bound_scroll_overflow_needs_a_left_to_right_scroll_range() {
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for port in [r#"list listStyle="none""#, "scroll"] {
        let source = PORT
            .replace(
                r#"    list listStyle="none""#,
                &format!("    column:\n      {port} flex-shrink=0"),
            )
            .replace("      view width", "        view width");
        let gaps = |plan: &exact_plan::Plan| {
            for links in [&exact_core_link::DYNAMIC, &controls] {
                let missing = links.admit(plan).unwrap().missing;
                assert_eq!(
                    missing.get("style-binding.computed"),
                    Some(&1),
                    "{port}: {missing:?}"
                );
            }
        };
        for direction in [r#""rtl""#, r#"(automatic ? "ltr" : "rtl")"#] {
            gaps(&compile(&source.replace(
                "display=",
                &format!("direction={direction} display="),
            )));
            gaps(&compile(&source.replace(
                "column:",
                &format!("column direction={direction}:"),
            )));
        }
        let reset = source
            .replace("column:", r#"column direction="rtl":"#)
            .replace("display=", r#"direction="ltr" display="#);
        let plan = compile(&reset);
        assert!(admit(&plan).unwrap().missing.is_empty());
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
        builder.theme_token("ltr", "", "rtl", 1, &[]);
        gaps(&builder.finish().unwrap());
    }
}

#[test]
fn bound_scroll_overflow_requires_start_alignment() {
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for port in [r#"list listStyle="none""#, "scroll"] {
        let row = PORT.replace(r#"list listStyle="none""#, port);
        let aligned =
            |at: &str| compile(&row.replace("display=", &format!("justify-content={at} display=")));
        for at in [
            r#""flex-end""#,
            r#""center""#,
            r#"(automatic ? "flex-start" : "flex-end")"#,
        ] {
            let plan = aligned(at);
            for links in [&exact_core_link::DYNAMIC, &controls] {
                let missing = links.admit(&plan).unwrap().missing;
                assert_eq!(
                    missing.get("style-binding.computed"),
                    Some(&1),
                    "{port} {at}: {missing:?}"
                );
            }
        }
        for at in [r#""flex-start""#, r#""normal""#, r#""start""#] {
            assert!(admit(&aligned(at)).unwrap().missing.is_empty(), "{at}");
        }
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(aligned(r#""flex-start""#));
        builder.theme_token("flex-start", "", "flex-end", 1, &[]);
        assert_eq!(
            admit(&builder.finish().unwrap())
                .unwrap()
                .missing
                .get("style-binding.computed"),
            Some(&1)
        );
    }
}

#[test]
fn bound_scroll_overflow_checks_direction_across_a_component_slot() {
    let fill = PORT
        .replace(
            r#"    list listStyle="none""#,
            "    column:\n      Wrapper():\n        view direction=\"ltr\"\n      Wrapper():\n        scroll flex-shrink=0",
        )
        .replace("      view width", "          view width");
    let source =
        format!("{fill}component Wrapper:\n  slot\n  view:\n    column:\n      children\n");
    let check = |source: &str| {
        let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
        assert!(plan
            .component_use_frames
            .iter()
            .any(|f| f.slot_arm.is_some()));
        admit(&plan).unwrap().missing
    };
    let rtl = source.replacen("    column:", r#"    column direction="rtl":"#, 1);
    assert_eq!(check(&rtl).get("style-binding.computed"), Some(&1));
    let reset = rtl.replace(
        "scroll flex-shrink=",
        r#"scroll direction="ltr" flex-shrink="#,
    );
    assert!(check(&reset).is_empty());
    let missing = check(&source);
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn bound_scroll_overflow_ignores_an_unrelated_list() {
    let mut mixed = PORT
        .replace(
            r#"    list listStyle="none""#,
            "    column:\n      scroll flex-shrink=0",
        )
        .replace("      view width", "        view width");
    mixed.push_str("      list listStyle=\"none\" width=100 height=40:\n        view height=20\n");
    let links = exact_core_link::emit(&compile(&mixed)).unwrap();
    assert!(links.contains("bound_clips::<false>()"));
}

#[test]
fn bound_scroll_overflow_ignores_unused_wire_bindings() {
    let mut plan = compile(PORT);
    let mut rows: Vec<_> = plan
        .node(exact_plan::NodesId(0))
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .collect();
    let x = rows
        .iter_mut()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::OverflowX as u16
        })
        .unwrap();
    x.expr = plan.slots[1].init;
    plan.nodes.to_mut()[0].bindings.start = plan.bindings.len() as u32;
    plan.bindings.to_mut().extend(rows);
    let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let links = exact_core_link::emit(&wire).unwrap();
    assert!(!links.contains("bound_clips"));
    const LITERALS: exact_core_plan::StyleUnit = exact_core_plan::StyleUnit {
        bind: None,
        paint: None,
        ..*exact_core_link::DYNAMIC.styles.unwrap()
    };
    const LINKS: exact_core_plan::Links = exact_core_plan::Links {
        styles: Some(&LITERALS),
        clips: Some(exact_core_plan::CLIPS),
        ..exact_core_link::DYNAMIC
    };
    assert_eq!(LINKS.selection() & exact_core_plan::BOUND_STYLE, 0);
    exact_core_plan::boot_linked::<true, { LINKS.selection() }>(
        &wire,
        1,
        Default::default(),
        "/",
        0.,
        LINKS.in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
    assert!(!links.contains("exact_core_plan::bind_style"));
    assert!(!links.contains(r#"Some("scroll")"#));
}

#[test]
fn bound_scroll_overflow_outside_a_plain_view_needs_no_style_links() {
    let mut plan = compile(&PORT.replace(r#"list listStyle="none""#, "view"));
    for node in plan.nodes.to_mut() {
        node.bindings.start = 0;
        node.bindings.len = 0;
    }
    plan.bindings.to_mut().retain(|b| {
        b.kind == exact_plan::BindingKind::Style
            && b.id == exact_kernel_style::StyleId::OverflowX as u16
    });
    assert_eq!(plan.bindings.len(), 1);
    let wire = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let emitted = exact_core_link::emit(&wire).unwrap();
    assert!(emitted.contains("styles: None"));
    assert!(!emitted.contains("bound_clips"));
    const PLAIN: exact_core_plan::Links = exact_core_plan::Links {
        styles: None,
        clips: None,
        ..exact_core_link::DYNAMIC
    };
    exact_core_plan::boot_linked::<true, { PLAIN.selection() }>(
        &wire,
        1,
        Default::default(),
        "/",
        0.,
        PLAIN.in_column(exact_core_plan::StyleColumn::Web),
    )
    .unwrap();
}

#[test]
fn bound_scroll_overflow_requires_frame_bounds_on_every_host() {
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for port in [r#"list listStyle="none""#, "scroll"] {
        let source = PORT.replace(r#"list listStyle="none""#, port);
        let reject = |candidate: &str| {
            let plan = compile(candidate);
            for links in [
                exact_core_link::DYNAMIC,
                controls,
                exact_core_link::terminal(),
            ] {
                let gaps = links.admit(&plan).unwrap().missing;
                assert_eq!(
                    gaps.get("style-binding.computed"),
                    Some(&1),
                    "{candidate}: {gaps:?}"
                );
            }
        };
        for style in [
            r#"id="results""#,
            r#"role="group""#,
            r#"position="relative""#,
            "padding-right=20",
            "padding-left=20",
            r#"border-style="solid""#,
            r#"-exact-safe-area-ignore="container left""#,
            "border-width=2",
            "padding-right=(automatic ? 0 : 20)",
        ] {
            reject(&source.replace("display=", &format!("{style} display=")));
        }
        for extra in [
            " margin-right=20",
            r#" transform="translateX(-20px)""#,
            " scale=2",
            r#" -exact-safe-area-ignore="container right""#,
            r#" popover="auto""#,
            r#" navigationKey="a""#,
            " navigationSplit=100",
            " margin=20",
            r#" translate="-20px 0""#,
            " margin-left=-20",
            " margin-right=(automatic ? 0 : 20)",
            r#" position="relative" left=-20"#,
            ":\n        view width=300 height=10",
            ":\n        if automatic:\n          view width=300 height=10",
        ] {
            reject(&source.replace("flex-shrink=0", &format!("flex-shrink=0{extra}")));
        }
        reject(&source.replace(
            "      view width",
            "      if automatic:\n        view width",
        ));
        let text = source
            .replace("display=", r#"testId="port" aria-label="Items" display="#)
            .replace("view width", r#"text "Label" width"#);
        let missing = admit(&compile(&text)).unwrap().missing;
        assert!(missing.is_empty(), "{text}: {missing:?}");
    }
}

#[test]
fn bound_scroll_overflow_checks_the_values_of_implicit_bindings() {
    use exact_kernel_style::StyleId;
    use exact_plan::{BindingKind, Plan};
    use exact_schema::PropId;

    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    let port = PORT.replace(r#"list listStyle="none""#, "scroll");
    let implied = |source: &str, kind, id| {
        let mut plan = compile(source);
        let row = plan
            .bindings
            .to_mut()
            .iter_mut()
            .find(|b| b.kind == kind && b.id == id && b.written)
            .unwrap();
        row.written = false;
        Plan::decode(&plan.encode()).unwrap()
    };
    let role = |site, word| {
        implied(
            &port.replace(site, &format!(r#"{site} role="{word}""#)),
            BindingKind::Prop,
            PropId::AccessibilityRole as u16,
        )
    };
    let position = |word| {
        implied(
            &port.replace(
                "scroll display",
                &format!(r#"scroll position="{word}" display"#),
            ),
            BindingKind::Style,
            StyleId::PositionType as u16,
        )
    };
    let relative = position("relative");
    for plan in [
        &relative,
        &compile(&PORT.replace("view width", "blockquote width")),
        &compile(&PORT.replace("view width", r#"p "Label" width"#)),
    ] {
        let missing = admit(plan).unwrap().missing;
        assert!(missing.is_empty(), "{missing:?}");
    }
    let mut themed = exact_plan::builder::PlanBuilder::from_plan(relative);
    themed.theme_token("relative", "", "absolute", 1, &[]);
    for (case, wire) in [
        ("port alert", role("scroll display=\"flex\"", "alertdialog")),
        ("leaf alert", role("view width=240", "alertdialog")),
        ("wrong node", role("view width=240", "list")),
        ("absolute", position("absolute")),
        ("themed", themed.finish().unwrap()),
    ] {
        for links in [&exact_core_link::DYNAMIC, &controls] {
            let missing = links.admit(&wire).unwrap().missing;
            assert_eq!(
                missing.get("style-binding.computed"),
                Some(&1),
                "{case}: {missing:?}"
            );
        }
    }
}

#[test]
fn bound_scroll_overflow_excludes_components_in_the_row_or_an_item() {
    let leaf = "      view width=240 height=20 flex-shrink=0";
    for items in [
        "      Cell()\n      Cell()".to_owned(),
        format!("{leaf}:\n        Cell()\n        Cell()"),
    ] {
        // The compiler inlines components directly under a scroll port.
        let row = PORT
            .replace(r#"list listStyle="none""#, "view")
            .replace(leaf, &items);
        let source = format!("{row}component Cell:\n  view:\n    view width=300 height=20\n");
        let mut plan = compile(&source);
        assert_eq!(plan.component_uses.len(), 2);
        plan.nodes.to_mut()[0].node_type = exact_schema::NodeType::ScrollView as u8;
        let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
        let missing = admit(&plan).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{source}: {missing:?}"
        );
    }
}

#[test]
fn bound_scroll_overflow_excludes_implicit_cell_insets() {
    for port in [r#"list listStyle="none""#, "scroll"] {
        for guard in ["", "      if automatic:\n  "] {
            let indent = if guard.is_empty() { "" } else { "  " };
            let nested = PORT
                .replace(
                    r#"    list listStyle="none""#,
                    &format!("    list height=120:\n{guard}      {port} flex-shrink=0"),
                )
                .replace("      view width", &format!("{indent}        view width"));
            let bare = nested.replace("list height=120", r#"list listStyle="none" height=120"#);
            let control = admit(&compile(&bare)).unwrap().missing;
            assert!(control.is_empty(), "{bare}: {control:?}");
            let plan = compile(&nested);
            let mut controls = exact_core_link::DYNAMIC;
            controls.property_mask |= exact_core_plan::CONTROLS;
            if port == "scroll" {
                controls.clips = Some(exact_core_plan::bound_clips::<false>());
                let unpadded = compile(&bare);
                assert!(controls.admit(&unpadded).unwrap().missing.is_empty());
                let mut stripped = controls;
                stripped.property_mask &= !exact_core_plan::LISTS;
                for row in [&plan, &unpadded] {
                    let missing = stripped.admit(row).unwrap().missing;
                    assert_eq!(
                        missing.get("style-binding.computed"),
                        Some(&1),
                        "{missing:?}"
                    );
                }
            }
            for links in [&exact_core_link::DYNAMIC, &controls] {
                let missing = links.admit(&plan).unwrap().missing;
                assert_eq!(
                    missing.get("style-binding.computed"),
                    Some(&1),
                    "{nested}: {missing:?}"
                );
            }
        }
    }
}

#[test]
fn bound_scroll_overflow_keeps_the_content_within_the_port_height() {
    let mut controls = exact_core_link::DYNAMIC;
    controls.property_mask |= exact_core_plan::CONTROLS;
    for port in [r#"list listStyle="none""#, "scroll"] {
        let source = PORT.replace(r#"list listStyle="none""#, port);
        let reject = |s: &str| {
            let plan = compile(s);
            for links in [
                exact_core_link::DYNAMIC,
                controls,
                exact_core_link::terminal(),
            ] {
                let missing = links.admit(&plan).unwrap().missing;
                assert_eq!(
                    missing.get("style-binding.computed"),
                    Some(&1),
                    "{s}: {missing:?}"
                );
            }
        };
        for size in [
            "height=0",
            "height=20.3",
            "height=80",
            "height=(automatic ? 20 : 80)",
            "height=20 min-height=80",
            "height=20 margin-top=25",
            "height=20 padding-bottom=25",
            "height=20 margin-bottom=-25",
            "",
        ] {
            reject(&source.replace("height=20", size));
        }
        for size in [
            "height=40.01",
            "height=40 max-height=10",
            "height=(automatic ? 40 : 10)",
            "height=40 flex-basis=12",
            "height=40 padding-top=30",
            "height=40 border-top-width=30",
            "",
        ] {
            reject(&source.replace("height=40", size));
        }
        let wrapping = source.replace("height=40", r#"height=40 flex-wrap="wrap""#);
        reject(&format!(
            "{wrapping}      view width=240 height=40 flex-shrink=0\n"
        ));
        let narrow = source
            .replace(
                &format!("    {port} display="),
                &format!("    column height=12:\n      {port} display="),
            )
            .replace("      view width", "        view width");
        reject(&narrow);
        let locked = narrow.replace("height=40", "height=40 flex-shrink=0");
        assert!(
            admit(&compile(&locked)).unwrap().missing.is_empty(),
            "{locked}"
        );
        // At y=0.625 a 1x host snaps this port to 39 while its content stays 39.625.
        reject(
            &locked
                .replace(
                    "column height=12:",
                    "column:\n      view height=0.625 flex-shrink=0",
                )
                .replace("height=40", "height=39.625")
                .replace("height=20", "height=39.625"),
        );
        // One layout unit above 2^18 px lies on the grid but rounds in f32.
        reject(
            &source
                .replace("height=40", "height=262145")
                .replace("height=20", "height=262144.015625"),
        );
        for height in ["40", "39.984375"] {
            let fits = source.replace("height=20", &format!("height={height}"));
            assert!(admit(&compile(&fits)).unwrap().missing.is_empty(), "{fits}");
        }
    }
}

#[test]
fn bound_scroll_overflow_keeps_invalid_literals_out_of_the_computed_path() {
    use exact_plan::{Code, Opcode, Plan};
    const PLAIN: exact_core_plan::Links = exact_core_plan::Links {
        styles: None,
        clips: None,
        ..exact_core_link::DYNAMIC
    };
    let mut plan = compile("component App:\n  view:\n    view width=1\n");
    assert_eq!(plan.bindings.len(), 1);
    plan.nodes.to_mut()[0].bindings.len = 0;
    plan.bindings.to_mut()[0].id = exact_kernel_style::StyleId::OverflowX as u16;
    for malformed in [true, false] {
        let mut plan = plan.clone();
        if malformed {
            let expr = plan.binding(exact_plan::BindingsId(0)).expr;
            let mut body = plan.code(expr).to_vec();
            assert_eq!(body.pop(), Some(Opcode::Return as u8));
            body.extend_from_within(..);
            body.push(Opcode::Return as u8);
            plan.bindings.to_mut()[0].expr = Code {
                offset: plan.code.len() as u32,
                len: body.len() as u32,
            };
            plan.code.to_mut().extend(body);
        }
        let wire = Plan::decode(&plan.encode()).unwrap();
        let key = if malformed {
            "expression.literal-shape"
        } else {
            "value.style.overflow_x"
        };
        let dynamic = admit(&wire).unwrap().missing;
        assert_eq!(dynamic.get(key), Some(&1), "{dynamic:?}");
        let plain = PLAIN
            .admit_linked::<true, { PLAIN.selection() }>(&wire)
            .unwrap()
            .missing;
        assert_eq!(plain.get("style.unlinked"), Some(&1), "{key}: {plain:?}");
        assert!(!exact_core_plan::bound_overflow(
            &wire,
            &wire.binding(exact_plan::BindingsId(0))
        ));
    }
}

#[test]
fn only_uikit_presents_authored_snap_stops() {
    use exact_core_plan::AdmissionHost::*;
    let plan = compile(
        r#"component App:
  view:
    scroll height=100 scroll-snap-type="x mandatory":
      view scroll-snap-align="start" scroll-snap-stop="always"
"#,
    );
    for host in [UIKit, AppKit, AndroidCanvas, Gtk, Portable] {
        let report = exact_core_link::DYNAMIC
            .admit_on(host, &plan, |_, _| {})
            .unwrap();
        let expected = (host != UIKit).then_some(&1);
        assert_eq!(
            report.missing.get("style.scroll_snap_stop"),
            expected,
            "{:?}",
            report.missing
        );
    }
}
