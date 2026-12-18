//! Admission unit tests for compiled-once components (`contract/lower/src/components.rs`).

use super::*;
use std::time::Instant;

fn admission_work(components: usize, calls: usize, repetitions: usize) -> AdmissionWork {
    let mut source = String::from("component App\n  view\n    column\n");
    for i in 0..components {
        for gap in 1..=calls {
            source += &format!("      Badge{i}(gap={gap})\n");
        }
    }
    for i in 0..components {
        source += &format!(
            "component Badge{i}\n  props\n    gap: number\n  view\n    text \"Badge\" margin-top=gap\n"
        );
    }
    let file = contract_syntax::parse(&source).unwrap();
    let checked = contract_types::check(&file, crate::is_module_tag).unwrap();
    assert_eq!(checked.expanded.instances.len(), 1 + components * calls);
    let mut work = AdmissionWork::default();
    let start = Instant::now();
    for _ in 0..repetitions {
        let prepared = prepare(&checked, false, &mut work);
        assert_eq!(
            prepared.as_ref().map(|p| p.defs.len()),
            (calls >= 2).then_some(components)
        );
    }
    println!(
        "{components} components with {calls} calls each: {work:?} in {:?}",
        start.elapsed()
    );
    work
}

fn bounded(work: &AdmissionWork, expanded_nodes: usize, has_candidates: bool) -> bool {
    work.walks == usize::from(has_candidates)
        && work.nodes == if has_candidates { expanded_nodes } else { 0 }
}

#[test]
fn expanded_style_admission_walks_at_most_once() {
    for components in [8, 64] {
        for calls in [1, 2] {
            let expanded_nodes = 1 + components * calls;
            assert!(bounded(
                &admission_work(components, calls, 1),
                expanded_nodes,
                calls == 2
            ));
        }
    }
}

fn designed(source: &str, design: Option<&str>) -> contract_syntax::File {
    let mut file = contract_syntax::parse(source).unwrap();
    file.design = design.map(|text| contract_syntax::DesignSource {
        path: "app.forma".into(),
        home: "app.forma".into(),
        text: text.into(),
        source_id: 1,
        bindable: false,
        package: None,
        root: None,
    });
    file
}

/// The components admission keeps compiled once, and its work.
fn kept(file: &contract_syntax::File) -> (Vec<String>, AdmissionWork) {
    let checked = contract_types::check(file, crate::is_module_tag).unwrap();
    let mut work = AdmissionWork::default();
    let prepared = prepare(&checked, false, &mut work);
    let kept = prepared.map_or_else(Vec::new, |p| {
        p.defs
            .into_keys()
            .map(|(name, ctx)| ctx.def_name(&name))
            .collect()
    });
    (kept, work)
}

const CHOOSING: &str = "component App\n  view\n    column\n      Badge(on=true)\n      Badge(on=false)\ncomponent Badge\n  props\n    on: bool\n  view\n    text \"Badge\" color=(on ? \"ink\" : \"accent\") margin-top=(on ? \"pad\" : \"4px\") -exact-mode=(on ? \"density=compact\" : \"density=roomy\")\n";
const CHOOSING_DESIGN: &str = "forma app\n\naxes\n  density = compact | roomy\n\ntheme\n  ink = #112233\n  accent = #445566\n  pad = 8px\n";
const OTHER_DESIGN: &str =
    "forma other\n\naxes\n  size = small | large\n\ntheme\n  gap.big = 24px\n";

#[test]
fn a_component_choosing_its_designs_tokens_and_modes_stays_compiled_once() {
    let file = designed(CHOOSING, Some(CHOOSING_DESIGN));
    assert_eq!(kept(&file).0, ["Badge"]);
    // Another design bound in its own context changes nothing for `file`.
    let other = designed(
        "component App\n  view\n    text \"x\"\n",
        Some(OTHER_DESIGN),
    );
    let mut other_cx = crate::cx::LowerCx::default();
    crate::theme::bind_axes(&mut other_cx, &other);
    let _scope = crate::theme::lint_scope(&mut other_cx, &other);
    assert_eq!(kept(&file).0, ["Badge"]);
}

