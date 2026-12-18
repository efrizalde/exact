//! Native `#![no_std]` Core execution tests for Format-7 `component_defs`/`component_uses`
//! (`LLP 1243.002` D2, `LLP 1248` D4).

use exact_core::layout_seam::Constraints;
use exact_core_plan::{StyleColumn, COMPONENTS, DECODE_COMPONENTS};
use exact_plan::{table_id, ActionsId, Plan, PlanError};

#[test]
fn native_core_components_match_inline_and_decouple_decoder_from_execution() {
    // 1. apps/hello: zero component decoder, zero component execution.
    let hello = contract::compile("component App:\n  view:\n    text \"hello\"\n").unwrap();
    let hello_links = exact_core_link::emit(&hello).unwrap();
    assert!(!hello.uses_components_format());
    assert!(hello.component_defs.is_empty());
    assert!(
        hello_links.contains(&format!("property_mask: {},", exact_core_plan::TEXT_ROOT)),
        "{hello_links}"
    );

    // 2. Typed-route plan with 0 component defs: DECODE_COMPONENTS set, COMPONENTS unset.
    let routed = contract::compile(
        "routes nav:\n  home \"/\" Home\n  item \"/item/:id: uint\" Item\ncomponent App:\n  view:\n    column:\n      outlet\ncomponent Home:\n  view:\n    text \"home\"\ncomponent Item(id: number):\n  view:\n    text `${id}`\n",
    )
    .unwrap();
    assert!(routed.uses_components_format());
    assert!(routed.component_defs.is_empty());
    let routed_bytes = routed.encode();
    assert!(matches!(
        Plan::decode_admitted::<{ table_id::BASE_MASK }>(&routed_bytes),
        Err(PlanError::UnadmittedTable { .. })
    ));
    assert!(Plan::decode_admitted::<
        { table_id::BASE_MASK | table_id::COMPONENT_MASK | table_id::FRAMES_MASK },
    >(&routed_bytes)
    .is_ok());
    let routed_links = exact_core_link::emit(&routed).unwrap();
    let mask_line = routed_links
        .lines()
        .find(|l| l.trim_start().starts_with("property_mask:"))
        .expect("property_mask line");
    let mask: u32 = mask_line
        .split(':')
        .nth(1)
        .unwrap()
        .trim()
        .trim_end_matches(',')
        .parse()
        .unwrap();
    assert_ne!(mask & DECODE_COMPONENTS, 0, "typed route must link decoder");
    assert_eq!(
        mask & COMPONENTS,
        0,
        "0-def typed route must not link component execution"
    );

    let decoder = exact_core_plan::Links {
        property_mask: mask,
        data: None,
        ..exact_core_link::DYNAMIC
    };
    assert_eq!(decoder.selection() & exact_core_plan::SCHEDULED, 0);
    assert_eq!(
        decoder.admitted_tables_mask(),
        table_id::BASE_MASK | table_id::COMPONENT_MASK | table_id::FRAMES_MASK
    );

    // 3. Compiled-once component plan: native Core execution matches inline expansion.
    let make_src = |uses: usize| {
        let mut s = String::from(
            "component App:\n  state flipped = false\n  action toggle:\n    flipped = !flipped\n  view:\n    column:\n",
        );
        for i in 0..uses {
            let label = if i % 2 == 0 { "even" } else { "odd" };
            s.push_str(&format!("      Badge(label=\"{label}\", active=flipped)\n"));
        }
        s.push_str(
            "component Badge(label: string, active: bool):\n  derive caption = active ? `${label}!` : label\n  view:\n    row:\n      text caption\n      if active:\n        text \"on\"\n",
        );
        s
    };
    let src4 = make_src(4);
    let src40 = make_src(40);
    let compiled4 = contract::compile(&src4).unwrap();
    let inline4 = contract::compile_inline(&src4).unwrap();
    assert_eq!(compiled4.component_defs.len(), 1);
    assert_eq!(compiled4.component_uses.len(), 4);

    // Unlinked COMPONENTS must be refused by admission.
    let mut no_comp_links = exact_core_link::dynamic(StyleColumn::Web);
    no_comp_links.property_mask &= !COMPONENTS;
    let err = no_comp_links
        .admit(&compiled4)
        .unwrap()
        .require_supported()
        .expect_err("unlinked COMPONENTS must be refused");
    assert!(err.contains("components.unlinked"), "{err}");

    // Match-arm count in exact-core-link stays constant across 4 vs. 40 uses!
    let compiled40 = contract::compile(&src40).unwrap();
    assert_eq!(compiled40.component_uses.len(), 40);
    let links4 = exact_core_link::emit(&compiled4).unwrap();
    let links40 = exact_core_link::emit(&compiled40).unwrap();
    let arms4 = links4.matches(" => Ok((&[").count();
    let arms40 = links40.matches(" => Ok((&[").count();
    assert_eq!(
        arms4, arms40,
        "core-link body match arms must stay constant in use count (4 uses: {arms4}, 40 uses: {arms40})"
    );

    // Boot both compiled and inline in exact-core-plan and compare published tree text in document order.
    let texts = |s: &exact_core_plan::Session| {
        let reader = s.reader();
        let mut children: std::collections::BTreeMap<
            Option<exact_core::SlotId>,
            Vec<exact_core::SlotId>,
        > = std::collections::BTreeMap::new();
        let mut by_id = std::collections::BTreeMap::new();
        for at in 0.. {
            let Some(n) = reader.node_at(at) else { break };
            let parent = s.core().layout_output(n.id).and_then(|o| o.parent);
            children.entry(parent).or_default().push(n.id);
            by_id.insert(n.id, n.text.with_str(str::to_owned));
        }
        fn walk(
            s: &exact_core_plan::Session,
            id: exact_core::SlotId,
            children: &std::collections::BTreeMap<
                Option<exact_core::SlotId>,
                Vec<exact_core::SlotId>,
            >,
            by_id: &std::collections::BTreeMap<exact_core::SlotId, String>,
            out: &mut Vec<String>,
        ) {
            if let Some(t) = by_id.get(&id) {
                if !t.is_empty() {
                    out.push(t.clone());
                }
            }
            if let Some(col) = s.core().collection(id) {
                for child in col.iter() {
                    walk(s, child, children, by_id, out);
                }
            }
            if let Some(kids) = children.get(&Some(id)) {
                for &child in kids {
                    if !s
                        .core()
                        .collection(id)
                        .is_some_and(|col| col.iter().any(|c| c == child))
                    {
                        walk(s, child, children, by_id, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for &root in children.get(&None).map_or(&[][..], Vec::as_slice) {
            walk(s, root, &children, &by_id, &mut out);
        }
        out
    };
    let mut s_comp = exact_core_link::boot(
        compiled4.clone(),
        1,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    let mut s_inl = exact_core_link::boot(
        inline4.clone(),
        2,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(texts(&s_comp), texts(&s_inl), "boot texts must match");
    assert_eq!(texts(&s_comp), vec!["even", "odd", "even", "odd"]);

    s_comp.action(ActionsId(0), &[]).unwrap();
    s_inl.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        texts(&s_comp),
        texts(&s_inl),
        "post-toggle texts must match"
    );
    assert_eq!(
        texts(&s_comp),
        vec!["even!", "on", "odd!", "on", "even!", "on", "odd!", "on"]
    );

    // W1 seed: swapping prop arguments on use 0 breaks parity with inline.
    let pair_src = "component App:\n  view:\n    column:\n      Pair(a=\"alpha\", b=\"beta\")\n      Pair(a=\"gamma\", b=\"delta\")\ncomponent Pair(a: string, b: string):\n  view:\n    row:\n      text a\n      text b\n";
    let mut pair_c = contract::compile(pair_src).unwrap();
    let r = pair_c.component_uses[0].args;
    pair_c.args.swap(r.start as usize, r.start as usize + 1);
    let s_seeded = exact_core_link::boot(
        pair_c,
        3,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(texts(&s_seeded), vec!["beta", "alpha", "gamma", "delta"]);
}

/// Slice B (`LLP 1243.002` D1/D2): native `#![no_std]` Core execution of framed components
/// covering:
/// 1. Local `state` + local `action` + `button(press=...)` (isolated per sibling use).
/// 2. Typed curried `action(string)` props (`open(card.handle)` / `pick(label)`).
/// 3. Nested DAG `component_uses` (`Outer` -> `Inner`).
/// 4. Dual-branch `slot` / `Node::Children` wrappers at depth 12 (defeating $O(2^D)$ blowup).
#[test]
fn slice_b_framed_components_execute_natively_and_match_inline_parity() {
    use contract::ComponentTier;
    use exact_plan::EventKind;

    let compile_at =
        |src: &str, tier: ComponentTier| -> Plan { contract::compile_at_tier(src, tier).unwrap() };

    let collect_texts = |s: &exact_core_plan::Session| {
        let reader = s.reader();
        let mut children: std::collections::BTreeMap<
            Option<exact_core::SlotId>,
            Vec<exact_core::SlotId>,
        > = std::collections::BTreeMap::new();
        let mut by_id = std::collections::BTreeMap::new();
        for at in 0.. {
            let Some(n) = reader.node_at(at) else { break };
            let parent = s.core().layout_output(n.id).and_then(|o| o.parent);
            children.entry(parent).or_default().push(n.id);
            by_id.insert(n.id, n.text.with_str(str::to_owned));
        }
        fn walk(
            s: &exact_core_plan::Session,
            id: exact_core::SlotId,
            children: &std::collections::BTreeMap<
                Option<exact_core::SlotId>,
                Vec<exact_core::SlotId>,
            >,
            by_id: &std::collections::BTreeMap<exact_core::SlotId, String>,
            out: &mut Vec<String>,
        ) {
            if let Some(t) = by_id.get(&id) {
                if !t.is_empty() {
                    out.push(t.clone());
                }
            }
            if let Some(col) = s.core().collection(id) {
                for child in col.iter() {
                    walk(s, child, children, by_id, out);
                }
            }
            if let Some(kids) = children.get(&Some(id)) {
                for &child in kids {
                    if !s
                        .core()
                        .collection(id)
                        .is_some_and(|col| col.iter().any(|c| c == child))
                    {
                        walk(s, child, children, by_id, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for &root in children.get(&None).map_or(&[][..], Vec::as_slice) {
            walk(s, root, &children, &by_id, &mut out);
        }
        out
    };

    // 1 + 2 + 3: stateful sibling cards + curried action(string) prop + nested pure child.
    let app_src = r#"
component App:
  state picked = "none"
  action choose(id: string):
    picked = id
  view:
    column:
      text `picked:${picked}`
      ItemCard(id="alpha", title="Alpha", onPick=choose)
      ItemCard(id="beta", title="Beta", onPick=choose)

component Tag(label: string):
  view:
    text `[${label}]`

component ItemCard(id: string, title: string, onPick: action(string)):
  state open = false
  action toggle:
    open = !open
  derive header = open ? `${title}:open` : `${title}:closed`
  view:
    column:
      button(press=toggle, testId=`toggle-${id}`, appearance="none"):
        text header
      if open:
        Tag(label=id)
      button(press=onPick(id), testId=`pick-${id}`, appearance="none"):
        text `pick:${id}`
"#;
    let framed = compile_at(app_src, ComponentTier::Frames);
    let inline = compile_at(app_src, ComponentTier::Inline);
    assert!(framed.uses_frames_format(), "must populate FRAMES_MASK");
    assert!(
        !framed.component_def_frames.is_empty(),
        "ItemCard must emit component_def_frames"
    );
    assert!(
        !framed.component_use_frames.is_empty(),
        "ItemCard uses must emit component_use_frames"
    );
    // Roundtrip encode/decode via Format-7 admitted mask.
    let framed_bytes = framed.encode();
    assert!(matches!(
        Plan::decode_admitted::<{ table_id::BASE_MASK }>(&framed_bytes),
        Err(PlanError::UnadmittedTable { .. })
    ));
    let decoded = Plan::decode_admitted::<
        { table_id::BASE_MASK | table_id::COMPONENT_MASK | table_id::FRAMES_MASK },
    >(&framed_bytes)
    .expect("framed plan decodes cleanly");
    assert_eq!(decoded.encode(), framed_bytes);

    let mut s_framed = exact_core_link::boot(
        decoded,
        10,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    let mut s_inline = exact_core_link::boot(
        inline,
        11,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(collect_texts(&s_framed), collect_texts(&s_inline));

    // Toggle only alpha: beta must remain closed!
    let t_f = s_framed.target("toggle-alpha").unwrap();
    let t_i = s_inline.target("toggle-alpha").unwrap();
    s_framed.dispatch(t_f, EventKind::Press, None).unwrap();
    s_inline.dispatch(t_i, EventKind::Press, None).unwrap();
    assert_eq!(collect_texts(&s_framed), collect_texts(&s_inline));
    assert!(collect_texts(&s_framed).contains(&"Alpha:open".to_string()));
    assert!(collect_texts(&s_framed).contains(&"[alpha]".to_string()));
    assert!(collect_texts(&s_framed).contains(&"Beta:closed".to_string()));

    // Trigger curried action prop `onPick("beta")` -> updates root `picked` to `"beta"`.
    let p_f = s_framed.target("pick-beta").unwrap();
    let p_i = s_inline.target("pick-beta").unwrap();
    s_framed.dispatch(p_f, EventKind::Press, None).unwrap();
    s_inline.dispatch(p_i, EventKind::Press, None).unwrap();
    assert_eq!(collect_texts(&s_framed), collect_texts(&s_inline));
    assert!(
        collect_texts(&s_framed).contains(&"picked:beta".to_string()),
        "got {:?}",
        collect_texts(&s_framed)
    );

    // 4. Curve D: binary-branch `slot` wrappers at depth 12 — must stay < 15 KB!
    let mut curve_d = String::from(
        "component App:\n  view:\n    column:\n      L0():\n        text \"leaf\"\n      L0():\n        text \"leaf2\"\n",
    );
    for d in 0..12 {
        let next = if d + 1 < 12 {
            format!(
                "      L{}():\n        children\n      L{}():\n        children\n",
                d + 1,
                d + 1
            )
        } else {
            "      children\n      children\n".to_string()
        };
        curve_d.push_str(&format!(
            "component L{d}:\n  slot\n  view:\n    column:\n{next}"
        ));
    }
    let curve_d_framed = compile_at(&curve_d, ComponentTier::Frames);
    let curve_d_bytes = curve_d_framed.encode();
    eprintln!(
        "Curve D depth-12 framed .plan = {} B ({} defs, {} uses, {} slots)",
        curve_d_bytes.len(),
        curve_d_framed.component_defs.len(),
        curve_d_framed.component_uses.len(),
        curve_d_framed.component_slots.len()
    );
    assert!(
        curve_d_framed.uses_frames_format(),
        "Curve D must populate FRAMES_MASK"
    );
    assert!(
        !curve_d_framed.component_slots.is_empty(),
        "Curve D must emit component_slots"
    );
    assert!(
        curve_d_bytes.len() < 15_000,
        "Curve D depth-12 framed .plan must be < 15 KB (got {} B)",
        curve_d_bytes.len()
    );
    // Depth-3 binary-branch slot parity against inline oracle!
    let slot3 = "component App:\n  view:\n    column:\n      W0():\n        text \"A\"\n      W0():\n        text \"B\"\ncomponent W0:\n  slot\n  view:\n    column:\n      W1():\n        children\n      W1():\n        children\ncomponent W1:\n  slot\n  view:\n    row:\n      children\n      children\n";
    let slot3_f = compile_at(slot3, ComponentTier::Frames);
    let slot3_i = compile_at(slot3, ComponentTier::Inline);
    let sf = exact_core_link::boot(
        slot3_f,
        12,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    let si = exact_core_link::boot(
        slot3_i,
        13,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    assert_eq!(collect_texts(&sf), collect_texts(&si));
    assert_eq!(
        collect_texts(&sf),
        vec!["A", "A", "A", "A", "B", "B", "B", "B"]
    );
}

#[test]
fn svg_tint_compiled_component_matches_inline_across_core_link_and_boot() {
    use contract::ComponentTier;

    let src = r##"theme:
  brand = #2563eb

component App:
  view:
    column:
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let framed = contract::compile_at_tier(src, ComponentTier::Frames).unwrap();
    let inline = contract::compile_at_tier(src, ComponentTier::Inline).unwrap();
    assert_eq!(framed.component_defs.len(), 1);
    assert_eq!(framed.component_uses.len(), 4);

    // Static `#![no_std]` link emission succeeds on the compiled SVG tint def.
    let emitted = exact_core_link::emit(&framed).unwrap();
    assert!(emitted.contains("property_mask:"), "{emitted}");

    // Boot both plans in exact-core-plan and verify identical published node properties.
    let s_framed = exact_core_link::boot(
        framed,
        20,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    let s_inline = exact_core_link::boot(
        inline,
        21,
        Constraints::new(400 * 64, 600 * 64),
        StyleColumn::Web,
    )
    .unwrap();
    let node_props = |s: &exact_core_plan::Session| {
        let reader = s.reader();
        let mut children: std::collections::BTreeMap<
            Option<exact_core::SlotId>,
            Vec<exact_core::SlotId>,
        > = std::collections::BTreeMap::new();
        let mut by_id = std::collections::BTreeMap::new();
        for at in 0.. {
            let Some(n) = reader.node_at(at) else { break };
            let parent = s.core().layout_output(n.id).and_then(|o| o.parent);
            children.entry(parent).or_default().push(n.id);
            by_id.insert(
                n.id,
                n.layout.map(|l| {
                    (
                        l.text.colour(),
                        l.text.paired_ink(),
                        l.color,
                        l.dark,
                        l.rect.width,
                        l.rect.height,
                    )
                }),
            );
        }
        fn walk(
            s: &exact_core_plan::Session,
            id: exact_core::SlotId,
            children: &std::collections::BTreeMap<
                Option<exact_core::SlotId>,
                Vec<exact_core::SlotId>,
            >,
            by_id: &std::collections::BTreeMap<
                exact_core::SlotId,
                Option<(bool, bool, u32, u32, i32, i32)>,
            >,
            out: &mut Vec<Option<(bool, bool, u32, u32, i32, i32)>>,
        ) {
            if let Some(p) = by_id.get(&id) {
                out.push(*p);
            }
            if let Some(col) = s.core().collection(id) {
                for child in col.iter() {
                    walk(s, child, children, by_id, out);
                }
            }
            if let Some(kids) = children.get(&Some(id)) {
                for &child in kids {
                    if !s
                        .core()
                        .collection(id)
                        .is_some_and(|col| col.iter().any(|c| c == child))
                    {
                        walk(s, child, children, by_id, out);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for &root in children.get(&None).map_or(&[][..], Vec::as_slice) {
            walk(s, root, &children, &by_id, &mut out);
        }
        out
    };
    let pf = node_props(&s_framed);
    let pi = node_props(&s_inline);
    assert_eq!(
        pf, pi,
        "compiled SVG tint properties must match inline in Core"
    );
    assert!(
        pf.iter().filter(|x| x.is_some_and(|t| t.0 || t.1)).count() >= 3,
        "expected distinct resolved tint colors on mounted SVG nodes: {pf:?}"
    );
}
