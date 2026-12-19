use super::*;
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{BindingKind, BindingsId, BindingsRow, NodesId, TypeKind};
use exact_schema::{NodeType, PropId, StyleId};

#[test]
fn indexed_repeated_bindings_keep_exact_counts_sites_and_fail_closed_verdicts() {
    let seed = hello();
    let style = |id: StyleId, expr: Code, written: bool| BindingsRow {
        kind: BindingKind::Style,
        id: id as u16,
        written,
        expr,
    };
    let prop = |id: PropId, expr: Code| BindingsRow {
        kind: BindingKind::Prop,
        id: id as u16,
        written: true,
        expr,
    };

    // Build >4096 bindings so Plan::decode indexes p.bindings (Storage::Indexed).
    let build_indexed = |extra_invalid: Option<&str>| -> (Plan, Plan) {
        let mut b = PlanBuilder::new(seed.kernel_schema_digest, seed.compiler_identity);
        let pad_code = b.constant(&Value::str("8px"));
        let bg_code = b.constant(&Value::str("#112233"));
        let bad_safe = b.constant(&Value::str("not-an-edge"));
        let bad_bg_img = b.constant(&Value::str("linear-gradient(#000, #fff)"));
        let bad_rev = b.constant(&Value::str("row-reverse"));
        let text_code = b.constant(&Value::str("hello"));

        let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let pair = [
            style(StyleId::PaddingLeft, pad_code, true),
            style(StyleId::BackgroundColor, bg_code, false),
        ];
        for i in 0..2200 {
            b.node(
                NodeType::View as u8,
                Some(root),
                None,
                i as u32,
                &pair,
                &[],
                None,
            );
        }
        match extra_invalid {
            Some("safe_area") => {
                let row = [style(StyleId::SafeArea, bad_safe, true)];
                for i in 0..3 {
                    b.node(
                        NodeType::View as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            Some("bg_image_on_text") => {
                let rows = [
                    prop(PropId::Text, text_code),
                    style(StyleId::BackgroundImage, bad_bg_img, true),
                ];
                for i in 0..2 {
                    b.node(
                        NodeType::Text as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &rows,
                        &[],
                        None,
                    );
                }
            }
            Some("reverse_scroll") => {
                let row = [style(StyleId::FlexDirection, bad_rev, true)];
                for i in 0..2 {
                    b.node(
                        NodeType::ScrollView as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            Some("bad_overflow_x") => {
                let t_num = b.primitive(TypeKind::Number);
                let init = b.constant(&Value::Number(0.0));
                let s = b.slot("x", t_num, init);
                let mut asm = Asm::new();
                asm.load_slot(s);
                let expr = b.code(asm);
                let row = [style(StyleId::OverflowX, expr, true)];
                for i in 0..2 {
                    b.node(
                        NodeType::View as u8,
                        Some(root),
                        None,
                        2200 + i,
                        &row,
                        &[],
                        None,
                    );
                }
            }
            _ => {}
        }
        let owned = b.finish().unwrap();
        let bytes = owned.encode();
        let indexed = Plan::decode(&bytes).unwrap();
        assert!(indexed.bindings.fact_slots().0 < indexed.bindings.len());
        (owned, indexed)
    };

    // 1. Positive parity between Storage::Owned and Storage::Indexed.
    let (owned, indexed) = build_indexed(None);
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert!(a_indexed.missing.is_empty(), "{:?}", a_indexed.missing);
    assert_eq!(a_owned.used, a_indexed.used);
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(a_indexed.used["style.padding_left"], 2200);
    assert_eq!(a_indexed.used["style-binding.implied"], 2200);

    // 2. Repeated invalid SafeArea value reports every wire BindingsId and exact count.
    let (owned, indexed) = build_indexed(Some("safe_area"));
    let mut owned_sites = Vec::new();
    let mut indexed_sites = Vec::new();
    let a_owned = DYNAMIC
        .admit_with_sites(&owned, |s, k| {
            if k == "value.style.safe_area" {
                owned_sites.push(s);
            }
        })
        .unwrap();
    let a_indexed = DYNAMIC
        .admit_with_sites(&indexed, |s, k| {
            if k == "value.style.safe_area" {
                indexed_sites.push(s);
            }
        })
        .unwrap();
    assert_eq!(a_indexed.missing.get("value.style.safe_area"), Some(&6));
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(owned_sites.len(), 6);
    assert_eq!(owned_sites, indexed_sites);
    let distinct_ids: BTreeSet<_> = indexed_sites
        .iter()
        .filter_map(|s| match *s {
            AdmissionSite::Binding(BindingsId(id)) => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(distinct_ids.len(), 3);

    // 3. Repeated node-specific refusals (BackgroundImage on Text, row-reverse on ScrollView).
    let (owned, indexed) = build_indexed(Some("bg_image_on_text"));
    let mut sites = Vec::new();
    let a_owned = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &owned, |_, _| {})
        .unwrap();
    let a_indexed = DYNAMIC
        .admit_on(AdmissionHost::AppKit, &indexed, |s, k| {
            if k == "value.style.background_image" {
                sites.push(s);
            }
        })
        .unwrap();
    assert_eq!(
        a_indexed.missing.get("value.style.background_image"),
        Some(&2)
    );
    assert_eq!(a_owned.missing, a_indexed.missing);
    assert_eq!(sites.len(), 2);
    assert!(sites
        .iter()
        .all(|s| matches!(s, AdmissionSite::NodeBinding(NodesId(_), BindingsId(_)))));

    let (owned, indexed) = build_indexed(Some("reverse_scroll"));
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert_eq!(a_indexed.missing.get("layout.reverse-scroll"), Some(&2));
    assert_eq!(a_owned.missing, a_indexed.missing);

    // 4. Repeated invalid computed OverflowX reports refused_axes per wire BindingsId.
    let (owned, indexed) = build_indexed(Some("bad_overflow_x"));
    let a_owned = DYNAMIC.admit(&owned).unwrap();
    let a_indexed = DYNAMIC.admit(&indexed).unwrap();
    assert_eq!(a_indexed.missing.get("style-binding.computed"), Some(&2));
    assert_eq!(a_owned.missing, a_indexed.missing);

    // 5. Repeated unlinked product body charges every reference in evaluator.body-unlinked.
    let mut b = PlanBuilder::new(seed.kernel_schema_digest, seed.compiler_identity);
    let t_str = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str("hi"));
    let s = b.slot("label", t_str, init);
    let mut asm = Asm::new();
    asm.load_slot(s);
    let load_label = b.code(asm);
    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let row = [prop(PropId::Text, load_label)];
    for i in 0..10 {
        b.node(NodeType::Text as u8, Some(root), None, i, &row, &[], None);
    }
    let stateful = b.finish().unwrap();
    const PROD: Product = Product {
        flex: true,
        grid: true,
        buttons: true,
        bound_edges: &[],
    };
    fn admit_without_load_slot(code: &[u8]) -> bool {
        code.first() != Some(&(Opcode::LoadSlot as u8))
    }
    fn reject_load_slot(code: &[u8]) -> Result<Vec<exact_core_eval::Step>, String> {
        if admit_without_load_slot(code) {
            exact_core_eval::lower(code)
        } else {
            Err("unlinked".into())
        }
    }
    let unlinked_product = Links {
        product: Some(&PROD),
        body: Bodies {
            admits: Some(admit_without_load_slot),
            lower: reject_load_slot,
        },
        ..DYNAMIC
    };
    let a = unlinked_product.admit(&stateful).unwrap();
    assert_eq!(a.missing.get("evaluator.body-unlinked"), Some(&10));
}

#[test]
fn a_product_checks_each_nonempty_range_once_and_counts_every_reference() {
    use exact_plan::ArgsRow;
    thread_local! {
        static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let mut plan = contract::compile(include_str!(
        "../../core-link/tests/fixtures/state.contract"
    ))
    .unwrap();
    let offset = plan.code.len() as u32;
    plan.code.to_mut().extend([Opcode::Return as u8; 2]);
    let short = Code { offset, len: 1 };
    let long = Code { offset, len: 2 };
    let other = Code {
        offset: offset + 1,
        len: 1,
    };
    plan.args = [short, long, other, short, long]
        .map(|expr| ArgsRow { expr })
        .to_vec();
    let mut ranges = BTreeSet::new();
    plan.each_code(&mut |c| {
        if c.len != 0 {
            ranges.insert((c.offset, c.len));
        }
    });
    let product = Links {
        body: Bodies {
            admits: Some(|wire| {
                assert!(!wire.is_empty());
                CHECKS.set(CHECKS.get() + 1);
                wire != [Opcode::Return as u8; 2]
            }),
            lower: |_| panic!("inspection must not lower steps"),
        },
        product: Some(&Product {
            flex: false,
            grid: false,
            buttons: false,
            bound_edges: &[],
        }),
        ..DYNAMIC
    };
    let dynamic = DYNAMIC.admit(&plan).unwrap();
    CHECKS.set(0);
    let report = product.admit(&plan).unwrap();
    assert_eq!(CHECKS.get(), ranges.len());
    assert_eq!(report.used["opcode.Return"], dynamic.used["opcode.Return"]);
    assert_eq!(
        report.missing,
        Counts::from([("evaluator.body-unlinked".into(), 2)])
    );
}

#[test]
fn native_dialog_sheets_admit_closed_heights_and_grabbers() {
    let compile = |node: &str, attrs: &str| {
        contract::compile(&format!(
            "component App\n  view\n    column\n      {node} {attrs}\n        text \"Contents\"\n"
        ))
        .unwrap()
    };
    let inspect = |plan: &Plan, host| DYNAMIC.admit_on(host, plan, |_, _| {}).unwrap().missing;
    let dialog = r#"dialog id="sheet""#;
    let sheet_hosts = [
        AdmissionHost::UIKit,
        AdmissionHost::AppKit,
        AdmissionHost::AndroidCanvas,
    ];
    let mask = |attrs| native_tables::selection_for_native(&compile(dialog, attrs), false);
    let reader = mask(r#"closedby="none""#);
    assert_ne!(mask(""), reader);
    assert_eq!(mask(r#"navigationGrabber="visible""#), reader);
    assert_eq!(mask(r#"navigationDetent="large""#), reader);
    for heights in [
        "",
        "medium",
        "large",
        "medium large",
        "  medium   large  ",
        "fit-content",
        "fit-content large",
        "45% large",
        "20% medium 100%",
        "128.5 300 large",
    ] {
        for grabber in ["auto", "visible", "hidden"] {
            let plan = compile(
                dialog,
                &format!(r#"navigationDetent="{heights}" navigationGrabber="{grabber}""#),
            );
            for host in sheet_hosts {
                let gaps = inspect(&plan, host);
                assert!(gaps.is_empty(), "{heights}/{grabber}: {gaps:?}");
            }
        }
    }
    let attrs = r#"navigationDetent="medium large" navigationGrabber="hidden""#;
    let refused = |plan: &Plan, host| {
        let gaps = inspect(plan, host);
        for key in ["prop.navigationDetent", "prop.navigationGrabber"] {
            assert_eq!(gaps.get(key), Some(&1), "{key}: {gaps:?}");
        }
    };
    refused(&compile(dialog, attrs), AdmissionHost::Portable);
    for node in [
        "column",
        r#"column navigationKey="route""#,
        r#"dialog id="sheet" popover="auto""#,
    ] {
        let plan = compile(node, attrs);
        for host in sheet_hosts {
            refused(&plan, host);
        }
    }
    let alert = contract::compile(&format!(
        r#"component App
  view
    dialog id="alert" role="alertdialog" aria-label="Notice" {attrs}
      text "Complete"
      button commandfor="alert" command="close"
        text "OK"
"#
    ))
    .unwrap();
    let titled_alert = contract::compile(&format!(
        r#"component App
  view
    column
      dialog id="sheet" role="alertdialog" {attrs}
        text "Title"
        text "Contents"
        button "OK" commandfor="sheet" command="close"
"#
    ))
    .unwrap();
    for host in sheet_hosts {
        refused(&alert, host);
        refused(&titled_alert, host);
    }
    let mut branch = contract::compile(
        r#"component App
  state compact = false
  action toggle
    compact = !compact
  view
    column
      button "Toggle" press=toggle
      dialog id="sheet" navigationDetent=(compact ? "240" : "medium large")
        text "Contents"
"#,
    )
    .unwrap();
    let index = branch.strings.iter().position(|s| s == "240").unwrap();
    branch.strings.set(index, "-1");
    for host in sheet_hosts {
        assert_eq!(
            inspect(&branch, host).get("value.prop.navigationDetent"),
            Some(&1)
        );
    }
    // Seed malformed plan literals after lowering, which also checks authored literals.
    let plan = compile(dialog, attrs);
    let reject = |word: &str, bad: &str, key: &str| {
        let mut seeded = plan.clone();
        let index = plan.strings.iter().position(|s| s == word).unwrap();
        seeded.strings.set(index, bad);
        for host in sheet_hosts {
            let gaps = inspect(&seeded, host);
            assert_eq!(gaps.get(key), Some(&1), "{bad}: {gaps:?}");
        }
    };
    for bad in [
        "medium, large",
        "300px",
        "300pt",
        "large medium",
        "0%",
        "101%",
        "fit-content medium",
    ] {
        reject("medium large", bad, "value.prop.navigationDetent");
    }
    reject("hidden", "shown", "value.prop.navigationGrabber");
}

#[test]
fn android_open_url_needs_the_command_drain() {
    let compile = |args: &str| {
        contract::compile(&format!(
            "component App:\n  action go:\n    openURL({args})\n  view:\n    button id=\"status\" press=go:\n      text \"Open\"\n"
        )).unwrap()
    };
    let open = compile("\"app-settings:\"");
    let reply = compile("\"https://example.com\", \"status\"");
    assert!(open_url_required(&open) && !open_url_required(&reply));
    for host in [AdmissionHost::AndroidCanvas, AdmissionHost::Portable] {
        for drain in [false, true] {
            let mut links = DYNAMIC;
            links.property_mask |= TEXT_ROOT | IMAGE_ERRORS | ORIENTATIONLOCK;
            if drain {
                links.property_mask |= HOST_COMMANDS;
            }
            let missing =
                |plan: &exact_plan::Plan| links.admit_on(host, plan, |_, _| {}).unwrap().missing;
            let bridge = host == AdmissionHost::AndroidCanvas && support::URL_ROWS;
            assert_eq!(
                missing(&open).contains_key("command.openURL"),
                !(bridge && drain)
            );
            let refused = missing(&reply);
            assert_eq!(refused.contains_key("command.openURL.reply"), bridge);
            assert_eq!(refused.contains_key("command.openURL"), !bridge);
        }
    }
}

#[test]
fn orientationlock_requires_its_own_consumer_and_a_wired_host() {
    let plan = contract::compile(
        "component App\n  view\n    column orientationlock=\"current\"\n      text \"a\"\n",
    )
    .unwrap();
    assert!(orientationlock_required(&plan));
    assert!(!wakelock_required(&plan));
    check_screen_column(PropId::Orientationlock, support::ORIENTATION_ROWS);
    // A reader cannot consume a column the product omitted.
    let without_columns = DYNAMIC
        .with_orientationlock(true)
        .admit_linked::<false, 0>(&plan)
        .unwrap();
    assert!(without_columns.missing.contains_key("prop.orientationlock"));
    for (name, host) in SCREEN_HOSTS {
        for linked in [false, true] {
            let links = DYNAMIC.with_wakelock(!linked).with_orientationlock(linked);
            let admission = links.admit_on(host, &plan, |_, _| {}).unwrap();
            let allowed = linked
                && support::ORIENTATION_ROWS
                && matches!(host, AdmissionHost::UIKit | AdmissionHost::Portable);
            assert_eq!(
                admission.missing.contains_key("prop.orientationlock"),
                !allowed,
                "{name} linked={linked}"
            );
            assert_eq!(links.selection(), DYNAMIC.selection());
        }
    }
}