#[test]
fn admission_reads_no_measures_an_earlier_design_left() {
    let source = "component App\n  view\n    column\n      Badge(on=true)\n      Badge(on=false)\ncomponent Badge\n  props\n    on: bool\n  view\n    text \"Badge\" margin-top=(on ? \"gap.big\" : \"4px\")\n";
    let file = designed(source, None);
    assert!(kept(&file).0.is_empty());
    let other = designed(
        "component App\n  view\n    text \"x\"\n",
        Some(OTHER_DESIGN),
    );
    let mut other_cx = crate::cx::LowerCx::default();
    let _scope = crate::theme::lint_scope(&mut other_cx, &other);
    assert!(crate::theme::measure_named(&other_cx, "gap.big").is_some());
    assert!(kept(&file).0.is_empty());
    let mut file_cx = crate::cx::LowerCx::default();
    let _none = crate::theme::lint_scope(&mut file_cx, &file);
    assert!(crate::theme::measure_named(&file_cx, "gap.big").is_none());
}

#[test]
fn admission_folds_the_design_only_for_a_shared_component() {
    let fonts = "font \"Bundled\"\n  400 = \"assets/fixture.ttf\"\n";
    let once = format!("{fonts}component App\n  view\n    column\n      Badge(weight=400)\n      Other()\ncomponent Badge\n  props\n    weight: number\n  view\n    text \"Badge\" font-weight=weight\ncomponent Other\n  view\n    text \"Other\"\n");
    let (kept_once, work) = kept(&designed(&once, Some(CHOOSING_DESIGN)));
    assert!(kept_once.is_empty());
    assert_eq!(work.foldings, 0);
    let shared = once.replace("      Other()\n", "      Badge(weight=700)\n");
    let (_, work) = kept(&designed(&shared, Some(CHOOSING_DESIGN)));
    assert_eq!(work.foldings, 1);
}

#[test]
fn a_repeated_expanded_style_admission_walk_exceeds_its_bound() {
    for components in [8, 64] {
        let work = admission_work(components, 2, 2);
        assert_eq!(work.walks, 2);
        assert!(!bounded(&work, 1 + components * 2, true));
    }
}

fn lower_with_census(
    source: &str,
    design: Option<&str>,
    tier: crate::ComponentTier,
    capture_census: bool,
) -> (exact_plan::Plan, Option<crate::FramingCensus>) {
    let file = designed(source, design);
    let checked = contract_types::check(&file, crate::is_module_tag).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    let mut capture = crate::LowerCapture::default();
    let options = crate::LowerOptions {
        capture_framing_census: capture_census,
        ..crate::LowerOptions::default()
    };
    let (plan, _) = crate::lower_all_with_options(
        &checked,
        &analysis,
        None,
        false,
        crate::Profile::default(),
        None,
        tier,
        options,
        Some(&mut capture),
    )
    .unwrap();
    (plan, capture.framing_census)
}

