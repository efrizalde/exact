//! Count allocations during lowering and reuse of mounted bodies.
use exact_core_eval::{handler, lower, lower_linked};
use exact_core_regions::mounted::Bodies;
use exact_plan::{asm::Asm, Code, Opcode, Plan, StrId};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOC: Counting = Counting;
struct Counting;

// SAFETY: All requests go to the system allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, size) }
    }
}

fn body(n: u32, dropped: u32) -> Vec<u8> {
    let mut asm = Asm::new();
    for _ in 0..dropped {
        asm.str(StrId(0)).simple(Opcode::Pop);
    }
    asm.number(f64::from(n));
    asm.finish()
}

fn push_code(plan: &mut Plan, bytes: &[u8]) -> Code {
    let code = plan.code.to_mut();
    let offset = code.len() as u32;
    code.extend_from_slice(bytes);
    Code {
        offset,
        len: bytes.len() as u32,
    }
}

#[test]
fn a_body_is_kept_only_after_its_first_use_and_then_reused() {
    let mut plan = Plan::default();
    let spans: Vec<_> = (0..1000)
        .map(|i| push_code(&mut plan, &body(i, i % 7)))
        .collect();
    let before = CALLS.get();
    let bodies = Bodies::new(lower);
    assert_eq!(CALLS.get(), before);
    for span in spans {
        let first = bodies.resolve(&plan, span).unwrap();
        let expected = lower(plan.code(span)).unwrap();
        assert_eq!(first.len(), expected.len());
        for (step, want) in first.iter().zip(expected) {
            assert_eq!((step.pc, step.operand), (want.pc, want.operand));
        }
        let before = CALLS.get();
        let again = bodies.resolve(&plan, span).unwrap();
        assert_eq!(CALLS.get(), before, "a cache hit allocated");
        assert!(Rc::ptr_eq(&first, &again));
    }
}

#[test]
fn malformed_and_unconfigured_bodies_refuse_resolution() {
    let mut plan = Plan::default();
    let ok = push_code(&mut plan, &body(1, 1));
    let bad_op = push_code(&mut plan, &[0xff]);
    let short = push_code(&mut plan, &[Opcode::Unit as u8, Opcode::Number as u8, 0]);
    let bad_jump = push_code(&mut plan, &[Opcode::Jump as u8, 0, 0, 0, 0]);
    let bodies = Bodies::new(lower);
    assert!(bodies.resolve(&plan, bad_op).is_err());
    assert!(bodies.resolve(&plan, bad_jump).is_err());
    assert_eq!(
        bodies.resolve(&plan, short).err().unwrap(),
        "Malformed { pc: 1 }"
    );
    assert!(Bodies::default().resolve(&plan, ok).is_err());
}

#[test]
fn lower_allocates_exact_capacity_without_growing() {
    // Branches have a separate scratch vector for jump targets.
    for dropped in [40, 0, 1] {
        let bytes = body(7, dropped);
        let calls = [lower, |wire: &[u8]| lower_linked(wire, |op, _| handler(op))].map(|resolve| {
            let before = CALLS.get();
            let steps = resolve(&bytes).unwrap();
            let calls = CALLS.get() - before;
            assert_eq!(steps.len(), dropped as usize * 2 + 2);
            assert_eq!(steps.capacity(), steps.len());
            calls
        });
        assert_eq!(calls, [1, 1], "dynamic and linked allocations");
    }
}

#[test]
fn duplicate_spans_share_one_lowered_slice() {
    thread_local! {
        static LOWERED: Cell<usize> = const { Cell::new(0) };
    }
    let mut plan = Plan::default();
    let shared = body(7, 3);
    let first = push_code(&mut plan, &shared);
    let second = push_code(&mut plan, &body(8, 3));
    let duplicate = push_code(&mut plan, &shared);
    let bodies = Bodies::new(|bytes| {
        LOWERED.set(LOWERED.get() + 1);
        lower(bytes)
    });
    let a = bodies.resolve(&plan, first).unwrap();
    let b = bodies.resolve(&plan, second).unwrap();
    let c = bodies.resolve(&plan, duplicate).unwrap();
    assert!(Rc::ptr_eq(&a, &c));
    assert!(!Rc::ptr_eq(&a, &b));
    assert_eq!(LOWERED.get(), 2);
}
