//! Differential inline-vs-Frames, diagnostic-span, boundary, and W1 seeded-failure checks
//! for direct SVG string-prop tint retention, selective nested-parent fallback, and opt-in
//! framing census (`LLP 1191` S4a, `LLP 1243.002` D4).

use crate::{boot, compare, find_by_test_id, snap_tree, Event, Outcome, Runner, StubData};
use exact_plan::{Plan, Value};

fn parse_with_design(src: &str, design: Option<&str>) -> contract_syntax::File {
    let mut file = contract_syntax::parse(src).unwrap();
    file.design = design.map(|text| contract_syntax::DesignSource {
        path: "app.forma".into(),
        home: "app.forma".into(),
        text: text.into(),
        source_id: 1,
        bindable: false,
        package: None,
        root: None,
    });
    let tokens = contract_lower::var_tokens::Tokens::of(design, &[], file.theme.as_ref());
    let rewritten = contract_lower::var_tokens::rewrite(&mut file, &tokens);
    assert!(rewritten.refused.is_empty(), "{:?}", rewritten.refused);
    file
}

fn lower_frames_and_inline(
    src: &str,
    design: Option<&str>,
) -> (
    Result<Plan, contract_lower::LowerError>,
    Result<Plan, contract_lower::LowerError>,
) {
    let file = parse_with_design(src, design);
    let checked = contract_types::check(&file, contract_lower::is_module_tag).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    let frames = contract_lower::lower_at_tier(
        &checked,
        &analysis,
        None,
        contract_lower::ComponentTier::Frames,
    );
    let inline = contract_lower::lower_inline(&checked, &analysis, None);
    (frames, inline)
}

#[test]
fn svg_tint_tints_match_inline_across_hex_token_light_dark_current_color_and_toggle() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"component App:
  state active = false
  action flip:
    active = !active
  view:
    column:
      button "Flip" testId="flip" press=flip
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="var(--brand)")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")
      ShellIcon(size=16, color=(active ? "#16a34a" : "#64748b"))
      PathIcon(size=16, color="#0ea5e9")
      PathIcon(size=16, color="brand")

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"

component PathIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24":
      path d="M2 2h20v20H2z" color=color fill="currentColor"
"##;
    let (framed, inline) = lower_frames_and_inline(src, Some(design));
    let framed = framed.expect("framed accepts proved SVG tints");
    let inline = inline.expect("inline accepts SVG tints");
    let defs: Vec<&str> = framed
        .component_defs
        .iter()
        .map(|d| framed.str(d.name))
        .collect();
    assert_eq!(defs, vec!["PathIcon", "ShellIcon"]);
    assert_eq!(framed.component_uses.len(), 8);
    assert!(
        framed.component_def_frames.is_empty(),
        "pure display SVG tint icons stay on Slice-A pure display defs"
    );

    let mut r_f = boot(framed.redecode().unwrap()).unwrap();
    let mut r_i = boot(inline.redecode().unwrap()).unwrap();
    assert_eq!(snap_tree(&r_f), snap_tree(&r_i), "boot tree matches inline");

    let tap = |r: &mut Runner<StubData>| {
        let view = find_by_test_id(r, "flip").unwrap();
        r.dispatch(view, Event::Press).unwrap();
    };
    tap(&mut r_f);
    tap(&mut r_i);
    assert_eq!(
        snap_tree(&r_f),
        snap_tree(&r_i),
        "post-toggle tree matches inline"
    );
}

