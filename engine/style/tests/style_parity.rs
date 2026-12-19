//! Parity and edge-case tests for `exact-style` property lookup, pre-decoded
//! `SelectionTable`, iterative inheritance traces, and token-mode resolution.
use exact_core_engine::{Compiled, CoreEngine};
use exact_engine_api::{Answered, Engine, Question};
use exact_kernel_style::{PropId, StyleId};
use exact_style::{read_trace, style_property, SelectionTable, StyleRead};
use exact_style_api::{SelectionInput, StyleOrigin};
use std::fs;

#[test]
fn style_property_resolves_every_schema_style_and_distinguishes_props_and_typos() {
    for id in StyleId::ALL {
        assert_eq!(
            style_property(id.name()),
            Ok(id),
            "failed for {}",
            id.name()
        );
    }
    for prop in PropId::ALL {
        if StyleId::from_name(prop.name()).is_none() {
            let err = style_property(prop.name()).unwrap_err();
            assert!(
                err.contains("is a property, not a style"),
                "unexpected error for prop `{}`: {err}",
                prop.name()
            );
        }
    }
    let typo = style_property("text_colr").unwrap_err();
    assert!(
        typo.contains("near names:") && typo.contains("text_color"),
        "{typo}"
    );
}

#[test]
fn selection_table_roundtrips_selections_tokens_and_deep_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.forma"),
        r#"forma parity

axes
  density = compact | roomy

dials
  accent: color = inherit

theme
  small = 4px
  large = 16px
  inkBase = #2563eb
  inkAlt = #60a5fa
  space.pad = small
    when density=roomy: large
  brand.accent = inkBase
    when density=roomy: inkAlt
  control.accent = accent
"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r##"style Active:
  opacity=0.75

style Idle:
  opacity=0.25

component App:
  state active = true
  derive isActive = active
  view:
    column gap="space.pad" -exact-mode="density=roomy" testId="root":
      column color="brand.accent" testId="mid1":
        column:
          text "Leaf" testId="leaf"
      text "Cond" max-width=100000000000000000000 class=(isActive ? Active : Idle) testId="cond"
"##,
    )
    .unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Parity","app":{"id":"dev.exact.parity","name":"Parity"}}"#,
    )
    .unwrap();

    let entry = app.join("app.contract");
    let (source_plan, map) = contract::compile_path_mapped(&entry).unwrap();
    let plan_bytes = source_plan.encode();
    let bytes = map.selection_table(&plan_bytes, app).unwrap();
    let table = SelectionTable::read(&bytes, &plan_bytes).unwrap();

    let compiled = Compiled::new(&entry).unwrap();
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    engine.open("/").unwrap();

    fn find(engine: &mut impl Engine, id: &str) -> u32 {
        let Answered::Node(Some(node)) =
            engine.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("missing node {id}");
        };
        node
    }

    let root = find(&mut engine, "root");
    let mid1 = find(&mut engine, "mid1");
    let leaf = find(&mut engine, "leaf");
    let cond = find(&mut engine, "cond");

    let snap = engine.style_snapshot().unwrap();

    // Inherited trace resolves from nested leaf directly to declaring ancestor `mid1` (Token + mode)
    let color_trace = read_trace(&snap, snap.plan(), leaf, "text_color", &table).unwrap();
    assert_eq!(color_trace.len(), 2);
    assert_eq!(color_trace[0].node, leaf);
    assert!(matches!(
        color_trace[0].origin,
        StyleOrigin::Inherited { node, .. } if node == mid1
    ));
    assert_eq!(color_trace[1].node, mid1);
    assert_eq!(color_trace[1].value, "#60a5faff");
    assert!(matches!(
        color_trace[1].origin,
        StyleOrigin::Token { ref name, ref links, .. } if name == "brand.accent" && !links.is_empty()
    ));

    // Token mode selection parity: public `token_selection` JSON agrees with `read_trace`.
    let gap_trace = read_trace(&snap, snap.plan(), root, "row_gap", &table).unwrap();
    assert_eq!(gap_trace.len(), 1);
    assert_eq!(gap_trace[0].value, "16px");
    let sel = gap_trace[0].selection.as_ref().expect("mode selection");
    let token_idx = snap
        .plan()
        .theme
        .iter()
        .position(|t| snap.plan().str(t.name) == "space.pad")
        .unwrap();
    let tok_json = table
        .token_selection(token_idx, snap.tuple_at(root) as usize, false)
        .expect("token_selection json");
    assert_eq!(tok_json["winner"].as_u64(), sel.winner.map(|w| w as u64));

    let width = read_trace(&snap, snap.plan(), cond, "max_width", &table).unwrap();
    assert_eq!(width[0].value, "1.0000000200408773e+20px");

    // Conditional selection through a derive (`isActive` -> `active`)
    let cond_trace = read_trace(&snap, snap.plan(), cond, "opacity", &table).unwrap();
    assert_eq!(cond_trace.len(), 1);
    assert_eq!(cond_trace[0].value, "0.75");
    let cond_sel = cond_trace[0].selection.as_ref().expect("cond selection");
    assert_eq!(cond_sel.winner, Some(0));
    assert!(cond_sel.inputs.iter().any(|i| match i {
        SelectionInput::Condition { value: true, reads } => reads.iter().any(|r| r == "active"),
        _ => false,
    }));

    // StyleRead::style_trace_from matches direct read_trace bit-for-bit.
    let via_trait = engine.style_trace_from(cond, "opacity", &bytes).unwrap();
    assert_eq!(via_trait, cond_trace);
}

#[test]
fn read_trace_reports_omitted_dial_chain_with_default_origin() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.forma"),
        "forma omit\n\ndials\n  accent: color = inherit\n\ntheme\n  control.accent = accent\n",
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    column:\n      button color=\"control.accent\" testId=\"omit\":\n        text \"Action\"\n",
    )
    .unwrap();
    let entry = app.join("app.contract");
    let (plan, map) = contract::compile_path_mapped(&entry).unwrap();
    let plan_bytes = plan.encode();
    let bytes = map.selection_table(&plan_bytes, app).unwrap();
    let table = SelectionTable::read(&bytes, &plan_bytes).unwrap();

    let compiled = Compiled::new(&entry).unwrap();
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    engine.open("/").unwrap();
    let Answered::Node(Some(omit)) = engine
        .sync(Question::Find {
            test_id: "omit".into(),
        })
        .unwrap()
    else {
        panic!("missing omit button");
    };
    let snap = engine.style_snapshot().unwrap();
    let trace = read_trace(&snap, snap.plan(), omit, "text_color", &table).unwrap();
    assert!(
        matches!(
            trace[0].origin,
            StyleOrigin::Omitted { ref record, .. }
                if record.token == "control.accent" && record.dial == "accent"
        ),
        "unexpected origin: {:?}",
        trace[0].origin
    );
    assert_eq!(
        engine.style_trace_from(omit, "text_color", &bytes).unwrap(),
        trace
    );
}

#[test]
fn selection_table_rejects_truncation_and_bad_digest() {
    assert!(SelectionTable::read(b"XST\x02short", b"").is_err());
    let mut bad_hash = vec![0u8; 80];
    bad_hash[..4].copy_from_slice(b"XST\x02");
    assert!(SelectionTable::read(&bad_hash, b"").is_err());
}
