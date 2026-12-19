//! Regression tests for lowering invariants recovered under LLP 1245:
//! - distinct compiler diagnostics deduplication (`error::merge_refusals` / `lower_all`)
//! - composite component arguments carrying `var(--token)` into style rows
//! - grouped `header`/`footer` chains preserving arms that own a child's state/resource/mutation
//! - virtualized `reorderdrop` refusing non-string keys and nested lists honoring class height

use contract_lower::{LowerError, Profile};
use contract_syntax::DesignSource;
use exact_plan::Plan;

fn lower_all_with_design(
    source: &str,
    design: Option<&str>,
) -> Result<(Plan, Vec<LowerError>), Vec<LowerError>> {
    let mut file = contract_syntax::parse(source).unwrap_or_else(|e| panic!("parse: {e}"));
    if let Some(text) = design {
        let tokens = contract_lower::var_tokens::Tokens::of(Some(text), &[], file.theme.as_ref());
        let rewritten = contract_lower::var_tokens::rewrite(&mut file, &tokens);
        assert!(rewritten.refused.is_empty(), "{:?}", rewritten.refused);
        file.design = Some(DesignSource {
            path: "app.forma".into(),
            home: "app.forma".into(),
            text: text.into(),
            source_id: 1,
            bindable: false,
            package: None,
            root: None,
        });
    }
    let checked = contract_types::check(&file, contract_lower::tags::style)
        .unwrap_or_else(|e| panic!("typecheck: {e}"));
    let analysis = contract_analyze::check(&checked).unwrap_or_else(|e| panic!("analyze: {e}"));
    let mut warned = Vec::new();
    let (plan, _) = contract_lower::lower_all(
        &checked,
        &analysis,
        None,
        false,
        Profile::Web,
        Some(&mut warned),
    )?;
    Ok((plan, warned))
}

#[test]
fn repeated_component_refusals_do_not_crowd_out_later_distinct_errors() {
    let mut src = String::from("component App\n  view\n    column\n");
    for _ in 0..25 {
        src.push_str("      Bad()\n");
    }
    src.push_str("      text \"tail\" color=\"notacolor\"\n");
    src.push_str("component Bad\n  view\n    text \"bad\" padding=\"notalength\"\n");
    let file = contract_syntax::parse(&src).unwrap();
    let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    // Use `lower_all_inline` so all 25 uses inline and exercise duplicate refusal capping.
    let errors =
        contract_lower::lower_all_inline(&checked, &analysis, None, false, Profile::Web, None)
            .expect_err("expected lowering refusals");
    assert_eq!(
        errors.len(),
        2,
        "expected 2 distinct errors, got {errors:#?}"
    );
    assert!(errors.iter().any(|e| e.message.contains("notalength")));
    assert!(errors.iter().any(|e| e.message.contains("notacolor")));
}

#[test]
fn composite_component_arguments_carry_var_tokens_into_style_rows() {
    const DESIGN: &str = "forma t\n\ntheme\n  ink = #112233\n  space.row = 12px\n";
    let app = |edge: &str, pad: &str| {
        format!(
            "component App\n  view\n    column\n      Card(edge=\"{edge}\", pad=\"{pad}\")\n      Label(words=\"{edge}\")\ncomponent Card\n  props\n    edge: string\n    pad: string\n  view\n    text \"card\" border=edge padding=pad\ncomponent Label\n  props\n    words: string\n  view\n    text words\n"
        )
    };
    let (with_var, _) = lower_all_with_design(
        &app("1px solid var(--ink)", "0 var(--space.row)"),
        Some(DESIGN),
    )
    .expect("composite var(--token) argument should compile");
    let (with_name, _) = lower_all_with_design(&app("1px solid ink", "0 space.row"), Some(DESIGN))
        .expect("composite token name argument should compile");
    // The style rows match the plan built with bare token names, while `Label` keeps its literal text.
    assert_eq!(with_var.bindings.len(), with_name.bindings.len());
    // Unknown token inside a composite argument still reports `forma-unknown-token`.
    let err = lower_all_with_design(
        &app("1px solid var(--missing)", "0 var(--space.row)"),
        Some(DESIGN),
    )
    .expect_err("unknown var token in composite arg must be refused");
    assert_eq!(err[0].id, "forma-unknown-token", "{err:#?}");
}