#[test]
fn repeated_component_uses_the_default_only_for_an_omitted_prop() {
    let source = r#"component App
  view
    column
      Badge()
      Badge(label="Sale")

component Badge(label: string = "New")
  view
    text label
"#;
    let lower = |src| lower_with_census(src, None, crate::ComponentTier::Frames, false).0;
    let plan = lower(source);
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(plan.component_uses.len(), 2);
    let explicit = source
        .replace("Badge()", r#"Badge(label="New")"#)
        .replace(r#" = "New""#, "");
    assert_eq!(plan, lower(&explicit));
}

#[test]
fn framing_census_is_off_by_default_and_reports_stages_reasons_and_counts() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"component App
  view
    column
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")
      Counter(label="A")
      Counter(label="B")
      CondIcon(filled=true)
      CondIcon(filled=false)
      Solo(label="one")

component ShellIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component Counter
  props
    label: string
  state count = 0
  action inc
    count = count + 1
  view
    button appearance="none" press=inc
      text `${label}:${count}`

component CondIcon
  props
    filled: bool
  view
    svg width=16 height=16 viewBox="0 0 24 24"
      if filled
        path d="M2 2h20v20H2z" fill="currentColor"
      else
        path d="M4 4h16v16H4z" fill="none" stroke="currentColor"

component Solo
  props
    label: string
  view
    text label
"##;
    // Off by default (P9): no census captured.
    let (_plan_off, census_off) =
        lower_with_census(src, Some(design), crate::ComponentTier::Frames, false);
    assert!(census_off.is_none());

    // Opt-in census captures every component's stage, span, reason, context counts, and totals.
    let (plan, census) = lower_with_census(src, Some(design), crate::ComponentTier::Frames, true);
    let census = census.expect("opt-in framing census captured");
    assert_eq!(census.plan_nodes, plan.nodes.len());
    assert_eq!(census.total_compiled_uses, plan.component_uses.len());
    assert!(!census.used_entry_fallback);
    assert_eq!(census.final_defs, vec!["Counter", "ShellIcon"]);

    let by_name = |name: &str| {
        census
            .components
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing census entry for {name}"))
    };

    let icon = by_name("ShellIcon");
    assert_eq!(icon.stage, crate::FramingStage::Display);
    assert_eq!(icon.rejection_reason, None);
    assert_eq!(icon.final_defs, vec!["ShellIcon"]);
    assert_eq!(icon.remaining_inline_uses, 0);
    assert_eq!(icon.context_counts.get("default"), Some(&4));
    assert!(icon.span.line > 1);

    let counter = by_name("Counter");
    assert_eq!(counter.stage, crate::FramingStage::Frame);
    assert_eq!(counter.rejection_reason, None);
    assert_eq!(counter.final_defs, vec!["Counter"]);
    assert_eq!(counter.remaining_inline_uses, 0);
    assert_eq!(counter.context_counts.get("default"), Some(&2));

    let cond = by_name("CondIcon");
    assert_eq!(cond.stage, crate::FramingStage::Fallback);
    assert_eq!(cond.rejection_reason.as_deref(), Some("conditional-svg"));
    assert!(cond.final_defs.is_empty());
    assert_eq!(cond.remaining_inline_uses, 2);

    let solo = by_name("Solo");
    assert_eq!(solo.stage, crate::FramingStage::Fallback);
    assert_eq!(solo.rejection_reason.as_deref(), Some("single-use"));
    assert_eq!(solo.remaining_inline_uses, 1);

    // JSON serialization round-trips cleanly.
    let json: serde_json::Value = serde_json::from_str(&census.to_json_string()).unwrap();
    assert_eq!(json["plan_nodes"].as_u64(), Some(plan.nodes.len() as u64));
    assert_eq!(json["remaining_inline_uses"].as_u64(), Some(3));

    // Inline tier records tier-inline cleanly.
    let (_inline_plan, inline_census) =
        lower_with_census(src, Some(design), crate::ComponentTier::Inline, true);
    let inline_census = inline_census.unwrap();
    assert!(inline_census.final_defs.is_empty());
    assert!(inline_census
        .components
        .iter()
        .all(|c| c.stage == crate::FramingStage::Fallback
            && c.rejection_reason.as_deref() == Some("tier-inline")));
}

#[test]
fn svg_tint_admission_accepts_direct_svg_and_path_tint_and_keeps_others_strict() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"component App
  state on = false
  state dyn_tint = "#ef4444"
  view
    column
      SvgIcon(size=16, color="#ef4444")
      SvgIcon(size=16, color="brand")
      SvgIcon(size=16, color=(on ? "#16a34a" : "#64748b"))
      SvgIcon(size=16, color=dyn_tint)
      PathIcon(size=16, color="#111111")
      PathIcon(size=16, color="brand")
      VarIcon(size=16, color="#ef4444")
      VarIcon(size=16, color="light-dark(var(--brand), #ffffff)")
      FillIcon(size=16, tint="#ef4444")
      FillIcon(size=16, tint="#2563eb")
      DerivedTintIcon(size=16, color="#ef4444")
      DerivedTintIcon(size=16, color="#2563eb")
      TextTint(label="a", color="#ef4444")
      TextTint(label="b", color="#2563eb")

component SvgIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component PathIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24"
      path d="M2 2h20v20H2z" color=color fill="currentColor"

component VarIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component FillIcon
  props
    size: number
    tint: string
  view
    svg width=size height=size viewBox="0 0 24 24"
      path d="M2 2h20v20H2z" fill=tint

component DerivedTintIcon
  props
    size: number
    color: string
  derive resolved = color
  view
    svg width=size height=size viewBox="0 0 24 24" color=resolved
      path d="M2 2h20v20H2z" fill="currentColor"

component TextTint
  props
    label: string
    color: string
  view
    text label color=color
"##;
    let (plan, census) = lower_with_census(src, Some(design), crate::ComponentTier::Frames, true);
    let census = census.unwrap();
    assert_eq!(
        census.final_defs,
        vec!["PathIcon", "SvgIcon"],
        "unexpected census: {census:#?}"
    );
    assert_eq!(plan.component_uses.len(), 5);

    let by_name = |name: &str| census.components.iter().find(|c| c.name == name).unwrap();
    let svg_icon = by_name("SvgIcon");
    assert_eq!(svg_icon.stage, crate::FramingStage::Display);
    assert_eq!(svg_icon.remaining_inline_uses, 1);
    assert_eq!(svg_icon.context_counts.get("default"), Some(&3));
    assert_eq!(svg_icon.context_counts.get("unproved_tint"), Some(&1));

    let path_icon = by_name("PathIcon");
    assert_eq!(path_icon.stage, crate::FramingStage::Display);
    assert_eq!(path_icon.remaining_inline_uses, 0);

    let var_icon = by_name("VarIcon");
    assert_eq!(var_icon.stage, crate::FramingStage::Fallback);
    assert_eq!(var_icon.remaining_inline_uses, 2);

    for strict in ["FillIcon", "DerivedTintIcon", "TextTint"] {
        let entry = by_name(strict);
        assert_eq!(entry.stage, crate::FramingStage::Fallback, "{strict}");
        assert_eq!(
            entry.rejection_reason.as_deref(),
            Some("literal-input"),
            "{strict} must keep strict literal-input rejection"
        );
    }
}

