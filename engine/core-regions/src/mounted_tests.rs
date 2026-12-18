use super::*;

#[test]
fn repeated_bodies_share_steps_without_merging_distinct_programs() {
    use exact_plan::Opcode::{Bool, Return};
    let yes = [Bool as u8, 1, Return as u8];
    let no = [Bool as u8, 0, Return as u8];
    let mut plan = Plan::default();
    let code = plan.code.to_mut();
    let a = Code {
        offset: code.len() as u32,
        len: yes.len() as u32,
    };
    code.extend_from_slice(&yes);
    let b = Code {
        offset: code.len() as u32,
        len: no.len() as u32,
    };
    code.extend_from_slice(&no);
    let c = Code {
        offset: code.len() as u32,
        len: yes.len() as u32,
    };
    code.extend_from_slice(&yes);

    let bodies = Bodies::new(exact_core_eval::lower);
    assert_eq!(bodies.cache.borrow().0.len(), 0);
    let first = bodies.resolve(&plan, a).unwrap();
    let second = bodies.resolve(&plan, b).unwrap();
    let third = bodies.resolve(&plan, c).unwrap();
    assert!(!Rc::ptr_eq(&first, &second));
    assert!(Rc::ptr_eq(&first, &third));
    assert!(Rc::ptr_eq(&first, &bodies.resolve(&plan, a).unwrap()));
}

#[test]
fn bounded_body_cache_evicts_oldest_and_relowers_identically() {
    use exact_plan::Opcode::{Number, Return};
    let mut plan = Plan::default();
    let mut spans = Vec::with_capacity(BODY_CACHE_LIMIT + 32);
    for i in 0..(BODY_CACHE_LIMIT + 32) {
        let code = plan.code.to_mut();
        let offset = code.len() as u32;
        code.push(Number as u8);
        code.extend_from_slice(&(i as f64).to_le_bytes());
        code.push(Return as u8);
        spans.push(Code {
            offset,
            len: code.len() as u32 - offset,
        });
    }
    let bodies = Bodies::new(exact_core_eval::lower);
    let first = bodies.resolve(&plan, spans[0]).unwrap();
    for &span in &spans[1..] {
        let _ = bodies.resolve(&plan, span).unwrap();
    }
    assert_eq!(bodies.cache.borrow().0.len(), BODY_CACHE_LIMIT);
    let reloaded = bodies.resolve(&plan, spans[0]).unwrap();
    assert_eq!(first.len(), reloaded.len());
    assert_eq!(first[0].operand, reloaded[0].operand);
    assert_eq!(bodies.cache.borrow().0.len(), BODY_CACHE_LIMIT);
}