#[test]
fn grouped_header_and_footer_chains_preserve_arm_owned_child_state() {
    for tag in ["header", "footer"] {
        let parts = if tag == "header" {
            "        header\n          if on\n            Count()\n          else\n            text \"off\"\n        row\n          text \"Row\"\n"
        } else {
            "        row\n          text \"Row\"\n        footer\n          if on\n            Count()\n          else\n            text \"off\"\n"
        };
        let src = format!(
            "component App\n  state on = true\n  view\n    list listStyle=\"inset-grouped\"\n      section\n{parts}\ncomponent Count\n  state c = 0\n  view\n    text `on ${{c}}`\n"
        );
        lower_all_with_design(&src, None)
            .unwrap_or_else(|e| panic!("{tag} with stateful child arm failed: {e:#?}"));
    }
}

#[test]
fn virtualized_reorderdrop_refuses_non_string_row_keys() {
    let src = "\
component App
  state rows = [1, 2, 3]
  action moved(item: string, before: option<string>)
    rows = rows
  view
    list id=\"items\" virtualized=true height=200 reorderdrop=moved
      for n in rows key=n
        column reorderFor=\"items\" height=40
          text `${n}`
";
    let errors =
        lower_all_with_design(src, None).expect_err("numeric key with reorderdrop must fail");
    assert_eq!(errors[0].id, "lower-reorder-key", "{errors:#?}");
}

#[test]
fn nested_virtualized_list_honors_class_height_and_max_height() {
    for prop in ["height", "max-height"] {
        let src = format!(
            "\
style Bounded
  {prop}=120
component App
  state rows = [1, 2]
  view
    list virtualized=true height=300
      for outer in rows key=outer
        column height=150
          list virtualized=true class=Bounded
            for inner in rows key=inner
              text `${{inner}}` height=40
"
        );
        lower_all_with_design(&src, None)
            .unwrap_or_else(|e| panic!("nested list with class {prop} failed: {e:#?}"));
    }
}

fn radius_params() -> (Vec<contract_lower::params::ParamToken>, Vec<String>) {
    let src = "\
component App
  params
    radius: length = \"8px\"  range=\"0..40\"
  view
    column border-radius=\"param.radius\"
      text \"x\"
";
    let mut file = contract_syntax::parse(src).unwrap();
    for c in &mut file.components {
        c.params.identity = Some(format!("app.contract#{}", c.name));
    }
    let _ = contract_lower::params::rewrite(&mut file);
    let params = contract_lower::params::tokens(&file);
    let identities = contract_lower::params::identities(&file);

    (params, identities)
}

#[test]
fn radius_range_uses_just_the_winning_line() {
    let (params, identities) = radius_params();
    for (theme, repeat) in [
        ("", "  App.radius = 6px"),
        ("  type.body: type = 1rem \"color(--ink)\"", ""),
    ] {
        let text =
            format!("forma app\n\ntheme\n{theme}\n\nparams\n  App.radius = 70px\n{repeat}\n");
        let d = exact_forma::parse(&text).unwrap();
        let errors = contract_lower::params::written_ranges(
            &d,
            &params,
            &identities,
            &contract_lower::forma_vocab(),
            None,
        );
        let lines: Vec<_> = errors.iter().map(|(line, _, e)| (*line, e.id)).collect();
        assert_eq!(lines, [(7, "forma-param-range")], "{text}");
    }
}

