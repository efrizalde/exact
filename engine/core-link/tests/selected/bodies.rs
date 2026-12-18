use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, Plan, Stdlib, TypeKind, Value};

#[test]
fn development_links_do_not_embed_app_operands_or_change_other_selections() {
    let app = |n: u32| {
        contract::compile(&format!(
            "component App:\n  state n = 0\n  action increment:\n    n = n + {n}\n  view:\n    button n.toString() press=increment\n"
        ))
        .unwrap()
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
        assert!(dev.contains("lower: exact_core_eval::lower"));
        assert!(dev.contains("opcodes: exact_core_eval::supports"));
    }
    let android = |p: &Plan| exact_core_link::emit_module_development(p, false, false).unwrap();
    assert_eq!(android(&first), android(&second));
    let plain = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    assert_ne!(android(&first), android(&plain));
    assert!(!android(&plain).contains("lower: exact_core_eval::lower"));
}

fn plan_with_literal_bodies(total_bodies: usize) -> Plan {
    let base = contract::compile("component App:\n  view:\n    text \"hi\"\n").unwrap();
    let mut existing = std::collections::BTreeSet::new();
    base.each_code(&mut |row| {
        if row.len > 0 {
            existing.insert(base.code(row).to_vec());
        }
    });
    let extra = total_bodies.checked_sub(existing.len()).unwrap();
    let mut builder = PlanBuilder::from_plan(base);
    let num = builder.primitive(TypeKind::Number);
    for i in 0..extra {
        let body = builder.constant(&Value::Number(i as f64));
        builder.derive(&format!("d{i}"), num, body);
    }
    builder.finish().unwrap()
}

fn plan_with_large_wire_bytes(body_count: usize, additions_per_body: usize) -> Plan {
    let base = contract::compile("component App:\n  view:\n    text \"hi\"\n").unwrap();
    let mut builder = PlanBuilder::from_plan(base);
    let num = builder.primitive(TypeKind::Number);
    for i in 0..body_count {
        let mut asm = Asm::new();
        asm.number(i as f64);
        for _ in 0..additions_per_body {
            asm.number(1.0).simple(Opcode::Add);
        }
        let body = builder.code(asm);
        builder.derive(&format!("w{i}"), num, body);
    }
    builder.finish().unwrap()
}

/// Large releases select handlers at build time and lower admitted bodies on boot.
#[test]
fn large_plans_cap_static_body_tables_and_still_validate_at_build() {
    let over_count = plan_with_literal_bodies(4_100);
    assert_capped(&exact_core_link::emit(&over_count).unwrap());

    // The byte limit applies on both sides of the 256-pattern cutoff.
    for (count, additions) in [(200, 150), (300, 100)] {
        let plan = plan_with_large_wire_bytes(count, additions);
        let mut unique = std::collections::BTreeSet::new();
        plan.each_code(&mut |row| {
            if row.len > 0 {
                unique.insert(plan.code(row));
            }
        });
        assert_eq!(unique.len() <= 256, count <= 256);
        assert!(unique.len() <= 4_096);
        assert!(unique.iter().map(|b| b.len()).sum::<usize>() > 262_144);
        let links = exact_core_link::emit(&plan).unwrap();
        assert_capped(&links);
        let paged =
            Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
        assert!(paged.is_code_paged());
        assert_eq!(exact_core_link::emit(&paged).unwrap(), links);
        assert!(!paged.is_code_materialized());
    }

    // Fail closed when a capped plan carries an unsupported stdlib call.
    let unsupported = Stdlib::ALL
        .into_iter()
        .find(|&f| !exact_core_eval::calls::supports(f))
        .expect("an unsupported stdlib entry");
    let mut builder = PlanBuilder::from_plan(over_count.clone());
    let num = builder.primitive(TypeKind::Number);
    let mut call_asm = Asm::new();
    for _ in 0..unsupported.arity() {
        call_asm.number(0.0);
    }
    call_asm.call(unsupported);
    let call_code = builder.code(call_asm);
    builder.derive("bad_call", num, call_code);
    let bad_call = builder.finish().unwrap();
    let err = exact_core_link::emit(&bad_call).unwrap_err();
    assert!(err.contains(unsupported.name()), "{err}");

    // Fail closed when a capped plan carries an invalid opcode byte.
    let mut bad_opcode = over_count;
    let last_offset = bad_opcode.derives.last().unwrap().body.offset as usize;
    bad_opcode.code.to_mut()[last_offset] = u8::MAX;
    assert!(exact_core_link::emit(&bad_opcode).is_err());
}

fn assert_capped(links: &str) {
    assert!(links.contains("exact_core::vm::bodies::contains::<false>"));
    assert!(!links.contains("exact_core_eval::lower("));
    assert_eq!(links.matches("exact_core_eval::op::number").count(), 1);
    assert!(!links.contains("exact_core_eval::calls::"));
    assert!(links.contains("opcodes: |_| true,"));
    assert!(!links.contains("exact_core_eval::Step {"));
    assert!(!links.contains("lower: exact_core_eval::lower"));
}

#[test]
fn medium_and_small_plans_keep_static_body_tables() {
    let medium = plan_with_literal_bodies(300);
    let medium_links = exact_core_link::emit(&medium).unwrap();
    assert!(medium_links.contains("static BODIES:"));
    assert!(medium_links.contains("exact_core_eval::Step {"));
    assert!(medium_links.contains("opcodes: |_| true,"));
    assert!(!medium_links.contains("exact_core_eval::lower"));

    let at_cap = plan_with_literal_bodies(4_096);
    let at_cap_links = exact_core_link::emit(&at_cap).unwrap();
    assert!(at_cap_links.contains("exact_core_eval::Step {"));
    assert!(!at_cap_links.contains("exact_core_eval::lower"));

    let calls = contract::compile(include_str!("../fixtures/products/calls.contract")).unwrap();
    let calls_links = exact_core_link::emit(&calls).unwrap();
    assert_eq!(calls_links, include_str!("../fixtures/products/calls.expr"));
    assert!(!calls_links.contains("exact_core_eval::lower"));

    let hello_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract");
    let hello = contract::compile_path(&hello_path).unwrap();
    let hello_links = exact_core_link::emit(&hello).unwrap();
    assert!(!hello_links.contains("exact_core_eval::lower"));
    assert!(!hello_links.contains("static BODIES:"));
}
