//! Native product-link emission and admission regressions for full `apps/shop`, closed explicit
//! `border-color` on iOS, and open scalar/corner style bindings (`P9`-verified against `hello`).

#[test]
fn closed_explicit_border_color_admits_without_current_color_and_seed_refuses() {
    let explicit = r##"component App
  state picked = false
  view
    view width=80 height=40 border-width=1 border-style="solid" border-color=(picked ? "#1C1B19" : "#E6E1D9")
"##;
    let plan = contract::compile(explicit).unwrap();
    let ios_links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Ios);
    let missing = ios_links.admit(&plan).unwrap().missing;
    assert!(
        !missing.contains_key("paint.border-current-colour"),
        "closed explicit border-color must not require currentColor on iOS: {missing:?}"
    );
    // W1 seed: if any arm evaluates to `currentcolor`, admission on iOS (`role_paint = false`)
    // must still surface `paint.border-current-colour`.
    let current = explicit.replace("\"#E6E1D9\"", "\"currentcolor\"");
    let seed_plan = contract::compile(&current).unwrap();
    let seed_missing = ios_links.admit(&seed_plan).unwrap().missing;
    assert_eq!(
        seed_missing.get("paint.border-current-colour"),
        Some(&1),
        "W1 seed arm with currentcolor must trigger paint.border-current-colour on iOS: {seed_missing:?}"
    );

    // Closed derive border-color overriding shorthand `border="1px solid"` admits on iOS.
    let via_derive = r##"component App
  state picked = false
  derive line = picked ? "#1C1B19" : "#E6E1D9"
  view
    view width=80 height=40 border="1px solid" border-color=line
"##;
    let derive_plan = contract::compile(via_derive).unwrap();
    let derive_missing = ios_links.admit(&derive_plan).unwrap().missing;
    assert!(
        !derive_missing.contains_key("paint.border-current-colour"),
        "border=\"1px solid\" overridden by closed-arm derive border-color must admit on iOS: {derive_missing:?}"
    );

    // Ternary choosing between two closed-arm derives (e.g. `region == "All" ? accent : border`)
    // must admit without `paint.border-current-colour` on literal-colour Apple hosts.
    let nested_derive = r##"component App
  state dark = false
  state active = true
  derive accent = dark ? "#60a5fa" : "#1d4ed8"
  derive border = dark ? "#2a3754" : "#e2e8f0"
  view
    button border-width=1 border-style="solid" border-color=(active ? accent : border) aria-label="Filter"
      text "All"
"##;
    let nested_plan = contract::compile(nested_derive).unwrap();
    let nested_missing = ios_links.admit(&nested_plan).unwrap().missing;
    assert!(
        !nested_missing.contains_key("paint.border-current-colour"),
        "ternary over closed-arm derives in border-color must admit without currentColor: {nested_missing:?}"
    );

    // W1 seed: `border="1px solid"` alone (without explicit border-color) must still refuse.
    let bare_shorthand = r##"component App
  view
    view width=80 height=40 border="1px solid"
"##;
    let bare_plan = contract::compile(bare_shorthand).unwrap();
    let bare_missing = ios_links.admit(&bare_plan).unwrap().missing;
    assert_eq!(
        bare_missing.get("paint.border-current-colour"),
        Some(&1),
        "bare border=\"1px solid\" with implicit currentcolor must refuse on iOS: {bare_missing:?}"
    );
    // Build-time literal-colour macOS emission (`literal_colours = true`) must also refuse bare
    // `border="1px solid"` at build time rather than waiting for runtime boot (`P13`), and must
    // admit the ternary-over-closed-derives plan cleanly.
    let mac_err =
        exact_core_link::emit_native_with_colours(&bare_plan, false, false, true, false, true)
            .unwrap_err();
    assert!(
        mac_err.contains("paint.border-current-colour"),
        "literal-colour build admission must catch paint.border-current-colour: {mac_err}"
    );
    exact_core_link::emit_native_with_colours(&nested_plan, false, false, true, false, true)
        .expect("literal-colour build admission must admit ternary over closed derives");

    // `rem` font sizes (`font-size="0.66rem"`) must admit cleanly across iOS and Web columns.
    let rem_font = "component App:\n  view:\n    text \"Small\" font-size=\"0.66rem\"\n";
    let rem_plan = contract::compile(rem_font).unwrap();
    let rem_missing = ios_links.admit(&rem_plan).unwrap().missing;
    assert!(
        rem_missing.is_empty(),
        "font-size=\"0.66rem\" must admit cleanly: {rem_missing:?}"
    );
}

#[test]
fn open_scalar_style_component_links_and_hello_stays_free_of_open_scalar_runtime() {
    let open_comp = r##"component App:
  state w = 40
  state h = 20
  state r = 8
  action grow:
    w = w + 10
    h = h + 4
    r = r + 2
  view:
    button(press=grow, aria-label="Grow"):
      view(width=w, height=h, border-radius=r, background-color="#EDE9E3")
"##;
    let plan = contract::compile(open_comp).unwrap();
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(
        links.contains("parse_scalar_open") && links.contains("bind_scalar_style"),
        "open scalar component must link scalar open binding helpers:\n{links}"
    );
    assert!(
        links.contains("dynamic_bound_with"),
        "open corner radius must link dynamic_bound_with:\n{links}"
    );
    let height = &plan
        .bindings
        .iter()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::Height as u16
        })
        .unwrap();
    let points = 220.0 - 7.0 / 3.0;
    let expected = exact_core::style_ir::StyleValue::Points((points as f32).to_bits());
    for value in [
        exact_plan::Value::Number(points),
        exact_plan::Value::str(&format!("{points}px")),
    ] {
        for parse in [
            exact_core_plan::parse_scalar_open,
            exact_core_link::parse_style,
        ] {
            assert!(
                matches!(parse(&plan, height, &value), Some(exact_core_plan::Declaration::Set(length)) if length == expected)
            );
        }
    }
    for invalid in [-0.25, f64::NAN, f64::INFINITY, f64::MAX] {
        assert!(exact_core_plan::parse_scalar_open(
            &plan,
            height,
            &exact_plan::Value::Number(invalid)
        )
        .is_none());
    }
    // P9 check: hello must not link open scalar helpers or native tables.
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    let hello_links = exact_core_link::emit_native(&hello, true, false, true, false).unwrap();
    assert!(
        !hello_links.contains("parse_scalar_open")
            && !hello_links.contains("bind_scalar_style")
            && !hello_links.contains("dynamic_bound_with")
            && hello_links.contains("native: None"),
        "hello must not pay for open scalar styles or native tables:\n{hello_links}"
    );
}

