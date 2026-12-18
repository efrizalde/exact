use exact_core::layout_seam::Constraints;
use exact_core_plan::{
    vocab::{NodeType, PropId},
    ActionError, Admitted, StyleColumn,
};
use exact_plan::{asm::Asm, builder::PlanBuilder, input::PlanInput, *};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
};

struct CountingAlloc;

thread_local! {
    static LIVE_BYTES: Cell<isize> = const { Cell::new(0) };
    static LIVE_ALLOCS: Cell<isize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            LIVE_BYTES.with(|c| c.set(c.get() + layout.size() as isize));
            LIVE_ALLOCS.with(|c| c.set(c.get() + 1));
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.with(|c| c.set(c.get() - layout.size() as isize));
        LIVE_ALLOCS.with(|c| c.set(c.get() - 1));
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let next = System.realloc(ptr, layout, new_size);
        if !next.is_null() {
            LIVE_BYTES.with(|c| c.set(c.get() + new_size as isize - layout.size() as isize));
        }
        next
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn live() -> (isize, isize) {
    (LIVE_ALLOCS.with(Cell::get), LIVE_BYTES.with(Cell::get))
}

fn build_large_cold_plan(count: usize) -> Plan {
    let mut b = PlanBuilder::new(exact_schema::SCHEMA_DIGEST, 1);
    let num_ty = b.primitive(TypeKind::Number);
    let bool_ty = b.primitive(TypeKind::Bool);
    let zero = b.constant(&Value::Number(0.0));
    let off = b.constant(&Value::Bool(false));

    let total = b.slot("total", num_ty, zero);
    let show = b.slot("show", bool_ty, off);

    // Settled constant derive (reads nothing -> skipped from reactive graph)
    let const_code = b.constant(&Value::Number(7.0));
    let const_derive = b.derive("const_seven", num_ty, const_code);
    assert_eq!(const_derive, DerivesId(0));

    // Settled alias derive
    let mut alias_asm = Asm::new();
    alias_asm.load_slot(total);
    let alias_code = b.code(alias_asm);
    let alias_derive = b.derive("alias_total", num_ty, alias_code);
    assert_eq!(alias_derive, DerivesId(1));

    // Settled reactive derive reading `total` and `const_seven`
    let mut react_asm = Asm::new();
    react_asm.load_slot(total);
    react_asm.load_derive(const_derive);
    react_asm.simple(Opcode::Add);
    let react_code = b.code(react_asm);
    let react_derive = b.derive("total_plus_seven", num_ty, react_code);
    assert_eq!(react_derive, DerivesId(2));

    // Action 0 toggles `show` open; actions 1..=count add unique offsets to `total`.
    let mut open_asm = Asm::new();
    open_asm.bool(true);
    open_asm.store_slot(show);
    let open_code = b.code(open_asm);
    let _toggle = b.action("open_panel", &[], &[show], open_code);

    let mut action_ids = Vec::with_capacity(count);
    for i in 1..=count {
        let mut asm = Asm::new();
        asm.load_slot(total);
        asm.load_param(0);
        asm.simple(Opcode::Add);
        asm.number(i as f64);
        asm.simple(Opcode::Add);
        asm.store_slot(total);
        let body = b.code(asm);
        let aid = b.action(&format!("add_{i}"), &[("delta", num_ty)], &[total], body);
        action_ids.push(aid);
    }

    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    // Static button with a lazy handler argument expression targeting action 1.
    let mut arg_asm = Asm::new();
    arg_asm.load_derive(react_derive);
    arg_asm.number(3.0);
    arg_asm.simple(Opcode::Add);
    let arg_code = b.code(arg_asm);
    let btn_id = b.constant(&Value::str("invoke-btn"));
    b.node(
        NodeType::View as u8,
        Some(root),
        None,
        0,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: PropId::TestId as u16,
            expr: btn_id,
            written: true,
        }],
        &[(EventKind::Press, action_ids[0], &[arg_code])],
        None,
    );

    // Extra cold args rows that are never invoked at idle.
    for i in 0..count {
        let mut asm = Asm::new();
        asm.load_slot(total);
        asm.number((i + 10) as f64);
        asm.simple(Opcode::Add);
        let c = b.code(asm);
        let _ = b.args(&[c]);
    }

    // Closed conditional region holding `count` unsettled derives; arm reads the last one when opened.
    let mut cond_asm = Asm::new();
    cond_asm.load_slot(show);
    let cond_code = b.code(cond_asm);
    let (_, arms) = b.region(RegionKind::When, Some(root), None, 1, cond_code, off, 2);
    let open_arm = arms[0];

    let mut last_unsettled = DerivesId(0);
    for i in 0..count {
        let mut asm = Asm::new();
        asm.load_slot(total);
        asm.number((i + 100) as f64);
        asm.simple(Opcode::Add);
        let code = b.code(asm);
        let did = b.derive(&format!("unsettled_{i}"), num_ty, code);
        b.set_derive_unsettled(did, Some(open_arm));
        last_unsettled = did;
    }

    // Node inside the closed arm reading `last_unsettled` when opened.
    let mut text_asm = Asm::new();
    text_asm.load_derive(last_unsettled);
    text_asm.call(Stdlib::ToString);
    let text_code = b.code(text_asm);
    let panel_id = b.constant(&Value::str("panel-val"));
    b.node(
        NodeType::Text as u8,
        None,
        Some(open_arm),
        0,
        &[
            BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::TestId as u16,
                expr: panel_id,
                written: true,
            },
            BindingsRow {
                kind: BindingKind::Prop,
                id: PropId::Text as u16,
                expr: text_code,
                written: true,
            },
        ],
        &[],
        None,
    );

    b.finish().expect("valid plan")
}