#[test]
fn single_param_dial_only_when_still_reports_out_of_range_values() {
    let (params, identities) = radius_params();
    // The dial `roundness` is read ONLY by the `when` branch of the sole ranged param.
    // Probing the base value `99px` clears `whens`, leaving `roundness` unread unless
    // synthetic dial readers are attached even for single-entry probes.
    let design_text = "\
forma t

axes
  density = regular | compact

dials
  roundness: number = 1 in 0..2

params
  App.radius = 99px
    when density=compact: calc(12px * roundness)
";
    let design = exact_forma::parse(design_text).unwrap();
    let vocab = contract_lower::forma_vocab();
    let errs = contract_lower::params::written_ranges(
        &design,
        &params,
        &identities,
        &vocab,
        Some("app.forma"),
    );
    assert!(
        errs.iter().any(|(_, _, e)| e.id == "forma-param-range"),
        "expected forma-param-range for 99px despite dial-only when branch, got {errs:#?}"
    );

    // Also verify when the base value reads the dial and the `when` branch is an out-of-range
    // literal: clearing `whens` and replacing base with `99px` would otherwise drop the range check.
    let design_when_oor = "\
forma t

axes
  density = regular | compact

dials
  roundness: number = 1 in 0..2

params
  App.radius = calc(12px * roundness)
    when density=compact: 99px
";
    let design2 = exact_forma::parse(design_when_oor).unwrap();
    let errs2 = contract_lower::params::written_ranges(
        &design2,
        &params,
        &identities,
        &vocab,
        Some("app.forma"),
    );
    assert!(
        errs2.iter().any(|(_, _, e)| e.id == "forma-param-range"),
        "expected forma-param-range for out-of-range `when` value, got {errs2:#?}"
    );
}

#[test]
fn virtualized_list_row_root_accepts_fixed_nonnegative_css_lengths_and_tokens() {
    const DESIGN: &str = "\
forma t

axes
  density = regular | compact

theme
  ui.space = 1px
  ui.hairline = -exact-hairline
  ui.fluid = 2em
  ui.density = 1px
    when density=compact: 2px
  ui.mode-space = 12px
    when density=compact: 8px
";

    let make_src = |style_block: &str, list_attrs: &str, row_attrs: &str| {
        format!(
            "\
{style_block}component App
  state spaced = true
  view
    list virtualized=true height=100 width=200 {list_attrs}
      for x, i in range(40) key=x
        column height=20 {row_attrs}
          text `${{x}}`
"
        )
    };

    for prop in ["margin", "margin-top", "margin-bottom"] {
        for value in [
            "1",
            "\"1px\"",
            "`${1}px`",
            "\"0.5px\"",
            "\"calc(1px + 0%)\"",
            "\"calc(0.1px + 0%)\"",
            "\"1pt\"",
            "\"ui.space\"",
            "\"space.md\"",
            "\"calc(ui.mode-space * 0 + 1px)\"",
            "\"1lh\"",
            "\"calc(1lh)\"",
            "\"ui.hairline\"",
            "\"-exact-hairline\"",
        ] {
            let attr = format!("{prop}={value}");
            lower_all_with_design(&make_src("", "", &attr), Some(DESIGN))
                .unwrap_or_else(|e| panic!("row {attr} failed: {e:#?}"));
            lower_all_with_design(&make_src("", &attr, ""), Some(DESIGN))
                .unwrap_or_else(|e| panic!("list {attr} failed: {e:#?}"));
        }

        for (value, fragment) in [
            ("-1", "-1 is negative"),
            ("\"-1px\"", "\"-1px\" is negative"),
            ("\"calc(-1px + 0%)\"", "\"calc(-1px + 0%)\" is negative"),
            ("\"10%\"", "\"10%\" depends on layout"),
            ("\"1em\"", "\"1em\" depends on layout"),
            (
                "\"ui.fluid\"",
                "\"ui.fluid\" resolves to \"2em\" on ios in an app mode, which depends on layout",
            ),
            ("\"ui.density\"", "\"ui.density\" changes with the app's modes"),
            (
                "\"calc(space.md - 12px)\"",
                "\"calc(space.md - 12px)\" resolves to \"calc((10px) - 12px)\" on mac in an app mode, which is negative",
            ),
            (
                "\"calc(ui.mode-space - 10px)\"",
                "\"calc(ui.mode-space - 10px)\" resolves to \"calc((8px) - 10px)\" on ios in an app mode, which is negative",
            ),
            ("(i == 0 ? 0 : 1)", "reads the row or its index"),
            ("x", "reads the row or its index"),
            ("(spaced ? 0 : 1)", "is computed at run time"),
            ("`${i}px`", "reads the row or its index"),
            ("`${spaced ? 0 : 1}px`", "is computed at run time"),
        ] {
            let attr = format!("{prop}={value}");
            let errs = lower_all_with_design(&make_src("", "", &attr), Some(DESIGN))
                .expect_err(&format!("row {attr} should be refused"));
            assert_eq!(errs[0].id, "lower-collection-flow", "{attr}: {errs:#?}");
            assert!(
                errs[0].message.contains(fragment),
                "{attr}: expected {:?} in {:?}",
                fragment,
                errs[0].message
            );
        }
    }

    // Inline overrides over class margin declarations win per side.
    for (class_row, inline_row, accepts) in [
        ("margin-bottom=\"10%\"", "margin=0", true),
        ("margin=\"10% 0 0\"", "margin-top=0", true),
        ("margin=\"10% 0\"", "margin-top=0", false),
        ("margin=0", "margin-bottom=\"10%\"", false),
    ] {
        let style_block = format!("style Spaced\n  {class_row}\n");
        let attrs = format!("class=Spaced {inline_row}");
        let row_res = lower_all_with_design(&make_src(&style_block, "", &attrs), Some(DESIGN));
        assert_eq!(
            row_res.is_ok(),
            accepts,
            "row {class_row} + {inline_row}: {row_res:?}"
        );
        let list_res = lower_all_with_design(&make_src(&style_block, &attrs, ""), Some(DESIGN));
        assert_eq!(
            list_res.is_ok(),
            accepts,
            "list {class_row} + {inline_row}: {list_res:?}"
        );
    }

    // Multi-side shorthand with fixed lengths compiles.
    lower_all_with_design(
        &make_src("", "", "margin=\"1px 2px 3px 4px\""),
        Some(DESIGN),
    )
    .expect("four-sided px margin shorthand should compile");
}