#[test]
fn shop_emits_native_tables_and_admits_with_zero_missing_constructs() {
    let shop_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/shop/app.contract");
    let plan = contract::compile_path(&shop_path).unwrap();
    let links = exact_core_link::emit_native(&plan, true, true, true, false).unwrap();
    assert!(
        links.contains(
            "native: Some(const { &exact_core_plan::native_tables::NativeTables::select::<"
        ),
        "apps/shop native links must select non-empty NativeTables"
    );
    assert!(
        links.contains("parse_scalar_open") && links.contains("bind_scalar_style"),
        "apps/shop must emit open scalar binding support for Skeleton"
    );
    let admission = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Ios)
        .admit(&plan)
        .unwrap();
    assert!(
        admission.missing.is_empty(),
        "apps/shop must admit with zero missing constructs: {:?}",
        admission.missing
    );
}

#[test]
fn plan_uses_material_distinguishes_static_none_from_active_and_dynamic_materials() {
    let compile = |body: &str| {
        let src = format!("component App\n{body}");
        contract::compile(&src).unwrap_or_else(|e| panic!("compile failed for `{src}`: {e}"))
    };

    // Statically cleared material ("none") does not select native material support.
    let explicit_none = compile(
        r#"  view
    column backgroundMaterial="none"
      text "Plain"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_material(&explicit_none),
        "static backgroundMaterial=\"none\" must not select material support"
    );

    // Closed ternary whose every arm is "none" is also statically inactive.
    let closed_all_none = compile(
        r#"  state flag = false
  view
    column backgroundMaterial=(flag ? "none" : "none")
      text "Plain"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_material(&closed_all_none),
        "closed backgroundMaterial with only \"none\" arms must not select material support"
    );

    // Active static material ("glass", "regular") selects material support.
    for mat in ["glass", "regular", "thin"] {
        let active = compile(&format!(
            "  view\n    column backgroundMaterial=\"{mat}\"\n      text \"Mat\"\n"
        ));
        assert!(
            exact_core_link::plan_uses_material(&active),
            "backgroundMaterial=\"{mat}\" must select material support"
        );
    }

    // Dynamic state-bound material (closed choice with one active arm, or open state) selects support.
    let dynamic_choice = compile(
        r#"  state on = false
  view
    column backgroundMaterial=(on ? "glass" : "none")
      text "Toggle"
"#,
    );
    assert!(
        exact_core_link::plan_uses_material(&dynamic_choice),
        "dynamic backgroundMaterial ternary with active arm must select material support"
    );

    let open_state = compile(
        r#"  state mat = "none"
  action setMat(v: string)
    mat = v
  view
    column backgroundMaterial=mat
      input value=mat input=setMat aria-label="Material"
"#,
    );
    assert!(
        exact_core_link::plan_uses_material(&open_state),
        "open state-bound backgroundMaterial must conservatively select material support"
    );

    // Active glassGroup, buttonStyle, glassInteractive=true, and -exact-glass-tint select support.
    let group_auto = compile(
        r#"  view
    row glassGroup="auto" gap=8
      text "Group"
"#,
    );
    assert!(exact_core_link::plan_uses_material(&group_auto));

    let group_zero = compile(
        r#"  view
    row glassGroup=0
      text "Group"
"#,
    );
    assert!(exact_core_link::plan_uses_material(&group_zero));

    let button_style = compile(
        r#"  action go
  view
    button "Go" appearance="auto" buttonStyle="glass" press=go
"#,
    );
    assert!(exact_core_link::plan_uses_material(&button_style));

    // Static glassInteractive=false without any active material stays inactive; true selects support.
    let inactive_interactive = compile(
        r#"  view
    box backgroundMaterial="none" glassInteractive=false
      text "Inactive"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_material(&inactive_interactive),
        "backgroundMaterial=\"none\" + glassInteractive=false must stay inactive"
    );

    let active_interactive = compile(
        r#"  view
    box backgroundMaterial="none" glassInteractive=true
      text "Active"
"#,
    );
    assert!(
        exact_core_link::plan_uses_material(&active_interactive),
        "glassInteractive=true must select material support"
    );

    let tinted = compile(
        r#"  view
    box backgroundMaterial="glass" -exact-glass-tint="rgba(232, 192, 99, 0.9)"
      text "Tint"
"#,
    );
    assert!(exact_core_link::plan_uses_material(&tinted));
}

#[test]
fn plan_uses_color_scheme_gates_only_color_scheme_bindings() {
    let compile = |body: &str| {
        let src = format!("component App\n{body}");
        contract::compile(&src).unwrap_or_else(|e| panic!("compile failed for `{src}`: {e}"))
    };
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_color_scheme(&hello));

    let accent_only = compile(
        r##"  view
    column accent-color="#0a84ff"
      text "AccentOnly"
"##,
    );
    assert!(
        !exact_core_link::plan_uses_color_scheme(&accent_only),
        "accent-color alone must not link color-scheme admission on Android"
    );

    let dark_scope = compile(
        r#"  view
    main color-scheme="dark"
      text "Dark"
"#,
    );
    assert!(exact_core_link::plan_uses_color_scheme(&dark_scope));

    let lexical_scope = compile(
        r#"  view:
    with style(color-scheme="dark"):
      column:
        text "Scoped"
"#,
    );
    assert!(exact_core_link::plan_uses_color_scheme(&lexical_scope));
}

