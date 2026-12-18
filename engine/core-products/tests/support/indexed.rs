use exact_core_plan::Links;
use exact_plan::Plan;
use std::collections::BTreeSet;

#[test]
fn code_paging_follows_the_bundled_pool_or_update_capability() {
    const SMALL: Links = include!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    const LARGE: Links = include!(concat!(env!("OUT_DIR"), "/capped.links.rs"));
    const UPDATES: Links = include!(concat!(env!("OUT_DIR"), "/updates.links.rs"));
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/capped.plan"));
    let flat =
        Plan::decode_product::<{ SMALL.admitted_tables_mask() }, { SMALL.paged_code() }>(bytes)
            .unwrap();
    let paged =
        Plan::decode_product::<{ LARGE.admitted_tables_mask() }, { LARGE.paged_code() }>(bytes)
            .unwrap();
    let update =
        Plan::decode_product::<{ UPDATES.admitted_tables_mask() }, { UPDATES.paged_code() }>(bytes)
            .unwrap();
    assert!(!flat.is_code_paged());
    assert!(paged.is_code_paged());
    assert!(update.is_code_paged());
    assert_eq!(flat, paged);
    assert_eq!(flat, update);
    assert_eq!(SMALL.selection(), UPDATES.selection());
}

#[test]
fn a_larger_replacement_boots_with_the_bundled_handlers() {
    use super::{edits, measured, routes, CoreEngine, Engine};
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/updates.links.rs"));
    let mut replacement =
        Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/indexed.plan"))).unwrap();
    let body = replacement.actions[0].body;
    let bytes = replacement.code_at(body).to_vec();
    let offset = 64 * 1024 - 1;
    replacement
        .code_mut()
        .resize(offset, exact_plan::Opcode::Return as u8);
    replacement.code_mut().extend_from_slice(&bytes);
    replacement.actions[0].body.offset = offset as u32;
    let plan = Plan::decode_product::<{ LINKS.admitted_tables_mask() }, { LINKS.paged_code() }>(
        &replacement.encode(),
    )
    .unwrap();
    assert!(plan.is_code_paged());
    let mut engine = CoreEngine::<
        { LINKS.data.is_some() },
        { edits(&LINKS) },
        { routes(&LINKS) },
        { LINKS.selection() },
    >::product(plan, 7, measured(), LINKS)
    .unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    assert!(engine.take_revision().unwrap().is_some());
}

/// Every admitted wire resolves to its lowered steps, and a wire outside the plan is refused
/// even when it lowers: an operand flip, a truncation, an extension or a changed final byte.
fn check(links: Links, plan: &[u8]) -> usize {
    let plan = Plan::decode(plan).unwrap();
    let mut wires = BTreeSet::new();
    plan.each_code(&mut |row| {
        if row.len > 0 {
            wires.insert(plan.code(row));
        }
    });
    let admits = links.body.admits.unwrap();
    let refuse = |wire: &[u8]| {
        assert!(!admits(wire));
        assert_eq!(
            (links.body.lower)(wire).err().as_deref(),
            Some("unlinked Contract body; regenerate the evaluator links")
        );
    };
    let mut foreign_operands = 0;
    let mut wide = 0;
    for wire in &wires {
        assert!(admits(wire));
        let steps = (links.body.lower)(wire).unwrap();
        let expected = exact_core_eval::lower(wire).unwrap();
        assert_eq!(steps.len(), expected.len());
        for (step, want) in steps.iter().zip(expected) {
            assert_eq!(step.pc, want.pc);
            assert_eq!(step.operand, want.operand);
            assert!(std::ptr::fn_addr_eq(step.run, want.run));
        }
        if wire.len() > 2 {
            let mut foreign = wire.to_vec();
            foreign[1] ^= 1;
            if !wires.contains(foreign.as_slice()) && exact_core_eval::lower(&foreign).is_ok() {
                refuse(&foreign);
                foreign_operands += 1;
            }
        }
        if wire.len() > 16 {
            wide += 1;
            let mut changed = wire.to_vec();
            for i in 0..wire.len() {
                for bit in 0..8 {
                    changed[i] ^= 1 << bit;
                    if !wires.contains(changed.as_slice()) {
                        refuse(&changed);
                    }
                    changed[i] ^= 1 << bit;
                }
            }
        }
        let mut extended = wire.to_vec();
        extended.push(0);
        let mut changed = wire.to_vec();
        *changed.last_mut().unwrap() ^= 1;
        for other in [&wire[..wire.len() - 1], &extended, &changed] {
            if !wires.contains(other) {
                refuse(other);
            }
        }
    }
    assert!(foreign_operands >= 320);
    assert!(wide >= 8);
    refuse(&[]);
    wires.len()
}

#[test]
fn indexed_release_bodies_match_lowering_and_refuse_foreign_wires() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    let source = include_str!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    assert!(source.contains("static BODIES:"));
    assert!(!source.contains("exact_core_eval::lower"));
    let wires = check(
        LINKS,
        include_bytes!(concat!(env!("OUT_DIR"), "/indexed.plan")),
    );
    assert!(wires >= 320);
}

#[test]
fn indexed_release_bodies_above_the_step_cap_lower_only_admitted_wires() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/capped.links.rs"));
    let source = include_str!(concat!(env!("OUT_DIR"), "/capped.links.rs"));
    assert!(!source.contains("exact_core_eval::lower("));
    assert_eq!(source.matches("exact_core_eval::op::").count(), 10);
    assert_eq!(source.matches("exact_core_eval::calls::").count(), 3);
    assert!(source.contains("exact_core_eval::op::jump"));
    assert!(source.contains("exact_core_eval::calls::to_string"));
    assert!(source.contains("exact_core_eval::calls::floor"));
    assert!(source.contains("exact_core_eval::calls::round"));
    assert!(!source.contains("exact_core_eval::Step {"));
    assert!(source.contains("opcodes: |_| true,"));
    let wires = check(
        LINKS,
        include_bytes!(concat!(env!("OUT_DIR"), "/capped.plan")),
    );
    assert!(wires > 4_096);
    assert!(source.contains("exact_core::vm::bodies::contains::<true>"));
}

#[test]
fn indexed_release_bodies_share_long_prefixes_and_suffixes_without_aliasing() {
    use exact_core::vm::bodies;
    let mut wires = Vec::new();
    for n in 0..97u8 {
        let mut wire = vec![1; 256];
        wire.push(n);
        wire.extend(vec![2; 300]);
        wires.push(wire);
        // Two distant operands would force a contiguous literal to repeat 1 KiB.
        let mut spread = vec![4; 1024];
        spread[0] = n;
        spread[1023] = n;
        wires.push(spread);
    }
    // Include proper prefixes and lengths with a single body.
    wires.extend([vec![1; 256], vec![1; 512], vec![3; 1024]]);
    let set: BTreeSet<_> = wires.iter().map(Vec::as_slice).collect();
    let bodies::Index {
        directory,
        data,
        hashed,
    } = bodies::encode(&set).unwrap();
    assert!(hashed);
    let total = data.len() + std::mem::size_of_val(directory.as_slice());
    assert!(total < wires.iter().map(Vec::len).sum::<usize>() / 8);
    for wire in &wires {
        assert!(bodies::contains::<true>(&directory, &data, wire));
        for i in [0, 255, wire.len() - 1] {
            let mut other = wire.clone();
            other[i] ^= 0x80;
            assert_eq!(
                bodies::contains::<true>(&directory, &data, &other),
                set.contains(other.as_slice())
            );
        }
    }
}