#[test]
fn nested_popover_supplies_its_own_native_button_rows_without_false_refusal() {
    let app = |body: &str| {
        let indented = body
            .lines()
            .map(|line| format!("      {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "\
component App
  state busy = false
  action go
    busy = !busy
  view
    column
{indented}
"
        )
    };

    for body in [
        "column popover=\"auto\"\n  column popover=\"auto\"\n    button appearance=\"auto\" press=go\n      text \"Inner\"\n  button appearance=\"auto\" press=go\n    text \"Outer\"",
        "column popover=\"auto\"\n  column role=\"group\"\n    button appearance=\"auto\" press=go\n      text \"Section item\"",
        "column popover=\"auto\"\n  column role=\"group\"\n    column popover=\"auto\"\n      column role=\"group\"\n        button appearance=\"auto\" press=go\n          text \"Inner\"",
        "column popover=\"auto\"\n  if busy\n    column popover=\"manual\"\n      column popover=\"auto\"\n        button appearance=\"auto\" press=go\n          text \"Inner\"",
    ] {
        lower_all_with_design(&app(body), None)
            .unwrap_or_else(|e| panic!("expected nested popover/section to compile:\n{body}\n{e:#?}"));
    }

    for body in [
        "column popover=\"auto\"\n  column popover=\"auto\"\n    row\n      button appearance=\"auto\" press=go\n        text \"Too deep\"",
        "column popover=\"auto\"\n  column popover=\"auto\"\n    button press=go\n      button appearance=\"auto\" press=go\n        text \"Nested button\"",
        "column popover=\"auto\"\n  column role=\"group\"\n    column role=\"group\"\n      button appearance=\"auto\" press=go\n        text \"Double section\"",
    ] {
        let errs = lower_all_with_design(&app(body), None)
            .expect_err(&format!("expected lower-button-context refusal:\n{body}"));
        assert_eq!(errs[0].id, "lower-button-context", "{body}: {errs:#?}");
    }
}

#[test]
fn measurement_declarations_explain_where_the_inset_is_read() {
    let source = r#"component App
  view
    main --window-top="var(--exact-safe-area-inset-top, 0px)"
      column
        --map-top="var(--exact-safe-area-inset-top, 0px)"
        --map-left="var(--exact-safe-area-inset-left, 0px)"
        --map-bottom="max(var(--exact-safe-area-inset-bottom), var(--exact-keyboard-inset-bottom))"
        --map-right="var(--exact-safe-area-inset-right, 0px)"
        --other="12px"
"#;
    let errors = lower_all_with_design(source, None).err().unwrap();
    assert_eq!(errors.len(), 6, "{errors:#?}");
    for line in [3, 5, 6, 7, 8, 9] {
        let error = errors.iter().find(|e| e.span.line == line).unwrap();
        assert_eq!(error.id, "lower-unknown-attr");
        assert_eq!(error.message.contains("stationary overlay"), line != 9);
    }
}

#[test]
fn css_numbers_require_a_digit_after_the_decimal_point() {
    for (attr, invalid, valid) in [
        ("border", "1.px solid red", ".5px solid red"),
        ("border-width", "1.e1px 2px", "+1px 2px"),
        ("columns", "1.px 2", "10px 2"),
        ("column-rule", "2.px solid red", "2px solid red"),
        ("column-width", "2.px", "2px"),
        ("width", "1.%", "10%"),
        ("flex-basis", "1.e1%", "1e1%"),
        ("padding", "1.%", "10%"),
        ("padding", "0.", "0"),
        ("flex", "1. 2 0px", "1 2 0px"),
        ("flex", "1 2. 0px", "1 2 0px"),
        ("shape-margin", "5.px", "5px"),
        ("rotate", "1. 0 0 45deg", "1 0 0 45deg"),
        ("rotate", "5.deg", ".5turn"),
    ] {
        let tag = if attr.starts_with("column") {
            "text \"Story\""
        } else {
            "column"
        };
        let compile = |v: &str| {
            let src = format!("component App:\n  view:\n    {tag} {attr}=\"{v}\"\n");
            lower_all_with_design(&src, None)
        };
        compile(valid).unwrap_or_else(|errors| panic!("{attr}={valid:?}: {errors:?}"));
        assert!(compile(invalid).is_err(), "accepted {attr}={invalid:?}");
    }
}

#[test]
fn transition_and_range_accept_disabled_and_step_timing() {
    lower_all_with_design(
        "component App:\n  view:\n    column transition=\"none 1s\" animation-range=\"50% 50%\"\n",
        None,
    )
    .unwrap();
}

#[test]
fn a_keyed_reveal_requires_a_possible_virtualized_target() {
    let source = |call: &str, target: &str| {
        format!(
            r#"component App:
  action go:
    scrollIntoView({call})
  view:
    column
      button "Go" press=go
      {target}
"#
        )
    };
    let list = "list id=\"feed\" virtualized=true height=100\n        for n in range(10) key=n\n          text \"Row\" height=20";
    for view in [
        "text \"Empty\"",
        "scroll id=\"feed\" height=100",
        "list id=\"feed\" height=100",
    ] {
        let errors = lower_all_with_design(&source("\"feed\", 3", view), None).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.id == "type-scroll-into-view" && e.span.line == 3),
            "{errors:?}"
        );
    }
    lower_all_with_design(&source("\"feed\"", "scroll id=\"feed\" height=100"), None).unwrap();
    lower_all_with_design(&source("\"feed\", 3", list), None).unwrap();
    let errors = lower_all_with_design(&source("\"feed\", 3, row=1", list), None).unwrap_err();
    assert_eq!(errors[0].id, "type-scroll-into-view");
}

