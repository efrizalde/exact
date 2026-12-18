use super::*;

#[test]
fn checking_early_write_sites_does_not_cache_cold_pages() {
    let (mut plan, decl) = notes(false);
    plan.code.to_mut().resize(64 * 1024, Opcode::Return as u8);
    let wire = CollectionPlan::encode(&plan, &[decl]).unwrap();
    let opened = CollectionPlan::decode(&wire, Admission::Open).unwrap();
    let fixed =
        CollectionPlan::decode_product::<false, false, false>(&wire, Admission::Open).unwrap();
    assert!(!fixed.plan().is_code_paged());
    assert_eq!(fixed.plan(), opened.plan());
    assert!(opened.plan().is_code_paged());
    assert!(opened.plan().code_cache_pages() <= 1);
    assert!(!opened.plan().is_code_materialized());
}