#[test]
fn cold_actions_args_and_unsettled_derives_stay_unloaded_at_idle_and_run_identically() {
    let count = 1_150usize;
    let plan = build_large_cold_plan(count);
    let bytes = plan.encode();
    let input = PlanInput::decode::<{ table_id::ALL_MASK }>(&bytes).expect("decode");
    assert_eq!(input.plan().encode(), bytes, "wire format round-trip");

    let links = exact_core_link::dynamic(StyleColumn::Web);
    let admitted = Admitted::<true, { u32::MAX }>::new(input, links).expect("admit");

    let (allocs_before, bytes_before) = live();
    let mut session = admitted
        .boot(1u64, Constraints::new(800 * 64, 600 * 64), "/", 0.0)
        .expect("boot");
    let (allocs_after, bytes_after) = live();
    let boot_allocs = allocs_after - allocs_before;
    let boot_bytes = bytes_after - bytes_before;

    // Eager lowering of 1,150 actions + 1,150 args + 1,150 unsettled derives would allocate
    // >1,200 blocks and >650 KiB in steps alone. On-demand caching keeps boot small.
    assert!(
        boot_bytes < 450_000,
        "boot retained {boot_bytes} B ({boot_allocs} allocs), expected cold tables unloaded"
    );

    // Constant, alias, and reactive settled derives all reflect boot state.
    assert_eq!(session.derive(DerivesId(0)), Some(&Value::Number(7.0)));
    assert_eq!(session.derive(DerivesId(1)), Some(&Value::Number(0.0)));
    assert_eq!(session.derive(DerivesId(2)), Some(&Value::Number(7.0)));

    // Dispatch static handler button: arg = react_derive(7) + 3 = 10; action 1 adds 10 + 1 = 11.
    let btn = session.target("invoke-btn").expect("button target");
    session
        .dispatch(btn, EventKind::Press, None)
        .expect("press button");
    assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(11.0)));
    assert_eq!(session.derive(DerivesId(1)), Some(&Value::Number(11.0)));
    assert_eq!(session.derive(DerivesId(2)), Some(&Value::Number(18.0)));

    // Execute past BODY_CACHE_LIMIT (1024) distinct actions to exercise FIFO eviction,
    // then re-invoke action 1 after it was evicted.
    let mut expected = 11.0f64;
    for i in 1..=count {
        session
            .action(ActionsId(i as u32), &[Value::Number(2.0)])
            .expect("action");
        expected += 2.0 + i as f64;
    }
    assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(expected)));
    assert_eq!(
        session.derive(DerivesId(2)),
        Some(&Value::Number(expected + 7.0))
    );

    // Re-invoke evicted action 1 and verify identical execution.
    session
        .action(ActionsId(1), &[Value::Number(5.0)])
        .expect("re-invoke evicted action 1");
    expected += 6.0;
    assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(expected)));
    assert_eq!(
        session.derive(DerivesId(2)),
        Some(&Value::Number(expected + 7.0))
    );

    // Open the conditional arm: its text binding invokes the lazy unsettled derive `last_unsettled`
    // (`total + (count - 1 + 100)`).
    session.action(ActionsId(0), &[]).expect("open panel");
    let panel = session.target("panel-val").expect("opened panel text");
    let expected_text = format!("{}", (expected + (count - 1 + 100) as f64) as i64);
    assert_eq!(
        session.reader().get(panel).unwrap().text,
        expected_text.as_str()
    );

    // Arity mismatch on a lazy action still refuses cleanly without modifying state.
    assert!(matches!(
        session.action(ActionsId(1), &[]),
        Err(ActionError::Arity { .. })
    ));
    assert_eq!(session.slot(SlotsId(0)), Some(&Value::Number(expected)));
}