#[test]
fn keyed_reveal_checks_the_same_targets_with_compiled_and_inline_components() {
    use contract_lower::{lower_at_tier, ComponentTier};
    let list = r#"list id="feed" virtualized=true height=100
        for n in range(10) key=n
          text "Row" height=20"#;
    let nested = r#"for i in range(3) key=i
        list id=(i == 1 ? "feed" : i.toString()) virtualized=true height=100
          for n in range(10) key=n
            text "Row" height=20"#;
    // Two uses share a body in lowering. Eight can stay closed during type checking.
    for (count, row, target, valid) in [
        (2, "", "", false),
        (8, ", row=1", list, false),
        (2, "", list, true),
        (8, ", row=1", nested, true),
    ] {
        let labels = "      Label()\n".repeat(count);
        let source = format!(
            r#"component App
  action go
    scrollIntoView("feed", 3{row})
  view
    column
      button "Go" press=go
{labels}      {target}
component Label
  view
    text "Label"
"#
        );
        let file = contract_syntax::parse(&source).unwrap();
        let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        for tier in [
            ComponentTier::Inline,
            ComponentTier::Defs,
            ComponentTier::Frames,
        ] {
            let result = lower_at_tier(&checked, &analysis, None, tier);
            if valid {
                let plan = result.unwrap();
                assert_eq!(!plan.component_defs.is_empty(), tier.compiles_defs());
            } else {
                let error = result
                    .err()
                    .unwrap_or_else(|| panic!("accepted {tier:?}: {source}"));
                assert_eq!(error.id, "type-scroll-into-view");
                assert_eq!(error.span.line, 3);
            }
        }
    }
}