#[test]
fn plan_uses_colour_roles_and_accent_color_gate_p9_strictly() {
    let compile = |body: &str| {
        let src = format!("component App\n{body}");
        contract::compile(&src).unwrap_or_else(|e| panic!("compile failed for `{src}`: {e}"))
    };
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let hello =
        contract::compile_path(&manifest_dir.join("../../apps/hello/app.contract")).unwrap();
    assert!(!exact_core_link::plan_uses_colour_roles(&hello));
    assert!(!exact_core_link::plan_uses_accent_color(&hello));

    let notes =
        contract::compile_path(&manifest_dir.join("../../apps/notes/app.contract")).unwrap();
    assert!(!exact_core_link::plan_uses_colour_roles(&notes));
    assert!(!exact_core_link::plan_uses_accent_color(&notes));

    let literal_hex = compile(
        r##"  state active = false
  view
    column background-color="#FFFFFF" border-width=1 border-style="solid" border-color=(active ? "#111111" : "#E6E1D9")
      text "Literal" color="light-dark(#1C1B19, #F5F5F7)"
"##,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&literal_hex),
        "literal hex and light-dark colours must not enable dynamic colours (P9)"
    );

    let role_bg = compile(
        r#"  view
    column background-color="Canvas"
      text "Role" color="-exact-secondary-label"
"#,
    );
    assert!(exact_core_link::plan_uses_colour_roles(&role_bg));
    assert!(!exact_core_link::plan_uses_accent_color(&role_bg));

    let dynamic_choice_role = compile(
        r##"  state hot = false
  view
    column background-color=(hot ? "AccentColor" : "#00000000")
      text "Choice"
"##,
    );
    assert!(exact_core_link::plan_uses_colour_roles(
        &dynamic_choice_role
    ));

    let accent_scope = compile(
        r##"  view
    column accent-color="light-dark(#a92d21, #ff9b90)"
      text "Branded"
"##,
    );
    assert!(exact_core_link::plan_uses_accent_color(&accent_scope));
    assert!(exact_core_link::plan_uses_colour_roles(&accent_scope));

    let uncoloured_border = compile(
        r#"  view
    column border-top-width=1 border-top-style="solid"
      text "Rule"
"#,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&uncoloured_border),
        "border without explicit side colour falls back to ColourRole::CanvasText"
    );

    let unset_border = compile(
        r##"  state active = false
  view
    column border-top-width=1 border-top-style="solid" border-top-color=(active ? "#112233" : "unset")
      text "Cleared"
"##,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&unset_border),
        "border colour that can evaluate to \"unset\" falls back to ColourRole::CanvasText"
    );

    let zero_border = compile(
        r#"  view
    column border-top-width=0 border-top-style="none"
      text "NoBorder"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&zero_border),
        "zero-width or border-style: none must not enable dynamic colours (P9)"
    );

    let zero_width_solid = compile(
        r#"  view
    column border-top-width=0 border-top-style="solid"
      text "ZeroSolid"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&zero_width_solid),
        "solid border with explicit zero width never draws (P9)"
    );

    let positive_width_none_style = compile(
        r#"  view
    column border-top-width=1 border-top-style="none"
      text "NoneStyle"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&positive_width_none_style),
        "border with explicit style=none never draws (P9)"
    );

    let shorthand_none = compile(
        r#"  view
    column border="none"
      text "ShorthandNone"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&shorthand_none),
        "border=\"none\" shorthand must not enable dynamic colours via currentcolor"
    );

    let derived_unset_border = compile(
        r##"  state active = false
  derive bc = active ? "#112233" : "unset"
  view
    column border-top-width=1 border-top-style="solid" border-top-color=bc
      text "DerivedUnset"
"##,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&derived_unset_border),
        "derived border colour with an unset arm falls back to ColourRole::CanvasText"
    );

    let inline_none_border = compile(
        r##"  state active = false
  view
    column border-top-width=1 border-top-style="solid" border-top-color=(active ? "#112233" : none)
      text "InlineNone"
"##,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&inline_none_border),
        "border colour with a none arm falls back to ColourRole::CanvasText"
    );

    let unparseable_border = compile(
        r##"  state active = false
  derive bc = active ? "#112233" : "not-a-colour"
  view
    column border-top-width=1 border-top-style="solid" border-top-color=bc
      text "Unparseable"
"##,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&unparseable_border),
        "unparseable border colour falls back to ColourRole::CanvasText"
    );

    // Compiler-emitted inset-grouped list metrics expand to semantic colour roles at runtime.
    let grouped_metric = compile(
        r#"  action act
    let _ = 1
  view
    list listStyle="inset-grouped"
      section
        button press=act
          text "Action"
"#,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&grouped_metric),
        "compiler-emitted grouped list metric colours must enable dynamic colours"
    );

    // Non-literal and sliced theme tokens defined in app.forma fail closed (`true`).
    let dir =
        std::env::temp_dir().join(format!("exact-core-link-theme-role-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma sample\n\naxes\n  mode = default | alt\n\ntheme\n  sample.card = Canvas\n  sample.sliced = #ffffff\n    when mode=alt: Canvas\n  sample.hex_sliced = #ffffff\n    when mode=alt: #222222\n  sample.bw = 0px\n    when mode=alt: 2px\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    column background-color=\"sample.card\"\n      text \"Hi\"\n",
    )
    .unwrap();
    let themed = contract::compile_path(&dir.join("app.contract")).unwrap();
    assert!(
        exact_core_link::plan_uses_colour_roles(&themed),
        "theme token resolving to a colour role must enable dynamic colours"
    );

    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    column background-color=\"sample.sliced\"\n      text \"Hi\"\n",
    )
    .unwrap();
    let sliced = contract::compile_path(&dir.join("app.contract")).unwrap();
    assert!(
        sliced
            .theme
            .iter()
            .any(|r| sliced.str(r.name) == "sample.sliced" && r.slices.len > 0),
        "fixture must emit a sliced colour theme row"
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&sliced),
        "sliced theme token with hex default and role alternate must fail closed"
    );

    // Nested sliced theme token inside light-dark(...) must also fail closed via recorded reads.
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    column background-color=\"light-dark(sample.hex_sliced, #000000)\"\n      text \"Hi\"\n",
    )
    .unwrap();
    let nested_sliced = contract::compile_path(&dir.join("app.contract")).unwrap();
    assert!(
        exact_core_link::plan_uses_colour_roles(&nested_sliced),
        "sliced theme token nested inside light-dark(...) must fail closed"
    );

    // Sliced length token with 0px default on uncoloured solid border must fail closed.
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    column border-top-width=\"sample.bw\" border-top-style=\"solid\"\n      text \"Hi\"\n",
    )
    .unwrap();
    let sliced_width = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        exact_core_link::plan_uses_colour_roles(&sliced_width),
        "sliced border-width token with 0px default and non-zero alternate must fail closed"
    );

    // Omitted or currentColor border on a node with provably literal text colour stays role-free (`P9`).
    let literal_current_border = compile(
        r##"  view
    column
      column color="#123456" border-top-width=1 border-top-style="solid"
        text "FixedCurrent"
      column color="light-dark(#111111, #EEEEEE)" border-top-width=1 border-top-style="solid" border-top-color="currentColor"
        text "PairedCurrent"
"##,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&literal_current_border),
        "currentColor or omitted border-color on literal/light-dark text colour needs no colour roles"
    );

    // Persisted and late state slots start outside authored choices (`P13`), so a literal initializer is open.
    let literal_state_bg = compile(
        r##"  state bg = "#112233"
  view
    column background-color=bg
      text "State"
"##,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&literal_state_bg),
        "non-persisted state with only literal initializer stays role-free"
    );
    let mut persisted_bg = literal_state_bg.clone();
    persisted_bg.slots[0].persist = true;
    assert!(
        exact_core_link::plan_uses_colour_roles(&persisted_bg),
        "persisted colour state must fail closed instead of assuming its literal initializer"
    );
    let mut late_bg = literal_state_bg;
    late_bg.slots[0].late = true;
    assert!(
        exact_core_link::plan_uses_colour_roles(&late_bg),
        "late colour state must fail closed instead of assuming its literal initializer"
    );

    // Inset border without a role colour uses fixed INSET_SHADES (`P9`); with a role colour it links roles.
    let inset_literal = compile(
        r#"  view
    column border-top-width=1 border-top-style="inset"
      text "Inset"
"#,
    );
    assert!(
        !exact_core_link::plan_uses_colour_roles(&inset_literal),
        "border-style=\"inset\" without a role colour uses fixed INSET_SHADES and needs no colour roles"
    );
    let inset_role = compile(
        r#"  view
    column border-top-width=1 border-top-style="inset" border-top-color="-exact-separator"
      text "InsetRole"
"#,
    );
    assert!(
        exact_core_link::plan_uses_colour_roles(&inset_role),
        "border-style=\"inset\" with a role border-color must enable dynamic colours"
    );

    // Later border-color binding overriding an earlier literal on the same node clears the literal
    // guarantee so a fallback to ColourRole::CanvasText is detected.
    let mut overridden = compile(
        r##"  view
    column border-top-width=1 border-top-style="solid" border-top-color="#112233"
      text "Overridden"
"##,
    );
    assert!(!exact_core_link::plan_uses_colour_roles(&overridden));
    let none_off = overridden.code.len() as u32;
    overridden.code.to_mut().extend_from_slice(&[
        exact_plan::Opcode::None as u8,
        exact_plan::Opcode::Return as u8,
    ]);
    let existing: Vec<_> = overridden
        .node(exact_plan::NodesId(0))
        .bindings
        .iter()
        .map(|bid| overridden.binding(bid))
        .collect();
    let new_start = overridden.bindings.len() as u32;
    overridden.bindings.to_mut().extend(existing);
    overridden.bindings.to_mut().push(exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: exact_kernel_style::StyleId::BorderColorTop as u16,
        expr: exact_plan::Code {
            offset: none_off,
            len: 2,
        },
        written: true,
    });
    let new_len = overridden.bindings.len() as u32 - new_start;
    let node0 = &mut overridden.nodes.to_mut()[0];
    node0.bindings.start = new_start;
    node0.bindings.len = new_len;
    let top_color_bindings = overridden
        .node(exact_plan::NodesId(0))
        .bindings
        .iter()
        .filter(|&bid| {
            let b = overridden.binding(bid);
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::BorderColorTop as u16
        })
        .count();
    assert_eq!(top_color_bindings, 2);
    assert!(
        exact_core_link::plan_uses_colour_roles(&overridden),
        "later border-color binding failing literal check must override earlier literal binding"
    );

    // Corpus check: shipping apps with semantic colour roles enable dynamic colours.
    for app in [
        "../../apps/shop/app.contract",
        "../../apps/caltrain/app.contract",
        "../../apps/plant-life/app.contract",
        "../../apps/duo-lab/app.contract",
        "../../android/hybrid/tests/fixtures/dynamic-colours-demo/app.contract",
    ] {
        let plan = contract::compile_path(&manifest_dir.join(app)).unwrap();
        assert!(
            exact_core_link::plan_uses_colour_roles(&plan),
            "{app} uses semantic colour roles and must select dynamic colours"
        );
    }
}