#[test]
fn selective_nested_parent_fallback_preserves_siblings_and_depth_boundary() {
    let src = r##"component App
  state dyn_tint = "#ef4444"
  view
    column
      BadButtonParent(label="bad1")
      BadButtonParent(label="bad2")
      BadTintParent(tint=dyn_tint)
      BadTintParent(tint="#2563eb")
      GoodCard(title="one")
      GoodCard(title="two")
      Badge(label="root1")
      Badge(label="root2")
      ShellIcon(size=16, color="#111111")
      ShellIcon(size=16, color="#222222")

component Badge
  props
    label: string
  view
    text label

component ShellIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component BadButtonParent
  props
    label: string
  view
    button
      Badge(label=label)

component BadTintParent
  props
    tint: string
  view
    row
      ShellIcon(size=16, color=tint)

component GoodCard
  props
    title: string
  state open = false
  action toggle
    open = !open
  view
    column
      button appearance="none" press=toggle
        Badge(label=title)
      if open
        ShellIcon(size=16, color="#16a34a")
"##;
    let (_plan, census) = lower_with_census(src, None, crate::ComponentTier::Frames, true);
    let census = census.unwrap();
    assert_eq!(census.final_defs, vec!["Badge", "GoodCard", "ShellIcon"]);
    let by_name = |name: &str| census.components.iter().find(|c| c.name == name).unwrap();
    assert_eq!(
        by_name("BadButtonParent").rejection_reason.as_deref(),
        Some("nested-parent-uncovered-body-site")
    );
    assert_eq!(
        by_name("BadTintParent").rejection_reason.as_deref(),
        Some("nested-parent-uncovered-body-site")
    );
    assert_eq!(by_name("GoodCard").stage, crate::FramingStage::Frame);
    assert_eq!(by_name("Badge").stage, crate::FramingStage::Display);
    assert_eq!(by_name("ShellIcon").stage, crate::FramingStage::Display);

    // Depth 16 vs depth 17 boundary: depth 16 compiles all 16 defs; depth 17 prunes D0 and keeps 16.
    let chain = |depth: usize| -> String {
        let mut s = String::from(
            "component App\n  view\n    column\n      D0(label=\"a\")\n      D0(label=\"b\")\n",
        );
        for i in 0..depth {
            if i + 1 < depth {
                s.push_str(&format!(
                    "component D{i}\n  props\n    label: string\n  view\n    column\n      D{}(label=label)\n",
                    i + 1
                ));
            } else {
                s.push_str(&format!(
                    "component D{i}\n  props\n    label: string\n  view\n    text label\n"
                ));
            }
        }
        s
    };
    let (p16, c16) = lower_with_census(&chain(16), None, crate::ComponentTier::Frames, true);
    assert_eq!(p16.component_defs.len(), 16);
    assert_eq!(c16.unwrap().final_defs.len(), 16);

    let (p17, c17) = lower_with_census(&chain(17), None, crate::ComponentTier::Frames, true);
    let c17 = c17.unwrap();
    assert_eq!(p17.component_defs.len(), 16);
    let d0 = c17.components.iter().find(|c| c.name == "D0").unwrap();
    assert_eq!(d0.stage, crate::FramingStage::Fallback);
    assert_eq!(d0.rejection_reason.as_deref(), Some("nested-dag-pruned"));
}