#[test]
fn svg_tint_invalid_and_mixed_call_sites_preserve_exact_diagnostic_id_and_span() {
    let invalid_all = r#"component App:
  view:
    column:
      ShellIcon(size=16, color="not-a-color")
      ShellIcon(size=16, color="also-bad")

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"#;
    let (f_err, i_err) = lower_frames_and_inline(invalid_all, None);
    let f_err = f_err.expect_err("framed must refuse invalid tint literal");
    let i_err = i_err.expect_err("inline must refuse invalid tint literal");
    assert_eq!(f_err.id, i_err.id, "diagnostic id must match inline");
    assert_eq!(
        f_err.span, i_err.span,
        "diagnostic span must match inline identically (P19)"
    );

    let mixed_valid_invalid = r##"component App:
  view:
    column:
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="#2563eb")
      ShellIcon(size=16, color="definitely-not-a-color")

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let (mf_err, mi_err) = lower_frames_and_inline(mixed_valid_invalid, None);
    let mf_err = mf_err.expect_err("framed must refuse mixed valid+invalid tint");
    let mi_err = mi_err.expect_err("inline must refuse mixed valid+invalid tint");
    assert_eq!(mf_err.id, mi_err.id);
    assert_eq!(mf_err.span, mi_err.span);
}

#[test]
fn svg_tint_mixed_proved_and_unproved_sites_selectively_inline_unproved_site() {
    let src = r##"component App:
  state dyn_tint = "#ef4444"
  action swap:
    dyn_tint = "#16a34a"
  view:
    column:
      button "Swap" testId="swap" press=swap
      ShellIcon(size=16, color="#2563eb")
      ShellIcon(size=16, color="#64748b")
      ShellIcon(size=16, color=dyn_tint)

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let (framed, inline) = lower_frames_and_inline(src, None);
    let framed = framed.unwrap();
    let inline = inline.unwrap();
    assert_eq!(framed.component_defs.len(), 1);
    assert_eq!(
        framed.component_uses.len(),
        2,
        "only the two proved call sites stay compiled once; dynamic state site falls back inline"
    );

    let mut r_f = boot(framed.redecode().unwrap()).unwrap();
    let mut r_i = boot(inline.redecode().unwrap()).unwrap();
    assert_eq!(snap_tree(&r_f), snap_tree(&r_i));
    let v_f = find_by_test_id(&r_f, "swap").unwrap();
    let v_i = find_by_test_id(&r_i, "swap").unwrap();
    r_f.dispatch(v_f, Event::Press).unwrap();
    r_i.dispatch(v_i, Event::Press).unwrap();
    assert_eq!(snap_tree(&r_f), snap_tree(&r_i));
}

#[test]
fn conditional_svg_geometry_stays_inline_and_matches_inline() {
    let src = r##"component App:
  view:
    column:
      CondIcon(size=16, color="#ef4444", filled=true)
      CondIcon(size=16, color="#2563eb", filled=false)

component CondIcon(size: number, color: string, filled: bool):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      if filled:
        path d="M2 2h20v20H2z" fill="currentColor"
      else:
        path d="M4 4h16v16H4z" fill="none" stroke="currentColor"
"##;
    let (framed, inline) = lower_frames_and_inline(src, None);
    let framed = framed.unwrap();
    let inline = inline.unwrap();
    assert!(
        framed.component_defs.is_empty(),
        "conditional SVG geometry must stay inline for build-time vector baking"
    );
    compare(
        "conditional svg geometry",
        (Outcome::Accepted(framed), Outcome::Accepted(inline)),
        &[],
    )
    .unwrap();
}

#[test]
fn selective_nested_parent_fallback_preserves_unrelated_siblings_and_matches_inline() {
    let src = r##"component App:
  state dyn_tint = "#ef4444"
  view:
    column:
      BadButtonParent(label="bad-a")
      BadButtonParent(label="bad-b")
      BadTintParent(tint=dyn_tint)
      BadTintParent(tint="#2563eb")
      Counter(id="c1")
      Counter(id="c2")
      Badge(label="ok-a")
      Badge(label="ok-b")
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="#2563eb")

component Badge(label: string):
  view:
    text label

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"

component BadButtonParent(label: string):
  view:
    button:
      Badge(label=label)

component BadTintParent(tint: string):
  view:
    row:
      ShellIcon(size=16, color=tint)

component Counter(id: string):
  state count = 0
  action inc:
    count = count + 1
  view:
    button appearance="none" testId=`inc-${id}` press=inc:
      Badge(label=`${id}:${count}`)