#[test]
fn font_resets_write_both_inherited_variants() {
    use exact_kernel_style::StyleId;
    for keyword in ["inherit", "unset"] {
        let source = format!("component App\n  view\n    text \"sample\" font=\"{keyword}\"\n");
        let (plan, _) = lower_all_with_design(&source, None).unwrap();
        let clear = |row: StyleId| {
            plan.bindings
                .iter()
                .find(|b| {
                    b.written && b.kind == exact_plan::BindingKind::Style && b.id == row as u16
                })
                .map(|b| b.expr)
        };
        let size = clear(StyleId::FontSize).expect("written font size reset");
        for variant in [StyleId::FontVariantNumeric, StyleId::FontVariantLigatures] {
            assert_eq!(clear(variant), Some(size), "{keyword} {variant:?}");
        }
    }
}

fn tone_value(ty: &str, expr: &str) -> Vec<LowerError> {
    let source = format!("component App\n  state muted = true\n  state raw = \"soft\"\n  view\n    audio-panel tone={expr}\n");
    package_view(
        &source,
        contract_lower::DeclaredView {
            extension: "audio".into(),
            props: [("tone".into(), ty.into())].into(),
            ..Default::default()
        },
    )
    .err()
    .unwrap_or_default()
}

fn package_view(source: &str, view: contract_lower::DeclaredView) -> Result<Plan, Vec<LowerError>> {
    let file = contract_syntax::parse(source).unwrap();
    let checked = contract_types::check(&file, contract_lower::tags::style).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    let mut options = contract_lower::LowerOptions::default();
    options.declared_views.insert("audio-panel".into(), view);
    contract_lower::lower_all_with_options(
        &checked,
        &analysis,
        None,
        false,
        Profile::Web,
        None,
        contract_lower::ComponentTier::Inline,
        options,
        None,
    )
    .map(|(plan, _)| plan)
}

#[test]
fn typed_view_events_check_the_payload_after_child_captures() {
    let source = r#"type Sample = { x: number }
component App:
  view:
    Child(offset=3)
component Child(offset: number):
  state x = 0
  action down(e: Sample):
    x = offset + e.x
  view:
    audio-panel(down=down)
"#;
    let check = |source: &str, extension: &str| {
        package_view(
            source,
            contract_lower::DeclaredView {
                extension: extension.into(),
                events: std::sync::Arc::new([("down".into(), vec!["Sample".into()])].into()),
                ..Default::default()
            },
        )
    };
    for (src, captures) in [(source.replace("offset + ", ""), 0), (source.into(), 1)] {
        let plan = check(&src, "local/audio").unwrap();
        let h = &plan.handlers[0];
        let (event, bound) = plan.view_event(h).unwrap();
        assert_eq!(event, "down");
        assert_eq!(bound.len, captures);
        assert_eq!(plan.action(h.action).params.len, captures + 1);
    }
    let ignores_payload = source
        .replace("down(e: Sample)", "down")
        .replace(" + e.x", "");
    check(&ignores_payload, "audio").unwrap();
    for (src, id) in [
        (
            source.replace("e: Sample", "e: number").replace("e.x", "e"),
            "lower-handler-type",
        ),
        (ignores_payload, "lower-handler-arity"),
        (
            source.replace("e: Sample", "e: Sample, extra: number"),
            "lower-handler-arity",
        ),
    ] {
        let errors = check(&src, "local/audio").unwrap_err();
        assert_eq!(errors[0].id, id, "{errors:?}");
    }
}

