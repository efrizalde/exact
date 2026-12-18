//! Mapped nodes share the validated wire bytes. All three decoders must
//! agree on row values and the first error in a malformed plan.

use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::input::PlanInput;
use exact_plan::table_id::{ALL_MASK, NODES};
use exact_plan::{
    ActionsId, ArgsId, ArmsId, BindingKind, BindingsRow, ComponentDefFramesId, ComponentDefsId,
    ComponentSlotsId, ComponentSlotsRow, ComponentUseActionsId, ComponentUseFramesId,
    ComponentUsesId, ComponentUsesRow, DerivesId, EventKind, HandlersId, LooksId, NodesId,
    ParamsId, Plan, PlanError, RegionKind, RegionsId, SlotsId, SlotsRange, TypeKind, Value,
    WritesId,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAlloc;

const LARGE: usize = 32 * 1024;

thread_local! {
    static LARGE_ALLOCS: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= LARGE {
            let _ = LARGE_ALLOCS.try_with(|allocs| {
                if let Some((count, bytes)) = allocs.get() {
                    allocs.set(Some((count + 1, bytes + layout.size())));
                }
            });
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn build_populated_plan(scale: usize) -> Plan {
    let mut b = PlanBuilder::new(0x1234, 0x5678);
    let num = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let bool_ty = b.primitive(TypeKind::Bool);
    let list_num = b.list(num);

    let c_true = b.constant(&Value::Bool(true));
    let c_zero = b.constant(&Value::Number(0.0));
    let c_unit = b.constant(&Value::Unit);
    let c_list = {
        let mut a = Asm::new();
        a.number(1.0).list(1);
        b.code(a)
    };
    let c_key = {
        let mut a = Asm::new();
        a.load_item(0);
        b.code(a)
    };

    let mut slots = Vec::with_capacity(scale);
    for i in 0..scale {
        let s = b.slot(&format!("s{i}"), num, c_zero);
        if i % 3 == 0 {
            b.set_slot_persist(s, true);
        }
        slots.push(s);
    }

    for i in 0..scale {
        let d = b.derive(&format!("d{i}"), num, c_zero);
        if i % 2 == 1 {
            b.set_derive_unsettled(d, None);
        }
    }

    for i in 0..8 {
        let r = b.resource(&format!("r{i}"), "src", &[c_zero], str_ty, None);
        if i % 2 == 0 {
            b.set_resource_transient(r);
        }
    }

    let mut actions = Vec::with_capacity(scale);
    for i in 0..scale {
        let a = b.action(
            &format!("a{i}"),
            &[("p", num)],
            &[slots[i % slots.len()]],
            c_unit,
        );
        actions.push(a);
    }

    let root = b.node(0, None, None, 0, &[], &[], None);
    let events = [
        EventKind::Press,
        EventKind::Change,
        EventKind::Input,
        EventKind::Focus,
        EventKind::Blur,
    ];
    let binding = BindingsRow {
        kind: BindingKind::Prop,
        id: 1,
        expr: c_true,
        written: true,
    };

    for i in 0..scale {
        let (kind, subj, key, arm_count) = match i % 3 {
            0 => (RegionKind::When, c_true, c_unit, 2),
            1 => (RegionKind::Each, c_list, c_key, 1),
            _ => (RegionKind::Match, c_true, c_unit, 2),
        };
        let (_, arms) = b.region(kind, Some(root), None, i as u32, subj, key, arm_count);
        let ev = events[i % events.len()];
        let act = actions[i % actions.len()];
        let node = b.node(
            1,
            None,
            Some(arms[0]),
            i as u32,
            &[binding],
            &[(ev, act, &[c_zero, c_true])],
            None,
        );
        b.set_looks(node, &[(1, vec![binding])]);
    }

    // Populate component extension tables.
    let (_, def_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
    let def_arm = def_arms[0];
    let local_slot = b.slot("local", bool_ty, c_true);
    b.set_slot_owner(local_slot, def_arm);
    let prop_derive = b.derive("prop", list_num, c_list);
    b.set_derive_unsettled(prop_derive, Some(def_arm));
    let def_id = b.component_def(
        "Card",
        def_arm,
        exact_plan::DerivesRange {
            start: prop_derive.0,
            len: 1,
        },
    );
    let act_prop = b.action("onTap", &[], &[], c_unit);
    b.component_def_frame(
        def_id,
        SlotsRange {
            start: local_slot.0,
            len: 1,
        },
        exact_plan::ActionsRange {
            start: act_prop.0,
            len: 1,
        },
    );
    b.component_slot(ComponentSlotsRow {
        def: def_id,
        parent: None,
        arm: Some(def_arm),
        order: 0,
    });
    for i in 0..(scale / 2 + 1) {
        let (_, fill_arms) = b.region(RegionKind::Each, None, None, 0, c_unit, c_unit, 1);
        let use_id = b.component_use(
            ComponentUsesRow {
                def: def_id,
                parent: Some(root),
                arm: None,
                order: (scale + i) as u32,
                args: exact_plan::ArgsRange::default(),
            },
            &[c_list],
        );
        b.component_use_frame(use_id, &[(actions[0], &[c_zero])], Some(fill_arms[0]));
    }

    b.finish().unwrap()
}

fn large_allocations<T>(decode: impl FnOnce() -> T) -> (T, (usize, usize)) {
    LARGE_ALLOCS.with(|allocs| {
        allocs.set(Some((0, 0)));
        let result = decode();
        (result, allocs.take().unwrap())
    })
}

#[test]
fn mapped_nodes_still_require_admission_and_valid_handler_ranges() {
    let mut plan = build_populated_plan(8);
    let bytes = plan.encode().leak();
    assert_eq!(
        PlanInput::decode_mapped::<{ ALL_MASK & !(1 << NODES) }>(bytes).err(),
        Some(PlanError::UnadmittedTable {
            id: NODES,
            table: "nodes"
        })
    );
    plan.nodes.to_mut()[1].handlers.len = u32::MAX;
    let bad: &'static [u8] = plan.encode().leak();
    let expected = PlanError::BadReference {
        table: "nodes",
        row: 1,
        field: "handlers",
    };
    assert_eq!(
        PlanInput::decode::<ALL_MASK>(bad).err(),
        Some(expected.clone())
    );
    assert_eq!(Plan::decode_static(bad).err(), Some(expected.clone()));
    assert_eq!(
        PlanInput::decode_mapped::<ALL_MASK>(bad).err(),
        Some(expected)
    );
}

#[test]
fn mapped_nodes_need_no_large_allocation() {
    let mut b = PlanBuilder::new(1, 1);
    let empty = b.plan().encode().leak();
    let input = PlanInput::decode_mapped::<ALL_MASK>(empty).unwrap();
    assert!(input.plan().nodes.is_lent() && input.plan().nodes.is_empty());
    let root = b.node(0, None, None, 0, &[], &[], None);
    for i in 0..2048 {
        b.node(1, Some(root), None, i, &[], &[], None);
    }
    let bytes: &'static [u8] = b.finish().unwrap().encode().leak();
    let (owned, copied) = large_allocations(|| PlanInput::decode::<ALL_MASK>(bytes).unwrap());
    let (mapped, borrowed) =
        large_allocations(|| PlanInput::decode_mapped::<ALL_MASK>(bytes).unwrap());
    // Format-7 encodes each node in 33 bytes, including both ranges.
    assert_eq!(copied, (1, 2049 * 33));
    assert_eq!(borrowed, (0, 0));
    assert_eq!(mapped.plan(), owned.plan());
    assert!(mapped.plan().nodes.is_lent());
    assert!(!owned.plan().nodes.is_lent());
}

// Require plain vectors so owned readers cannot pull in mapped storage.
// This fixture keeps validation scratch and the binding dictionary below LARGE.
fn large_vector_allocations(p: &Plan) -> (usize, usize) {
    fn bytes<T>(rows: &Vec<T>) -> usize {
        std::mem::size_of_val(rows.as_slice())
    }
    [
        bytes(&p.derives),
        bytes(&p.regions),
        bytes(&p.arms),
        bytes(&p.args),
        bytes(&p.actions),
        bytes(&p.handlers),
        bytes(&p.slots),
        bytes(&p.component_uses),
        bytes(&p.writes),
        bytes(&p.params),
        bytes(&p.looks),
        bytes(&p.component_defs),
        bytes(&p.component_use_actions),
        bytes(&p.component_use_frames),
        bytes(&p.component_def_frames),
        bytes(&p.component_slots),
    ]
    .into_iter()
    .filter(|&size| size >= LARGE)
    .fold((0, 0), |(n, total), size| (n + 1, total + size))
}

#[test]
fn mapped_decode_only_allocates_the_owned_table_vectors() {
    let plan = build_populated_plan(2048);
    let bytes: &'static [u8] = plan.encode().leak();
    let (mapped_input, allocations) =
        large_allocations(|| PlanInput::decode_mapped::<ALL_MASK>(bytes).unwrap());
    let mapped = mapped_input.plan();
    let owned_input = PlanInput::decode::<ALL_MASK>(bytes).unwrap();
    let owned = owned_input.plan();
    let static_plan = Plan::decode_static(bytes).unwrap();

    assert_eq!(allocations, large_vector_allocations(owned));
    assert!(mapped.nodes.is_lent() && !mapped.bindings.is_lent());
    assert!(static_plan.nodes.is_lent() && static_plan.bindings.is_lent());
    assert!(!owned.nodes.is_lent() && !owned.bindings.is_lent());

    // Full structural equality and canonical Format-7 round-trip.
    assert_eq!(**mapped, **owned);
    assert_eq!(*mapped.as_ref(), static_plan);
    assert_eq!(mapped.encode(), bytes);
    assert_eq!(owned.encode(), bytes);
    assert_eq!(static_plan.encode(), bytes);
    assert_eq!(mapped.structure(), owned.structure());

    assert_eq!(mapped.node(NodesId(17)), owned.node(NodesId(17)));
    assert_eq!(mapped.derive(DerivesId(17)), owned.derive(DerivesId(17)));
    assert_eq!(mapped.region(RegionsId(17)), owned.region(RegionsId(17)));
    assert_eq!(mapped.arm(ArmsId(17)), owned.arm(ArmsId(17)));
    assert_eq!(mapped.arg(ArgsId(1)), owned.arg(ArgsId(1)));
    assert_eq!(mapped.action(ActionsId(17)), owned.action(ActionsId(17)));
    assert_eq!(
        mapped.handler(HandlersId(17)),
        owned.handler(HandlersId(17))
    );
    assert_eq!(mapped.slot(SlotsId(17)), owned.slot(SlotsId(17)));
    assert_eq!(
        mapped.component_use(ComponentUsesId(17)),
        owned.component_use(ComponentUsesId(17))
    );
    assert_eq!(mapped.write(WritesId(17)), owned.write(WritesId(17)));
    assert_eq!(mapped.param(ParamsId(0)), owned.param(ParamsId(0)));
    assert_eq!(mapped.look(LooksId(17)), owned.look(LooksId(17)));
    assert_eq!(
        mapped.component_def(ComponentDefsId(0)),
        owned.component_def(ComponentDefsId(0))
    );
    assert_eq!(
        mapped.component_use_action(ComponentUseActionsId(0)),
        owned.component_use_action(ComponentUseActionsId(0))
    );
    assert_eq!(
        mapped.component_use_frame(ComponentUseFramesId(0)),
        owned.component_use_frame(ComponentUseFramesId(0))
    );
    assert_eq!(
        mapped.component_def_frame(ComponentDefFramesId(0)),
        owned.component_def_frame(ComponentDefFramesId(0))
    );
    assert_eq!(
        mapped.component_slot(ComponentSlotsId(0)),
        owned.component_slot(ComponentSlotsId(0))
    );

    assert!(mapped.derives.iter().rev().eq(owned.derives.iter().rev()));
    assert!(mapped.regions.iter().rev().eq(owned.regions.iter().rev()));
    assert_eq!(
        mapped.handlers.iter().nth(500),
        owned.handlers.iter().nth(500)
    );
    assert_eq!(mapped.derives.get(mapped.derives.len()), None);
    assert_eq!(mapped.regions.get(usize::MAX), None);

    let mut edited = (**mapped).clone();
    edited.derives[0].unsettled = !edited.derives[0].unsettled;
    assert!(edited.nodes.is_lent());
    assert_ne!(edited.derive(DerivesId(0)), mapped.derive(DerivesId(0)));
    edited.nodes.to_mut()[1].order = 7;
    assert!(!edited.nodes.is_lent());
    assert!(mapped.nodes.is_lent());
    assert_ne!(edited.node(NodesId(1)), mapped.node(NodesId(1)));
    assert_eq!(mapped.encode(), bytes);
    assert_eq!(Plan::decode(&edited.encode()).unwrap(), edited);
}

#[test]
fn mapped_and_owned_decoders_agree_on_every_truncation_and_corrupt_row() {
    let plan = build_populated_plan(8);
    let bytes: &'static [u8] = plan.encode().leak();

    // Every single byte prefix produces the exact same PlanError.
    for end in 0..bytes.len() {
        let owned_err = PlanInput::decode::<ALL_MASK>(&bytes[..end]).err().unwrap();
        assert_eq!(
            PlanInput::decode_mapped::<ALL_MASK>(&bytes[..end]).err(),
            Some(owned_err.clone()),
            "mapped mismatch at truncation offset {end}"
        );
        assert_eq!(
            Plan::decode_static(&bytes[..end]).err(),
            Some(owned_err),
            "static mismatch at truncation offset {end}"
        );
    }

    // Flip discriminant / bool fields in derives, regions, handlers, slots
    // and check both full-length and truncated-after-corruption error parity.
    let mut alt = plan.clone();
    alt.derives[1].unsettled = !alt.derives[1].unsettled;
    alt.regions[1].kind = RegionKind::Match;
    alt.handlers[1].event = EventKind::Submit;
    alt.slots[1].persist = !alt.slots[1].persist;
    let alt_bytes = alt.encode();
    let diff_positions: Vec<usize> = bytes
        .iter()
        .zip(&alt_bytes)
        .enumerate()
        .filter_map(|(i, (a, b))| (a != b).then_some(i))
        .collect();
    assert_eq!(diff_positions.len(), 4);

    for at in diff_positions {
        let mut bad = bytes.to_vec();
        bad[at] = 0xfe;
        let leaked: &'static [u8] = bad.leak();
        let owned_err = PlanInput::decode::<ALL_MASK>(leaked).err().unwrap();
        assert!(
            matches!(owned_err, PlanError::UnknownEnum { .. }),
            "expected UnknownEnum at {at}, got {owned_err:?}"
        );
        assert_eq!(
            PlanInput::decode_mapped::<ALL_MASK>(leaked).err(),
            Some(owned_err.clone()),
            "mapped mismatch for corrupt discriminant at {at}"
        );
        assert_eq!(
            Plan::decode_static(leaked).err(),
            Some(owned_err.clone()),
            "static mismatch for corrupt discriminant at {at}"
        );

        // Truncate right after the corrupted byte: earlier UnknownEnum must still beat Truncated.
        let cut = (at + 1).min(leaked.len() - 1);
        let trunc_owned = PlanInput::decode::<ALL_MASK>(&leaked[..cut]).err().unwrap();
        assert_eq!(trunc_owned, owned_err);
        assert_eq!(
            PlanInput::decode_mapped::<ALL_MASK>(&leaked[..cut]).err(),
            Some(trunc_owned.clone()),
            "mapped truncation-after-corrupt mismatch at {at}"
        );
        assert_eq!(
            Plan::decode_static(&leaked[..cut]).err(),
            Some(trunc_owned),
            "static truncation-after-corrupt mismatch at {at}"
        );
    }
}
