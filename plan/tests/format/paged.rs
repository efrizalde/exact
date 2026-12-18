use super::*;

fn paged_sample() -> Plan {
    let mut p = sample();
    p.code.to_mut().resize(64 * 1024, Opcode::Return as u8);
    let p = Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&p.encode()).unwrap();
    assert!(p.is_code_paged());
    p
}

#[cfg(not(exact_core_no_std))]
#[test]
fn a_worker_can_share_a_paged_plan_across_a_panic_boundary() {
    let plan = std::sync::Arc::new(paged_sample());
    let worker = plan.clone();
    let range = plan.actions[0].body;
    let first = std::panic::catch_unwind(move || worker.code_at(range)[0]).unwrap();
    assert_eq!(first, plan.code_at(range)[0]);
    assert!(!plan.is_code_materialized());
}

#[test]
fn editing_a_paged_clone_detaches_its_bytecode() {
    let original = paged_sample();
    let mut edited = original.clone();
    let range = edited.actions[0].body;
    let pc = range.offset as usize;
    let expected = original.code_at(range)[0];
    let mut replacement = original.code.to_vec();
    replacement[pc] = u8::MAX;
    edited.code = replacement.into();
    assert!(edited.validate().is_err());
    assert_ne!(edited.encode(), original.encode());
    let mut edited = original.clone();
    assert_eq!(edited.code.to_mut().len(), original.code_len());
    edited.code.to_mut()[pc] = u8::MAX;
    assert!(edited.validate().is_err());
    assert_eq!(original.code_at(range)[0], expected);
    assert!(!original.is_code_materialized());
}

#[test]
fn validating_a_paged_plan_leaves_the_hot_cache_cold() {
    let plan = paged_sample();
    plan.validate().unwrap();
    assert_eq!(plan.code_cache_pages(), 0);
    assert!(!plan.is_code_materialized());
}

#[test]
fn owned_and_borrowed_instructions_report_the_same_error_offset() {
    use exact_plan::bytecode::{instructions, instructions_of};
    let bytes = [Opcode::Unit as u8, Opcode::Number as u8, 0];
    let mut owned = instructions_of(exact_plan::CodeSlice::borrowed(&bytes));
    assert_eq!(owned.next(), instructions(&bytes).next());
    assert_eq!(
        owned.next(),
        Some(Err(exact_plan::bytecode::DecodeError { pc: 1 }))
    );
    assert_eq!(owned.next(), None);
}
