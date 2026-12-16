use exact_core_plan::Links;
use exact_plan::Plan;
use std::collections::BTreeSet;

#[test]
fn indexed_release_bodies_match_lowering_and_refuse_foreign_wires() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/indexed.links.rs"));
    let plan = Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/indexed.plan"))).unwrap();
    let mut wires = BTreeSet::new();
    plan.each_code(&mut |row| {
        if row.len > 0 {
            wires.insert(plan.code(row));
        }
    });
    assert!(wires.len() >= 320);
    assert!(include_str!(concat!(env!("OUT_DIR"), "/indexed.links.rs")).contains("static BODIES:"));
    let mut foreign_operands = 0;
    for wire in &wires {
        let steps = (LINKS.body)(wire).unwrap();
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
                assert!((LINKS.body)(&foreign).is_err());
                foreign_operands += 1;
            }
        }
        let mut extended = wire.to_vec();
        extended.push(0);
        let mut changed = wire.to_vec();
        *changed.last_mut().unwrap() ^= 1;
        for other in [&wire[..wire.len() - 1], &extended, &changed] {
            if !wires.contains(other) {
                assert!((LINKS.body)(other).is_err());
            }
        }
    }
    assert!(foreign_operands >= 320);
    assert!((LINKS.body)(&[]).is_err());
}