#[test]
fn ios_literal_admission_admits_hr_form_controls_textarea_rows_and_fixed_forma_tokens() {
    let dir = std::env::temp_dir().join(format!("exact-core-link-w3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma sample\n\ndials\n  accent: color = #2563eb\n  roundness: length = 12px in 4px..24px\n\ntheme\n  sample.accent = accent scheme=fixed\n  sample.radius = roundness\n  sample.ink = light-dark(#0f172a, #f8fafc)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        r#"component App:
  state checked = false
  state amount = 50
  state choice = "a"
  state note = ""
  action setChecked(v: bool):
    checked = v
  action setAmount(v: number):
    amount = v
  action setChoice(v: string):
    choice = v
  action setNote(v: string):
    note = v
  view:
    column width="100%" max-width="40rem" padding=16 gap=12 border-radius="sample.radius" color="sample.ink":
      text "Title" color="sample.accent"
      hr
      input type="checkbox" checked=checked change=setChecked aria-label="Done"
      input type="range" value=amount min=0 max=100 input=setAmount aria-label="Amount"
      select value=choice change=setChoice aria-label="Choice":
        option value="a" "Alpha"
        option value="b" "Beta"
      textarea value=note input=setNote rows=6 aria-label="Body"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    exact_core_link::admit_ios(&plan, false)
        .expect("bare hr, form controls, textarea rows, rem widths, and fixed Forma tokens must admit under iOS literal colours");

    // Verify textarea rows actually changes measured intrinsic height in CoreSession.
    let sess_two = exact_core_link::boot(
        contract::compile(
            "component App:\n  view:\n    textarea value=\"\" aria-label=\"A\" rows=2\n",
        )
        .unwrap(),
        1,
        exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Ios,
    )
    .unwrap();
    let sess_six = exact_core_link::boot(
        contract::compile(
            "component App:\n  view:\n    textarea value=\"\" aria-label=\"A\" rows=6\n",
        )
        .unwrap(),
        2,
        exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Ios,
    )
    .unwrap();
    let h2 = sess_two
        .reader()
        .node_at(0)
        .unwrap()
        .layout
        .unwrap()
        .rect
        .height;
    let h6 = sess_six
        .reader()
        .node_at(0)
        .unwrap()
        .layout
        .unwrap()
        .rect
        .height;
    assert!(h6 > h2 * 2, "rows=6 ({h6}) must exceed 2x rows=2 ({h2})");
}

#[test]
fn uikit_selects_only_the_declared_press_cues() {
    let src = r#"component App:
  state heavy = false
  view:
    button "Choose" -exact-press-haptic=CUE
"#;
    let compile = |cue: &str| contract::compile(&src.replace("CUE", cue)).unwrap();
    for first in ["impact-heavy", "selection"] {
        let plan = compile(&format!(r#"(heavy ? "{first}" : "selection")"#));
        let links = exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
        assert!(links.contains("PaintOp::press_haptic(1)"));
        let heavy = links.contains("PaintOp::press_haptic(5)");
        assert_eq!(heavy, first == "impact-heavy");
        assert!(exact_core_link::emit_appkit(&plan, false, false, true, false).is_err());
    }
    let quiet = compile(r#""none""#);
    let links = exact_core_link::emit_uikit(&quiet, false, false, false, false).unwrap();
    assert!(links.contains("native: None"));
}

#[test]
fn cross_platform_styles_admit_on_ios_and_transform_text() {
    let plan = contract::compile(
        r#"component App:
  view:
    column cursor="pointer" box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)" content-visibility="auto" contain-intrinsic-height="auto 320px":
      text "hello world" text-transform="uppercase"
      text "HELLO WORLD" text-transform="lowercase"
      text "hello world" text-transform="capitalize"
"#,
    )
    .unwrap();
    exact_core_link::admit_ios(&plan, false)
        .expect("cursor, box-shadow, text-transform, content-visibility, and contain-intrinsic-height must admit on iOS");
    assert!(exact_core_link::plan_uses_box_shadow(&plan));

    let none_shadow = contract::compile(
        "component App:\n  view:\n    box box-shadow=\"none\":\n      text \"plain\"\n",
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_box_shadow(&none_shadow));

    // Verify CoreSession computes text-transform styles and apply_text_transform transforms text.
    let session = exact_core_link::boot(
        plan,
        3,
        exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Ios,
    )
    .unwrap();
    let texts: Vec<_> = [(1, "hello world"), (2, "HELLO WORLD"), (3, "hello world")]
        .into_iter()
        .map(|(i, raw)| {
            let row = session.reader().node_at(i).unwrap();
            let style = session.core().computed_style(row.id).unwrap();
            exact_core::style_ir::apply_text_transform(raw, style.text_transform()).into_owned()
        })
        .collect();
    assert_eq!(texts, vec!["HELLO WORLD", "hello world", "Hello World"]);
}

#[test]
fn emit_matches_resolved_fixed_forma_token_literals_for_paint_and_linked_styles() {
    let dir =
        std::env::temp_dir().join(format!("exact-core-link-forma-emit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma sample\n\ndials\n  accent: color = #2563eb\n  roundness: length = 12px in 4px..24px\n\ntheme\n  sample.accent = accent scheme=fixed\n  sample.radius = roundness\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        r#"component App:
  view:
    column width="100%" padding=16 border-radius="sample.radius" background-color="sample.accent":
      text "Hello" color="sample.accent"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let resolved_accent = exact_core_plan::theme_fixed_literal(&plan, "sample.accent")
        .expect("sample.accent resolves to a fixed colour literal");
    let resolved_radius = exact_core_plan::theme_fixed_literal(&plan, "sample.radius")
        .expect("sample.radius resolves to a fixed length literal");
    assert_eq!(resolved_radius, "12px");

    let emitted = exact_core_link::emit(&plan).unwrap();
    assert!(
        emitted.contains("\"sample.accent\"") && emitted.contains(&format!("{resolved_accent:?}")),
        "emitted style parse arms must match both raw and resolved colour token values:\n{emitted}"
    );
    assert!(
        emitted.contains("\"sample.radius\"") && emitted.contains("\"12px\""),
        "emitted style parse arms must match both raw and resolved length token values:\n{emitted}"
    );

    let native_emitted =
        exact_core_link::emit_native_with_colours(&plan, true, false, true, false, true).unwrap();
    assert!(
        native_emitted.contains(&format!("{resolved_accent:?}"))
            && native_emitted.contains("\"12px\""),
        "emitted native literal-colour links must match resolved fixed Forma token values:\n{native_emitted}"
    );
}

#[test]
fn named_text_style_headline_publishes_semibold_scene_weight_and_scroll_flex_end_resolves() {
    // `font="-exact-headline"` must publish weight 600 in `scene_weight` while
    // `font="-exact-body"` stays regular (0) and explicit `font-weight=500` overrides.
    let src = r#"component App:
  view:
    column width="100%" height="100%":
      scroll flex=1 min-height=0:
        column min-height="100%" box-sizing="border-box" padding=16 gap=8 justify-content="flex-end" width="100%":
          text "Short line" font="-exact-headline"
          text "Body line" font="-exact-body"
          text "Medium line" font="-exact-headline" font-weight=500
          button:
            text "Button inside"
"#;
    let plan = contract::compile(src).unwrap();
    let session = exact_core_link::boot(
        plan,
        3,
        exact_core::layout_seam::Constraints::new(402 * 64, 800 * 64),
        exact_core_plan::StyleColumn::Ios,
    )
    .unwrap();
    let reader = session.reader();
    let headline = reader.node_at(3).unwrap();
    let body = reader.node_at(4).unwrap();
    let medium = reader.node_at(5).unwrap();
    for (node, weight) in [(headline.id, 600), (body.id, 0), (medium.id, 500)] {
        let style = session.core().computed_style(node).unwrap();
        assert_eq!(style.text.scene_weight(false), weight);
    }
    // Inside a bounded flex parent (`column height="100%" > scroll flex=1 min-height=0`),
    // `min-height="100%"` + `justify-content="flex-end"` places children near the bottom.
    assert!(
        headline.frame()[1] > 400.0,
        "justify-content=flex-end under bounded scroll should place content near bottom, got y={}",
        headline.frame()[1]
    );
}

#[test]
fn a_capped_body_size_tracks_the_host_below_a_fixed_size_parent() {
    for size in [
        r#""min(-exact-body, 19px)""#,
        r#"(on ? "min(19px, -exact-body)" : "14px")"#,
    ] {
        let src = format!("component App:\n  state on = true\n  view:\n    column font-size=12:\n      text \"Body\" font-size={size}\n");
        let plan = contract::compile(&src).unwrap();
        let links = exact_core_link::emit_native(&plan, false, false, false, false).unwrap();
        assert!(links.contains("NAMED_STYLES") && links.contains("CappedFont("));
        let space = exact_core::layout_seam::Constraints::new(402 * 64, 800 * 64);
        let mut session =
            exact_core_link::boot(plan, 1, space, exact_core_plan::StyleColumn::Ios).unwrap();
        let root = session.reader().node_at(0).unwrap().id;
        let text = session.reader().node_at(1).unwrap().id;
        for size in [24., 17.6] {
            let body = exact_core::style_ir::BodyFont::from_points(size).unwrap();
            session.resize_session(&[root], space, body).unwrap();
            let style = session.core().computed_style(text).unwrap();
            assert_eq!(style.text.size(style.font_size), size.min(19.));
        }
    }
}

#[test]
fn a_product_carries_an_answer_for_each_column_and_refuses_what_it_cannot() {
    let app = |sample: &str| {
        let source = format!(
            "component App\n  state wide = false\n  action widen\n    wide = !wide\n  view\n    column width=200\n      {sample}\n"
        );
        contract::compile(&source).unwrap()
    };
    let links = exact_core_link::emit(&app("view margin-left=\"space.xs\"")).unwrap();
    let row = exact_kernel_style::StyleId::MarginLeft as u16;
    for (column, points) in [
        ("Web", 4),
        ("Ios", 5),
        ("Mac", 6),
        ("Neutral", 4),
        ("Material", 4),
        ("Terminal", 0),
    ] {
        let arm = format!(
            "({row}, {column}) if b.written && v.as_str() == Some(\"space.xs\") => Some(Set(Length({}))),",
            points * 64
        );
        assert!(links.contains(&arm), "{arm}\n{links}");
    }
    assert_eq!(links.matches("space.xs").count(), 6, "{links}");
    // The dynamic loader's links for a column answer as that column's arm does.
    let plan = app("view margin-left=\"radius.md\"");
    let binding = plan
        .bindings
        .iter()
        .find(|b| b.kind == exact_plan::BindingKind::Style && b.id == row)
        .unwrap();
    use exact_core_plan::StyleColumn::*;
    let mut answers = Vec::new();
    for column in [Web, Ios, Mac, Neutral, Material, Terminal] {
        let named = exact_core_link::DYNAMIC.in_column(column);
        let answer = exact_core_plan::linked_literal(&plan, &binding, named);
        let own = exact_core_link::dynamic(column);
        assert_eq!(
            exact_core_plan::linked_literal(&plan, &binding, own),
            answer
        );
        if !answers.contains(&answer) {
            answers.push(answer);
        }
    }
    // The web's, the neutral and the Material columns give this length one value; the
    // iOS, Mac and terminal columns each give their own.
    assert_eq!(answers.len(), 4, "{answers:?}");
    assert!(!answers.contains(&None));
    let radius =
        app(r##"view width=40 height=40 border-radius="radius.md" background-color="#0000ff""##);
    let links = exact_core_link::emit(&radius).unwrap();
    assert_eq!(
        links
            .matches(r#"v.as_str() == Some("radius.md") => Some(Paint("#)
            .count(),
        4 * 6
    );
    let conditional = app(r#"view margin-left=(wide ? "space.xl" : "space.xs")"#);
    assert!(exact_core_link::emit(&conditional).is_err());
    let dynamic = exact_core_link::dynamic(exact_core_plan::StyleColumn::Mac);
    for plan in [radius, conditional] {
        assert!(dynamic.admit(&plan).unwrap().missing.is_empty());
    }
}

#[test]
fn transfer_html_is_linked_only_for_a_string_call() {
    let source = r#"component App:
  state name = "Bay"
  view:
    text `<p>${escapeHtml(name)}</p><img alt="${escapeHtml(name)}">`
"#;
    let plan = contract::compile(source).unwrap();
    let unchanged = contract::compile(&source.replace("escapeHtml(name)", "name")).unwrap();
    for native in [true, false] {
        let links = |plan| exact_core_link::emit_native(plan, false, false, native, false).unwrap();
        assert!(links(&plan).contains("calls::escape_html"));
        assert!(!links(&unchanged).contains("calls::escape_html"));
    }
    for bad in ["escapeHtml(1)", "escapeHtml()", "escapeHtml(name, name)"] {
        assert!(
            contract::compile(&source.replace("escapeHtml(name)", bad)).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn rem_line_height_tracks_the_body_under_a_fixed_font_size() {
    let plan = contract::compile(
        r#"component App:
  state tall = true
  view:
    column font-size=12:
      text "Literal" line-height="1.5rem"
      text "Choice" line-height=(tall ? "1.5rem" : "14px")
      text "Fixed" line-height="24px"
      text "Multiplier" line-height=1.5
      text "Axis" line-height="min(0.875rem, 16px)"
"#,
    )
    .unwrap();
    let space = exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64);
    let mut session =
        exact_core_link::boot(&plan, 1, space, exact_core_plan::StyleColumn::Ios).unwrap();
    let root = session.reader().node_at(0).unwrap().id;
    for size in [17., 24., 15.] {
        let body = exact_core::style_ir::BodyFont::from_points(size).unwrap();
        session.resize_session(&[root], space, body).unwrap();
        for (index, height) in [
            (1, size * 1.5),
            (2, size * 1.5),
            (3, 24.),
            (4, 18.),
            (5, (size * 0.875).min(16.)),
        ] {
            let text = session.reader().node_at(index).unwrap().id;
            let style = session.core().computed_style(text).unwrap();
            assert_eq!(
                style
                    .text
                    .start
                    .line_height(style.text.size(style.font_size)),
                Some(height),
                "node {index}, body {size}"
            );
        }
    }
    let links = exact_core_link::emit_native(&plan, false, false, false, false).unwrap();
    assert!(links.contains("Rem("));
}

#[test]
fn fractional_border_choices_preserve_paint_and_match_literal_layout() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::StyleColumn;
    let source = r##"component App:
  state wide = false
  action toggle:
    wide = !wide
  view:
    column width=160:
      column border-style="solid" border-color="#000000" border-width=(wide ? 1 : 0.333):
        view height=16
      column border-style="solid" border-color="#000000" border-width=0.333:
        view height=16
"##;
    let plan = contract::compile(source).unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    exact_core_link::emit(&plan).unwrap();
    let mut session = exact_core_link::boot(
        plan,
        3,
        Constraints::new(320 * 64, 640 * 64),
        StyleColumn::Ios,
    )
    .unwrap();
    for (width, units) in [(0.333_f32, 21), (1., 64), (0.333, 21)] {
        let id = session.reader().node_at(1).unwrap().id;
        let literal = session.reader().node_at(3).unwrap().id;
        assert_eq!(
            session.core().computed_style(id).unwrap().painted_border(),
            [width; 4]
        );
        let height = |id| session.core().layout_output(id).unwrap().rect.height;
        assert_eq!(height(literal), 16 * 64 + 2 * 21);
        assert_eq!(height(id), 16 * 64 + 2 * units);
        session.action(exact_plan::ActionsId(0), &[]).unwrap();
    }
}

#[test]
fn fractional_border_admission_still_checks_the_coordinate_limit() {
    for (width, reason) in [
        ("33554432", "layout.border-width-grid"),
        ("(wide ? 33554432 : 0.333)", "style-binding.computed"),
    ] {
        let source = format!(
            r##"component App:
  state wide = false
  view:
    column border-top-style="solid" border-top-color="#000000" border-top-width={width}
"##
        );
        let plan = contract::compile(&source).unwrap();
        let links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Ios);
        let missing = links.admit(&plan).unwrap().missing;
        assert_eq!(missing.get(reason), Some(&1), "{width}: {missing:?}");
    }
}

#[test]
fn fixed_shadow_tokens_match_inline_layers_and_switch_off() {
    use exact_core::layout_seam::Constraints;
    use exact_core_plan::paint::ShadowColour;
    use exact_core_plan::StyleColumn;

    let dir = std::env::temp_dir().join(format!("exact-product-shadow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let css = "1px 2px 3px light-dark(#11223344, #55667788), inset 0 1px 4px #abcdef";
    std::fs::write(
        dir.join("app.forma"),
        format!("forma sample\n\ntheme\n  shadow.tile: box-shadow = {css}\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        format!(
            r#"component App:
  state raised = true
  action toggle:
    raised = !raised
  view:
    column:
      view width=40 height=20 box-shadow="{css}"
      view width=40 height=20 box-shadow="shadow.tile"
      view width=40 height=20 box-shadow=(raised ? "shadow.tile" : "none")
"#
        ),
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    exact_core_link::admit_ios(&plan, false).unwrap();
    let emitted = exact_core_link::emit(&plan).unwrap();
    let resolved = exact_core_plan::theme_fixed_literal(&plan, "shadow.tile").unwrap();
    assert!(emitted.contains(&format!("{resolved:?}")));
    let mut session = exact_core_link::boot(
        plan,
        3,
        Constraints::new(320 * 64, 640 * 64),
        StyleColumn::Ios,
    )
    .unwrap();
    for raised in [true, false, true] {
        let layers = |site| {
            let row = session.reader().node_at(site).unwrap();
            let paint = session
                .style_reader()
                .paint(site, &row, [40., 20.])
                .unwrap();
            paint.shadows.to_vec()
        };
        let literal = layers(1);
        assert_eq!(literal.len(), 2);
        assert_eq!(
            literal[0].colour,
            ShadowColour::Pair([0x11223344, 0x55667788])
        );
        assert!(literal[1].inset);
        assert_eq!(layers(2), literal);
        assert_eq!(layers(3), if raised { literal } else { Vec::new() });
        session.action(exact_plan::ActionsId(0), &[]).unwrap();
    }
}

#[test]
fn fixed_shadow_tokens_exclude_roles_slices_and_empty_values() {
    let layer = "1px 2px 3px #112233";
    for (role, value, slices) in [
        ("AccentColor", layer, &[][..]),
        ("", layer, &[layer, "none"][..]),
        ("", " ", &[][..]),
    ] {
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(
            contract::compile("component App:\n  view:\n    text \"Sample\"\n").unwrap(),
        );
        builder.theme_token("shadow.tile", role, value, 3, slices);
        let plan = builder.finish().unwrap();
        assert_eq!(
            exact_core_plan::theme_fixed_literal(&plan, "shadow.tile"),
            None
        );
        let missing = exact_core_link::dynamic(exact_core_plan::StyleColumn::Ios)
            .admit(&plan)
            .unwrap()
            .missing;
        assert_eq!(missing.get("theme.contextual"), Some(&1));
    }
}

#[test]
fn scroll_edge_predicate_and_native_links_gate_opt_in() {
    let hello =
        contract::compile_path(std::path::Path::new("../../apps/hello/app.contract")).unwrap();
    assert!(
        !exact_core_link::plan_uses_scroll_edge(&hello),
        "apps/hello must not pull in ScrollEdgeHost (P9)"
    );

    for (style, hidden, active) in [
        ("top automatic", "none", false),
        ("top soft, bottom hard", "none", true),
        ("end automatic", "bottom", true),
        ("unset", "unset", false),
    ] {
        let src = format!(
            r#"component App:
  view:
    scroll height=180 -exact-scroll-edge-effect-style="{style}" -exact-scroll-edge-effect-hidden="{hidden}":
      text "List"
"#
        );
        let plan = contract::compile(&src).unwrap();
        assert_eq!(
            exact_core_link::plan_uses_scroll_edge(&plan),
            active,
            "{src}"
        );
    }
    let plain_scroll = contract::compile(
        r#"component App
  view
    scroll height=200
      text "Plain"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_scroll_edge(&plain_scroll));

    let auto_only = contract::compile(
        r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="automatic"
      text "Auto"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_scroll_edge(&auto_only));

    let unset_only = contract::compile(
        r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="unset"
      text "Unset"
"#,
    )
    .unwrap();
    assert!(!exact_core_link::plan_uses_scroll_edge(&unset_only));

    for src in [
        r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="soft"
      text "Soft"
"#,
        r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="hard"
      text "Hard"
"#,
        r#"component App
  view
    scroll height=200 -exact-scroll-edge-effect="none"
      text "None"
"#,
        r#"style Soft
  -exact-scroll-edge-effect="soft"
style Hard
  -exact-scroll-edge-effect="hard"

component App
  state hard = false
  action toggle
    hard = !hard
  view
    column
      scroll height=200 class=(hard ? Hard : Soft)
        text "Classed"
      button press=toggle
        text "Toggle"
"#,
        r#"component App
  state eff = "automatic"
  action toggle
    eff = eff == "automatic" ? "hard" : "automatic"
  view
    scroll height=200 -exact-scroll-edge-effect=eff
      button press=toggle
        text "Toggle"
"#,
    ] {
        let plan = contract::compile(src).unwrap();
        assert!(
            exact_core_link::plan_uses_scroll_edge(&plan),
            "expected plan_uses_scroll_edge == true for:\n{src}"
        );
        let links = exact_core_link::emit_native(&plan, false, false, true, false)
            .expect("emit_native must admit scroll-edge plan");
        if src.contains("-exact-scroll-edge-effect=\"") {
            assert!(
                links.contains("scroll_edge_effect("),
                "expected scroll_edge_effect paint op in emitted links:\n{links}"
            );
        } else if src.contains("-exact-scroll-edge-effect=eff") {
            assert!(
                links.contains("parse_scalar_open"),
                "expected open scalar parser for dynamic scroll-edge effect:\n{links}"
            );
        }
    }
}

#[test]
fn non_native_links_refuse_press_feedback_and_keyframes_even_with_opacity_and_box_shadow() {
    let press_plan = contract::compile(
        r#"component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      button -exact-press-opacity=0.72:
        text "Press"
"#,
    )
    .unwrap();
    let anim_plan = contract::compile(
        r#"keyframes fadeIn:
  from opacity=0
  to opacity=1

component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      box animation="fadeIn 200ms linear forwards":
        text "Fade"
"#,
    )
    .unwrap();

    for (label, plan, needle) in [
        ("press", &press_plan, "Table::PressFeedback"),
        ("anim", &anim_plan, "Table::KeyframeAnim"),
    ] {
        let err = exact_core_link::emit(plan).unwrap_err();
        assert!(
            err.contains(needle) && err.contains("fix:"),
            "non-native emit({label}) must refuse with {needle} + fix, got: {err}"
        );
        let term_err = exact_core_link::emit_terminal(plan).unwrap_err();
        assert!(
            term_err.contains(needle) && term_err.contains("fix:"),
            "emit_terminal({label}) must refuse with {needle} + fix, got: {term_err}"
        );
        let non_nat_err =
            exact_core_link::emit_native(plan, false, false, false, false).unwrap_err();
        assert!(
            non_nat_err.contains(needle) && non_nat_err.contains("fix:"),
            "emit_native(native=false, {label}) must refuse with {needle} + fix, got: {non_nat_err}"
        );
        exact_core_link::emit_native(plan, false, false, true, false)
            .unwrap_or_else(|e| panic!("native emit({label}) must succeed, got: {e}"));
    }
}

#[path = "product_native/bodies.rs"]
mod bodies;
#[path = "product_native/edges.rs"]
mod edges;
#[path = "product_native/filters.rs"]
mod filters;
#[path = "product_native/line_clamp.rs"]
mod line_clamp;
#[path = "product_native/open_border.rs"]
mod open_border;

#[test]
fn linear_background_needs_a_native_box_and_its_paint_table() {
    let src = r#"component App:
  view:
    view width=80 height=40 background-image="linear-gradient(to top right, white, transparent)"
"#;
    let plan = contract::compile(src).unwrap();
    assert!(exact_core_link::emit(&plan).is_err());
    for emit in [exact_core_link::emit_uikit, exact_core_link::emit_appkit] {
        let code = emit(&plan, false, false, true, false).unwrap();
        assert!(code.contains("LinearFill"));
        assert!(code.contains("corner: true"));
        assert!(emit(&plan, false, false, false, false).is_err());
        let text = contract::compile(&src.replace("view width", "text \"Title\" width")).unwrap();
        assert!(emit(&text, false, false, true, false).is_err());
    }
}

#[test]
fn clipboard_admission_is_selected_by_the_authored_operation() {
    for (actions, view, expected) in [
        ("", "text \"copyText\"", "None"),
        (
            "  action copy:\n    copyText(\"hi\")\n",
            "text \"Quiet\"",
            "Some(exact_core_plan::admit_clipboard::<false>)",
        ),
        (
            "  action copy:\n    copyText(\"hi\")\n",
            "button \"Copy\" press=copy",
            "Some(exact_core_plan::admit_clipboard::<false>)",
        ),
    ] {
        let plan =
            contract::compile(&format!("component App:\n{actions}  view:\n    {view}\n")).unwrap();
        let links = exact_core_link::emit_uikit(&plan, false, false, false, false).unwrap();
        assert!(
            links.contains(&format!("clipboard: {expected},")),
            "{links}"
        );
    }
}
