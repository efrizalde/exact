use super::*;
use exact_plan::{ActionsId, Code, Opcode, Plan, SlotsId, Value};
use std::sync::Arc;

fn large_action_plan(action_count: usize, body_target_bytes: usize) -> Plan {
    let mut plan = contract::compile(
        r#"component App
  state total = 0
  action bump
    total = total + 1
  view
    text "Ready"
"#,
    )
    .unwrap();
    let template = plan.actions[0].clone();
    let mut base_body = Vec::with_capacity(body_target_bytes + 32);
    // Repeated valid no-op arithmetic followed by `total = total + k`, ending in Return.
    let mut make_body = |delta: f64| {
        base_body.clear();
        base_body.push(Opcode::LoadSlot as u8);
        base_body.extend_from_slice(&0u32.to_le_bytes());
        while base_body.len() + 20 < body_target_bytes {
            base_body.push(Opcode::Number as u8);
            base_body.extend_from_slice(&0.0f64.to_le_bytes());
            base_body.push(Opcode::Add as u8);
        }
        base_body.push(Opcode::Number as u8);
        base_body.extend_from_slice(&delta.to_le_bytes());
        base_body.push(Opcode::Add as u8);
        base_body.push(Opcode::StoreSlot as u8);
        base_body.extend_from_slice(&0u32.to_le_bytes());
        base_body.push(Opcode::Return as u8);
        base_body.clone()
    };

    plan.actions.clear();
    let mut code = plan.code.to_vec();
    for i in 0..action_count {
        let body = make_body((i + 1) as f64);
        let offset = code.len() as u32;
        code.extend_from_slice(&body);
        let mut row = template.clone();
        row.body = Code {
            offset,
            len: body.len() as u32,
        };
        plan.actions.push(row);
    }
    plan.code = code.into();
    plan.validate().unwrap();
    plan
}

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn owned_decode_compresses_cold_bytecode_while_mapped_stays_borrowed() {
    assert_send_sync::<Arc<Plan>>();
    const TABLES: u128 = DYNAMIC.inspection_tables::<{ u32::MAX }>();

    // ~320 KiB of action bytecode including actions that cross 16 KiB page boundaries.
    let mut plan = large_action_plan(96, 3333);
    assert!(plan.code_len() > 300 * 1024);
    let raw_bytes = plan.encode();

    // 1. Owned decode (LZFSE-decoded / delivered path): paged compressed, 0 cached pages after decode.
    let owned_input = PlanInput::decode::<TABLES>(&raw_bytes).unwrap();
    let owned_plan = owned_input.plan().clone();
    assert!(owned_plan.is_code_paged());
    assert!(!owned_plan.is_code_materialized());
    assert_eq!(owned_plan.code_cache_pages(), 0);
    assert_eq!(owned_plan.code_len(), plan.code_len());
    assert!(
        owned_plan.code_owned_bytes() * 3 < plan.code_len(),
        "expected >=3x compression, got {} / {}",
        owned_plan.code_owned_bytes(),
        plan.code_len()
    );
    assert_eq!(*owned_plan, plan);
    assert_eq!(owned_plan.encode(), raw_bytes);
    assert_eq!(owned_plan.code_cache_pages(), 0);
    assert!(!owned_plan.is_code_materialized());

    // Verify admission + boot + cold & hot action dispatch never materialize the flat pool.
    let admitted = Admitted::<true, { u32::MAX }>::new(owned_input, DYNAMIC).unwrap();
    assert!(owned_plan.code_cache_pages() <= 16);
    assert!(!owned_plan.is_code_materialized());
    let mut session = admitted
        .boot(1, Constraints::new(20480, 40960), "/", 0.)
        .unwrap();
    assert!(owned_plan.code_cache_pages() <= 16);
    assert!(!owned_plan.is_code_materialized());

    // Dispatch actions across early, boundary-crossing, and late pages.
    let mut expected = 0.0;
    for id in [0u32, 4, 5, 47, 95, 4, 4, 4] {
        session.action(ActionsId(id), &[]).unwrap();
        expected += (id + 1) as f64;
        assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(expected)));
    }
    assert!(owned_plan.code_cache_pages() <= 16);
    assert!(!owned_plan.is_code_materialized());

    // Multi-thread concurrent reads on shared Arc<Plan>.
    std::thread::scope(|scope| {
        for tid in 0..4usize {
            let shared = Arc::clone(&owned_plan);
            let orig = &plan;
            scope.spawn(move || {
                for step in 0..orig.actions.len() {
                    let idx = (step * 7 + tid * 11) % orig.actions.len();
                    let range = orig.actions[idx].body;
                    assert_eq!(&*shared.code_at(range), orig.code(range));
                }
            });
        }
    });
    assert!(owned_plan.code_cache_pages() <= 16);
    assert!(!owned_plan.is_code_materialized());
    owned_plan.validate().unwrap();
    assert!(!owned_plan.is_code_materialized());

    // 2. Borrowed mmap decode (uncompressed bundle path): 0 owned code bytes, untouched from #5913.
    let leaked: &'static [u8] = raw_bytes.clone().leak();
    let mapped_input = PlanInput::decode_mapped::<TABLES>(leaked).unwrap();
    let mapped_plan = mapped_input.plan().clone();
    assert!(!mapped_plan.is_code_paged());
    assert_eq!(mapped_plan.code_owned_bytes(), 0);
    assert!(leaked.as_ptr_range().contains(&mapped_plan.code.as_ptr()));
    assert_eq!(*mapped_plan, *owned_plan);

    // 3. Multi-page single action (> 20 KiB, spanning 2+ pages) executes identically.
    let wide = large_action_plan(4, 20_000);
    let wide_bytes = wide.encode();
    let wide_input = PlanInput::decode::<TABLES>(&wide_bytes).unwrap();
    assert!(wide_input.plan().is_code_paged());
    let wide_admitted = Admitted::<true, { u32::MAX }>::new(wide_input, DYNAMIC).unwrap();
    let mut wide_session = wide_admitted
        .boot(2, Constraints::new(20480, 40960), "/", 0.)
        .unwrap();
    wide_session.action(ActionsId(2), &[]).unwrap();
    assert_eq!(wide_session.slot(SlotsId(0)), Some(&Value::Number(3.0)));
    assert!(!wide_admitted.plan().is_code_materialized());

    // 4. Malformed bytecode in a >64 KiB plan fails identically across all three decoders.
    let pc = plan.actions[50].body.offset as usize;
    plan.code.to_mut()[pc] = u8::MAX;
    for offset in [pc as u32, plan.code.len() as u32, u32::MAX] {
        plan.actions[50].body.offset = offset;
        let bad: &'static [u8] = plan.encode().leak();
        let expected_err = Plan::decode(bad).err().unwrap();
        assert_eq!(
            PlanInput::decode::<TABLES>(bad).err(),
            Some(expected_err.clone())
        );
        assert_eq!(
            PlanInput::decode_mapped::<TABLES>(bad).err(),
            Some(expected_err)
        );
    }
}