"##;
    let (framed, inline) = lower_frames_and_inline(src, None);
    let framed = framed.unwrap();
    let inline = inline.unwrap();
    let defs: Vec<&str> = framed
        .component_defs
        .iter()
        .map(|d| framed.str(d.name))
        .collect();
    assert_eq!(defs, vec!["Badge", "Counter", "ShellIcon"]);

    let mut r_f = boot(framed.redecode().unwrap()).unwrap();
    let mut r_i = boot(inline.redecode().unwrap()).unwrap();
    assert_eq!(snap_tree(&r_f), snap_tree(&r_i));
    let b_f = find_by_test_id(&r_f, "inc-c1").unwrap();
    let b_i = find_by_test_id(&r_i, "inc-c1").unwrap();
    r_f.dispatch(b_f, Event::Press).unwrap();
    r_i.dispatch(b_i, Event::Press).unwrap();
    assert_eq!(snap_tree(&r_f), snap_tree(&r_i));
}

#[test]
fn nested_depth_16_and_17_boundary_matches_inline_and_validates() {
    let chain = |depth: usize| -> String {
        let mut s = String::from(
            "component App:\n  view:\n    column:\n      D0(label=\"first\")\n      D0(label=\"second\")\n",
        );
        for i in 0..depth {
            if i + 1 < depth {
                s.push_str(&format!(
                    "component D{i}(label: string):\n  view:\n    column:\n      D{}(label=label)\n",
                    i + 1
                ));
            } else {
                s.push_str(&format!(
                    "component D{i}(label: string):\n  view:\n    text label\n"
                ));
            }
        }
        s
    };

    for (depth, expected_defs) in [(16usize, 16usize), (17usize, 16usize)] {
        let src = chain(depth);
        let (framed, inline) = lower_frames_and_inline(&src, None);
        let framed = framed.unwrap();
        let inline = inline.unwrap();
        assert_eq!(framed.component_defs.len(), expected_defs, "depth={depth}");
        framed
            .redecode()
            .expect("plan encodes and validates within MAX_COMPONENT_DEPTH=16");
        compare(
            &format!("depth-{depth}"),
            (Outcome::Accepted(framed), Outcome::Accepted(inline)),
            &[],
        )
        .unwrap();
    }
}

#[test]
fn w1_seeded_svg_tint_arg_mutation_fails_differential_oracle() {
    let src = r##"component App:
  view:
    column:
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="#2563eb")

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let (framed, inline) = lower_frames_and_inline(src, None);
    let mut mutated = framed.unwrap();
    let inline = inline.unwrap();
    // Seeded mutation (TESTING.md W1): swap the tint arg of use 0 with use 1's tint arg.
    let u0_color = mutated.component_uses[0].args.start as usize + 1;
    let u1_color = mutated.component_uses[1].args.start as usize + 1;
    mutated.args.swap(u0_color, u1_color);

    let r_m = boot(mutated.redecode().unwrap()).unwrap();
    let r_i = boot(inline.redecode().unwrap()).unwrap();
    assert_ne!(
        snap_tree(&r_m),
        snap_tree(&r_i),
        "W1 seed: mutating a compiled SVG tint argument must be refused by the differential oracle"
    );

    // Seeded W1 wire mutation: depth-17 nested component def chain must be rejected by Plan::validate.
    let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
    let unit = b.constant(&Value::Unit);
    let mut arms = Vec::new();
    for i in 0..17u32 {
        let arm = b
            .region(exact_plan::RegionKind::When, None, None, 0, unit, unit, 1)
            .1[0];
        b.component_def(
            &format!("SeedD{i}"),
            arm,
            exact_plan::DerivesRange::default(),
        );
        arms.push(arm);
    }
    for i in 0..16u32 {
        b.component_use(
            exact_plan::ComponentUsesRow {
                def: exact_plan::ComponentDefsId(i + 1),
                parent: None,
                arm: Some(arms[i as usize]),
                order: 0,
                args: exact_plan::ArgsRange::default(),
            },
            &[],
        );
    }
    assert!(
        b.finish().is_err(),
        "W1 seed: depth-17 nested component chain must be rejected by Plan::validate"
    );
}