#[test]
fn package_enum_props_check_each_possible_value() {
    let pair = "enum<soft|bright>";
    let choice = r#"(muted ? "soft" : "bright")"#;
    for (ty, expr) in [
        (pair, choice),
        ("option<enum<soft|bright>>", choice),
        (
            "option<enum<soft|bright>>",
            r#"some(muted ? "soft" : "bright")"#,
        ),
        (
            "list<enum<soft|bright>>",
            r#"["soft", muted ? "bright" : "soft"]"#,
        ),
        ("enum<soft|bright>[]", r#"["bright"]"#),
    ] {
        let errors = tone_value(ty, expr);
        assert!(errors.is_empty(), "{ty} {expr}: {errors:?}");
    }
    for (ty, expr) in [
        (pair, "raw"),
        (pair, r#"(muted ? "soft" : "other")"#),
        ("option<enum<soft|bright>>", r#"some("other")"#),
        ("enum<soft|bright>[]", r#"["bright", raw]"#),
    ] {
        let errors = tone_value(ty, expr);
        assert!(
            errors.iter().any(|e| e.id == "contract-view-prop"),
            "{ty} {expr}: {errors:?}"
        );
    }
}

#[test]
fn a_conditional_range_error_survives_an_inactive_zero_denominator() {
    let mut file = contract_syntax::parse(
        "component App\n  params\n    fade: number = \"0.6\" range=\"0..1\"\n  view\n    text \"x\" opacity=\"param.fade\"\n",
    ).unwrap();
    file.components[0].params.identity = Some("app.contract#App".into());
    let _ = contract_lower::params::rewrite(&mut file);
    let params = contract_lower::params::tokens(&file);
    let identities = contract_lower::params::identities(&file);
    let formula = "calc(1 / factor)";
    for (day, dim, base, other, expected) in [
        (0.25, 0.0, formula, "0.2", Some(11)),
        (0.0, 0.25, "0.2", formula, Some(12)),
        (4.0, 0.0, formula, "0.2", None),
        (0.0, 4.0, "0.2", formula, None),
    ] {
        let text = format!("forma app\n\naxes\n  type = day | dim\n\ntheme\n  factor: number = {day}\n    when type=dim: {dim}\n\nparams\n  App.fade = {base}\n    when type=dim: {other}\n");
        let design = exact_forma::parse(&text).unwrap();
        let errors = contract_lower::params::written_ranges(
            &design,
            &params,
            &identities,
            &contract_lower::forma_vocab(),
            None,
        );
        let actual: Vec<_> = errors
            .into_iter()
            .map(|(line, _, e)| (line, e.id))
            .collect();
        assert_eq!(
            actual,
            expected.map(|line| (line, "forma-param-range")).as_slice(),
            "{text}"
        );
    }
}

#[test]
fn grouped_row_padding_applies_to_nested_rows_and_respects_authored_boxes() {
    use exact_kernel_style::{PropId, StyleId};
    use exact_plan::{BindingKind, Code, Opcode, StrId};

    let source = r##"style FixedHeight
  height=68
style Tight
  padding-block=4
component App
  state fixed = false
  view
    list listStyle="inset-grouped"
      section
        row gap=12 testId="nested"
          row flex=1 gap=10 align-items="center"
            image "symbol:star" width=24 height=24
            column
              text "Steps"
              text "42"
          row flex=1 gap=10 align-items="center"
            image "symbol:heart" width=24 height=24
            column
              text "Streak"
              text "7"
        row testId="plain"
          text "Title"
        row testId="subtitle-row"
          column testId="subtitle-col"
            text "Title"
            text "Detail"
        row height=68 testId="fixed-68"
          text "Tall"
        row height=44 testId="fixed-44"
          text "Compact"
        row class=FixedHeight testId="fixed-class"
          text "Class height"
        row testId="boxed-sub-row"
          column testId="boxed-sub-col" background-color="#eeeeee"
            text "Title"
            text "Detail"
        row padding-block=4 testId="pad-block"
          text "Block"
        row padding=8 testId="pad-all"
          text "All"
        row padding-top=6 testId="pad-top"
          text "Top only"
        row class=Tight testId="pad-class"
          text "Class pad"
        row height=(fixed ? 68 : none) testId="cond-fixed"
          text "Conditional"
"##;
    let (plan, _) = lower_all_with_design(source, None).expect("grouped list compiles");

    let const_str = |code: Code| -> Option<&str> {
        let (bytes, _) = plan.read_code(plan.code(code));
        if bytes.len() == 6 && bytes[0] == Opcode::Str as u8 && bytes[5] == Opcode::Return as u8 {
            Some(plan.str(StrId(u32::from_le_bytes(bytes[1..5].try_into().ok()?))))
        } else {
            None
        }
    };
    let const_num = |code: Code| -> Option<f64> {
        let (bytes, _) = plan.read_code(plan.code(code));
        if bytes.len() == 10 && bytes[0] == Opcode::Number as u8 && bytes[9] == Opcode::Return as u8
        {
            Some(f64::from_le_bytes(bytes[1..9].try_into().ok()?))
        } else {
            None
        }
    };
    let node_by_id = |id: &str| -> usize {
        plan.nodes
            .iter()
            .position(|node| {
                node.bindings.iter().any(|bid| {
                    let row = plan.bindings.get(bid.0 as usize).unwrap();
                    row.kind == BindingKind::Prop
                        && row.id == PropId::TestId as u16
                        && const_str(row.expr) == Some(id)
                })
            })
            .unwrap_or_else(|| panic!("missing node with testId={id:?}"))
    };
    let last_style = |id: &str, style: StyleId| {
        let node = plan.nodes.get(node_by_id(id)).unwrap();
        node.bindings
            .iter()
            .map(|bid| plan.bindings.get(bid.0 as usize).unwrap())
            .filter(|row| row.kind == BindingKind::Style && row.id == style as u16)
            .last()
    };

    for id in ["nested", "plain", "subtitle-row"] {
        for side in [StyleId::PaddingTop, StyleId::PaddingBottom] {
            let binding = last_style(id, side).unwrap_or_else(|| panic!("{id} missing {side:?}"));
            assert!(!binding.written, "{id} {side:?} should come from sheet");
            assert_eq!(
                const_str(binding.expr),
                Some("-exact-grouped-row-padding-block"),
                "{id} {side:?}"
            );
        }
    }
    for side in [StyleId::PaddingTop, StyleId::PaddingBottom] {
        let binding = last_style("subtitle-col", side).expect("subtitle-col padding");
        assert!(!binding.written);
        assert_eq!(
            const_str(binding.expr),
            Some("-exact-grouped-lines-padding-block")
        );
    }
    for id in [
        "fixed-68",
        "fixed-44",
        "fixed-class",
        "boxed-sub-row",
        "boxed-sub-col",
    ] {
        for side in [StyleId::PaddingTop, StyleId::PaddingBottom] {
            assert!(
                last_style(id, side).is_none(),
                "{id} should omit {side:?} when an authored box is present"
            );
        }
    }
    for (id, expected) in [("pad-block", 4.0), ("pad-all", 8.0), ("pad-class", 4.0)] {
        for side in [StyleId::PaddingTop, StyleId::PaddingBottom] {
            let binding = last_style(id, side).unwrap_or_else(|| panic!("{id} missing {side:?}"));
            assert!(binding.written, "{id} {side:?} should stay authored");
            assert_eq!(const_num(binding.expr), Some(expected), "{id} {side:?}");
        }
    }
    let top = last_style("pad-top", StyleId::PaddingTop).expect("pad-top top");
    assert!(top.written);
    assert_eq!(const_num(top.expr), Some(6.0));
    let bottom = last_style("pad-top", StyleId::PaddingBottom).expect("pad-top bottom");
    assert!(!bottom.written);
    assert_eq!(
        const_str(bottom.expr),
        Some("-exact-grouped-row-padding-block")
    );
    for side in [StyleId::PaddingTop, StyleId::PaddingBottom] {
        let binding =
            last_style("cond-fixed", side).unwrap_or_else(|| panic!("cond-fixed {side:?}"));
        assert!(!binding.written);
        assert_eq!(
            const_str(binding.expr),
            None,
            "conditional box should keep conditional {side:?}"
        );
    }
}

#[test]
fn safe_area_ignore_switches_edges_without_inverting_none_or_allowing_route_alignment() {
    let source = |fallback: &str| {
        format!(
            r#"component App
  state wide = true
  state hero = false
  view
    main:
      column navigationKey="feed" -exact-safe-area-ignore=(wide ? "container left right" : hero ? "top" : "{fallback}")
"#
        )
    };
    let (plan, _) = lower_all_with_design(&source("none"), None).unwrap();
    for policy in ["auto", "container left right", "container keyboard top"] {
        assert!(plan.strings.iter().any(|s| s == policy), "{policy}");
    }
    for invalid in ["container bottom align bottom", "container top top"] {
        assert!(lower_all_with_design(&source(invalid), None).is_err());
    }
}