#[test]
fn wheel_policy_keeps_the_action_pool_paged() {
    let plan = large_action_plan(4, 20_000);
    let paged =
        Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(paged.is_code_paged());
    assert_eq!(crate::wheel_consumption(&paged, ActionsId(2)), Some(false));
    assert!(!paged.is_code_materialized());
}

#[test]
fn resuming_a_paged_plan_appends_without_warming_the_original() {
    let plan = large_action_plan(4, 20_000);
    let paged =
        Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(paged.is_code_paged());
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(paged.clone());
    let body = builder.constant(&Value::Bool(true));
    assert_eq!(body.offset as usize, plan.code_len());
    assert_eq!(
        builder.plan().code_at(body),
        [Opcode::Bool as u8, 1, Opcode::Return as u8]
    );
    assert_eq!(&*paged.code_bytes(), &*plan.code);
    assert_eq!(paged.structure(), plan.structure());
    assert_eq!(paged.code_cache_pages(), 0);
    assert!(!paged.is_code_materialized());
    assert_eq!(paged, plan);
}

#[test]
fn the_presentation_interface_replaces_the_paged_pool() {
    let plan = large_action_plan(4, 20_000);
    let paged =
        Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(paged.is_code_paged());
    let interface = crate::presentation::literals::interface;
    let fixed = interface(&paged).unwrap();
    let expected = interface(&plan).unwrap();
    assert_eq!(fixed.code_len(), expected.code_len());
    assert_eq!(fixed, expected);
    assert!(!paged.is_code_materialized());
}
