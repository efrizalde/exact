use exact_plan::{
    asm::Asm,
    builder::PlanBuilder,
    bytes::{Reader, Writer},
    collection::{Admission, CollectionPlan, Declaration, Error, KEY_ASCENDING, ORIGIN},
    BindingKind, BindingsRow, FieldsId, Plan, PlanError, RegionKind, TypeKind, TypesId, Value,
};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    num::NonZeroU32,
};

struct ProbeAllocator;

thread_local! {
    static WATCH: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static REALLOCS: Cell<usize> = const { Cell::new(0) };
}

#[global_allocator]
static ALLOCATOR: ProbeAllocator = ProbeAllocator;

fn record_allocation(bytes: usize) {
    let _ = WATCH.try_with(|watch| {
        let (size, count) = watch.get();
        if size == usize::MAX || bytes == size {
            watch.set((size, count + 1));
        }
    });
}

unsafe impl GlobalAlloc for ProbeAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_allocation(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record_allocation(size);
        let _ = REALLOCS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[test]
fn splitting_the_same_text_across_pool_entries_costs_no_allocations() {
    let allocations = |words: &[&str]| {
        let mut plan = PlanBuilder::new(1, 1).finish().unwrap();
        for &word in words {
            plan.strings.push(word);
        }
        let bytes = plan.encode();
        WATCH.with(|watch| watch.set((usize::MAX, 0)));
        let decoded = Plan::decode(&bytes).unwrap();
        let (_, count) = WATCH.with(|watch| watch.replace((0, 0)));
        assert_eq!(decoded.encode(), bytes);
        count
    };
    let text = "é".repeat(16_385);
    assert_eq!(
        allocations(&[&text[..16_384], "", &text[16_384..]]),
        allocations(&[&text])
    );
}

#[test]
fn schema_skips_unrelated_pools_and_tables() {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    let record = b.record("Row", &[("clé", string)]);
    let rows = b.list_with_maximum(record, NonZeroU32::new(3));
    let source = b.source("load", &[string, record], rows);
    b.source("save", &[record], string);
    b.source("all", &[], rows);
    let lean = b.plan().clone();
    b.module(
        source,
        ("example", "data"),
        "load",
        false,
        false,
        "always",
        "",
        "{}",
    );
    let expr = b.constant(&Value::str("value"));
    b.derive("derived", string, expr);
    b.resource("rows", "load", &[expr], rows, None);
    b.action("save", &[("value", string)], &[], expr);
    b.region(RegionKind::Each, None, None, 1, expr, expr, 1);
    b.node(
        0,
        None,
        None,
        0,
        &[BindingsRow {
            kind: BindingKind::Prop,
            id: 0,
            expr,
            written: true,
        }],
        &[],
        None,
    );
    let mut plan = b.finish().unwrap();
    plan.app_id = "example".into();
    plan.data.to_mut().resize(32_769, 1);
    let bytes = plan.encode();
    let mut full = Plan::decode(&bytes).unwrap();
    assert_eq!(full, plan);
    assert_eq!(full.encode(), bytes);
    assert_eq!(full.nodes.to_mut().capacity(), 1);
    assert_eq!(full.bindings.to_mut().capacity(), 1);
    assert_eq!(full.args.capacity(), 1);
    assert_eq!(full.params.capacity(), 1);

    let read = |bytes: &[u8]| {
        WATCH.with(|watch| watch.set((usize::MAX, 0)));
        REALLOCS.with(|count| count.set(0));
        let schema = Plan::decode_schema(bytes).unwrap();
        let (_, count) = WATCH.with(|watch| watch.replace((0, 0)));
        assert_eq!(REALLOCS.with(Cell::get), 0);
        (schema, count)
    };
    let (schema, count) = read(&bytes);
    assert_eq!(count, read(&lean.encode()).1);
    // String text and offsets, then one allocation for each of the four row tables.
    assert_eq!(count, 6);
    assert_eq!(schema.types, full.types);
    assert_eq!(schema.fields, full.fields);
    assert_eq!(schema.strings, full.strings);
    assert_eq!(schema.sources, full.sources);
    assert_eq!(schema.source_params, full.source_params);
    assert_eq!(schema.types.capacity(), schema.types.len());
    assert_eq!(schema.fields.capacity(), schema.fields.len());
    assert_eq!(schema.sources.capacity(), schema.sources.len());
    assert_eq!(schema.source_params.capacity(), schema.source_params.len());
}

#[test]
fn schema_does_not_grow_the_type_stack_for_forward_references() {
    let mut b = PlanBuilder::new(1, 1);
    let mut ty = b.primitive(TypeKind::String);
    for _ in 0..64 {
        ty = b.option(ty);
    }
    let mut plan = b.finish().unwrap();
    plan.types.reverse();
    for (i, row) in plan.types.iter_mut().enumerate() {
        row.elem = row.elem.map(|_| TypesId(i as u32 + 1));
    }
    let bytes = plan.encode();
    REALLOCS.with(|count| count.set(0));
    let schema = Plan::decode_schema(&bytes).unwrap();
    assert_eq!(REALLOCS.with(Cell::get), 0);
    assert_eq!(schema.types, plan.types);
    assert!(schema.sources.is_empty() && schema.source_params.is_empty());
}

#[test]
fn schema_and_full_decode_reject_the_same_framing_and_type_errors() {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    let row = b.record("Row", &[("clé", string)]);
    b.list_with_maximum(row, NonZeroU32::new(2));
    b.source("load", &[string], row);
    let plan = b.finish().unwrap();
    let bytes = plan.encode();
    let refuse = |input: &[u8]| {
        let error = Plan::decode(input).unwrap_err();
        assert_eq!(Plan::decode_schema(input).unwrap_err(), error);
        error
    };
    for end in 0..bytes.len() {
        refuse(&bytes[..end]);
    }
    // Magic, version, core digest and the first optional table digest.
    for at in [0, 4, 8, 47] {
        let mut damaged = bytes.clone();
        damaged[at] ^= 1;
        refuse(&damaged);
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(refuse(&trailing), PlanError::TrailingBytes(1));
    let mut damaged = bytes;
    let word = "clé".as_bytes();
    let at = damaged.windows(word.len()).position(|w| w == word).unwrap();
    damaged[at] = 0xff;
    assert_eq!(refuse(&damaged), PlanError::BadUtf8);
    // A later incomplete length must not hide the invalid string.
    assert_eq!(refuse(&damaged[..at + word.len() + 1]), PlanError::BadUtf8);

    let mut bad = plan.clone();
    bad.fields[0].ty = row;
    assert!(matches!(refuse(&bad.encode()), PlanError::TypeCycle { .. }));
    bad.fields[0].ty.0 = u32::MAX;
    assert!(matches!(
        refuse(&bad.encode()),
        PlanError::BadReference {
            table: "fields",
            ..
        }
    ));
    let mut bad = plan;
    bad.types[0].fields.len = u32::MAX;
    assert!(matches!(
        refuse(&bad.encode()),
        PlanError::BadReference { table: "types", .. }
    ));
}

#[test]
fn straight_line_code_needs_no_jump_storage() {
    let mut b = PlanBuilder::new(1, 1);
    let code = b.constant(&Value::Number(1.0));
    let plan = b.finish().unwrap();
    WATCH.with(|watch| watch.set((usize::MAX, 0)));
    let result = plan.check_code(code);
    let (_, allocations) = WATCH.with(|watch| watch.replace((0, 0)));
    assert_eq!((result, allocations), (Ok(()), 0));
}

#[test]
fn site_count_is_bounded_by_bytes_before_allocation() {
    let cases = [8, 64, 1_000_000].map(|rows| {
        let count = rows * 2;
        let mut block = Writer::default();
        block.u8(1);
        block.string("notes");
        block.u32(0);
        block.u32(0);
        block.u8(ORIGIN);
        block.u8(1);
        block.u8(KEY_ASCENDING);
        block.u32(0);
        block.f64(48.0);
        for slot in [0, 1, 2] {
            block.u32(slot);
        }
        block.u32(count);
        block.bytes(&vec![0; rows as usize * 25]);
        let block = block.into_vec();
        let mut envelope = Writer::default();
        envelope.bytes(exact_plan::collection::MAGIC);
        envelope.u64(exact_plan::collection::DIGEST);
        envelope.u32(block.len() as u32);
        envelope.bytes(&block);
        let bytes = envelope.into_vec();

        // Result's iterator grows the vector to at least this capacity when
        // reading the available rows before detecting the shortfall.
        let allocation_size = (rows as usize).next_power_of_two()
            * std::mem::size_of::<exact_plan::collection::WriteSite>();
        let started = std::time::Instant::now();
        WATCH.with(|watch| watch.set((allocation_size, 0)));
        let result = CollectionPlan::decode(&bytes, Admission::Open);
        let (_, allocations) = WATCH.with(|watch| watch.replace((0, 0)));
        println!(
            "{rows} rows, {count} announced, {allocations} site allocations at {allocation_size} bytes, {:?}",
            started.elapsed()
        );
        (count, result, allocations)
    });
    for (count, result, allocations) in cases {
        assert_eq!(
            (result, allocations),
            (
                Err(Error::Collection {
                    name: "notes".into(),
                    reason: exact_plan::collection::Refusal::Declaration(PlanError::BadCount(
                        count
                    )),
                }),
                0
            ),
            "{count} announced sites"
        );
    }
}

#[test]
#[ignore = "the ordinary decoder needs a contiguous v6 body with the region kind restored"]
fn damaged_tail_allocates_no_full_body_copy() {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    let shape = b.record("Note", &[("id", string)]);
    b.list_with_maximum(shape, NonZeroU32::new(2));
    let enabled = b.constant(&Value::Bool(true));
    let disabled = b.constant(&Value::Bool(false));
    let pitch = b.constant(&Value::Number(48.0));
    let none = b.constant(&Value::Option(None));
    let bool_ty = b.primitive(TypeKind::Bool);
    let failure_ty = b.record(
        "Failure",
        &[("code", string), ("message", string), ("reason", string)],
    );
    let failure_ty = b.option(failure_ty);
    let pending = b.slot("notes.pending", bool_ty, enabled);
    let current = b.slot("notes.current", bool_ty, disabled);
    let failure = b.slot("notes.failure", failure_ty, none);
    let list = b.node(
        4,
        None,
        None,
        0,
        &[
            BindingsRow {
                kind: BindingKind::Prop,
                id: 37, // Virtualized
                expr: enabled,
                written: true,
            },
            BindingsRow {
                kind: BindingKind::Prop,
                id: 79, // Estimated item height
                expr: pitch,
                written: true,
            },
        ],
        &[],
        None,
    );
    let mut empty = Asm::new();
    empty.list(0);
    let empty = b.code(empty);
    let mut key = Asm::new();
    key.load_item(0).field(0);
    let key = b.code(key);
    let (region, _) = b.region(RegionKind::Each, Some(list), None, 0, empty, key, 1);
    let declaration = Declaration {
        name: "notes".into(),
        shape,
        key: FieldsId(0),
        authority: ORIGIN,
        order: vec![KEY_ASCENDING],
        region,
        pitch: 48.0,
        pending,
        current,
        failure,
        sites: Default::default(),
        entities: vec![String::new()],
        served: None,
    };
    let mut plan = b.finish().unwrap();
    // Distinguish one body-sized allocation from the smaller decoder allocations.
    plan.data.to_mut().resize(8192, 0);
    let bytes = CollectionPlan::encode(&plan, &[declaration]).unwrap();
    let mut reader = Reader::new(&bytes);
    reader.bytes(12).unwrap();
    let declaration_len = reader.u32().unwrap();
    reader.bytes(declaration_len as usize).unwrap();
    let length_at = reader.position();
    let damaged_len = reader.u32().unwrap() - 1;
    let body = reader.bytes(damaged_len as usize).unwrap();
    let mut input = Writer::default();
    input.bytes(&bytes[..length_at]);
    input.u32(damaged_len);
    input.bytes(body);
    let input = input.into_vec();

    WATCH.with(|watch| watch.set((damaged_len as usize, 0)));
    let result = CollectionPlan::decode(&input, Admission::Open);
    let (_, allocations) = WATCH.with(|watch| watch.replace((0, 0)));
    assert_eq!(
        result,
        Err(Error::Format(PlanError::Truncated {
            needed: 4,
            available: 3,
        }))
    );
    assert_eq!(allocations, 0, "{damaged_len}-byte body-sized allocations");
}

#[test]
fn owned_nodes_expand_only_on_mutation() {
    let mut builder = PlanBuilder::new(1, 1);
    let root = builder.node(0, None, None, 0, &[], &[], None);
    for i in 0..4096 {
        builder.node(1, Some(root), None, i, &[], &[], None);
    }
    let plan = builder.finish().unwrap();
    let bytes = plan.encode();
    let expanded = plan.nodes.len() * size_of::<exact_plan::NodesRow>();
    WATCH.with(|watch| watch.set((expanded, 0)));
    let decoded = Plan::decode(&bytes).unwrap();
    let mut copy = decoded.nodes.clone();
    let (_, allocations) = WATCH.with(|watch| watch.replace((0, 0)));
    assert_eq!(allocations, 0);
    assert!(copy.iter().rev().eq(plan.nodes.iter().rev()));
    copy.to_mut()[4096].order = 7;
    assert_eq!(copy.get(4096).unwrap().order, 7);
    assert_eq!(decoded.encode(), bytes);
}

#[test]
fn repeated_bindings_keep_their_ids_without_retaining_a_row_per_id() {
    let mut builder = PlanBuilder::new(1, 1);
    let expr = builder.constant(&Value::Unit);
    let row = BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr,
        written: true,
    };
    let mut rows = vec![row; 8192];
    rows[1].written = false;
    rows[2].kind = BindingKind::Style;
    rows[3].id = 1;
    rows[8191].expr = builder.constant(&Value::Bool(true));
    builder.node(0, None, None, 0, &rows, &[], None);
    let mut plan = builder.finish().unwrap();
    let bytes = plan.encode();
    WATCH.with(|watch| watch.set((std::mem::size_of_val(&rows[..]), 0)));
    let decoded = Plan::decode(&bytes).unwrap();
    let mut copy = decoded.bindings.clone();
    let (_, full_tables) = WATCH.with(|watch| watch.replace((0, 0)));
    assert_eq!(full_tables, 0);
    assert_eq!(decoded.encode(), bytes);
    assert!(decoded.bindings.iter().rev().eq(rows.iter().rev().copied()));
    let (count, slot) = decoded.bindings.fact_slots();
    assert_eq!(count, 5);
    assert_eq!(
        [0, 1, 2, 3, 4, 8191].map(|i| slot(exact_plan::BindingsId(i))),
        [0, 1, 2, 3, 0, 4]
    );

    copy.to_mut()[4].id = 9;
    assert_eq!(copy.get(4).unwrap().id, 9);
    assert_eq!(copy.get(0), Some(row));
    assert_eq!(decoded.bindings.get(4), Some(row));

    plan.bindings.to_mut()[8189].expr.len = u32::MAX;
    assert_eq!(
        Plan::decode(&plan.encode()),
        Err(PlanError::BadReference {
            table: "bindings",
            row: 8189,
            field: "expr",
        })
    );
}

#[test]
fn a_full_binding_dictionary_preserves_the_shared_prefix_and_remaining_rows() {
    let mut builder = PlanBuilder::new(1, 1);
    let expr = builder.constant(&Value::Unit);
    let rows: Vec<_> = (0u16..8192)
        .map(|i| BindingsRow {
            kind: BindingKind::Prop,
            id: i.saturating_sub(2048),
            expr,
            written: true,
        })
        .collect();
    builder.node(0, None, None, 0, &rows, &[], None);
    let plan = builder.finish().unwrap();
    let bytes = plan.encode();
    let decoded = Plan::decode(&bytes).unwrap();
    assert_eq!(decoded, plan);
    assert_eq!(decoded.encode(), bytes);
}

#[test]
fn jump_storage_is_reused_but_instruction_boundaries_are_local_to_each_body() {
    use exact_plan::{CodeError, Opcode};
    let mut b = PlanBuilder::new(1, 1);
    let mut body = Asm::new();
    let end = body.label();
    body.jump(end);
    for _ in 0..59 {
        body.simple(Opcode::Unit);
    }
    body.place(end);
    let first = b.code(body);
    let mut body = Asm::new();
    let end = body.label();
    body.jump(end);
    for _ in 0..54 {
        body.simple(Opcode::Unit);
    }
    body.number(1.).place(end);
    let second = b.code(body);
    let row = |expr| BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr,
        written: true,
    };
    b.node(0, None, None, 0, &[row(first), row(second)], &[], None);
    let mut p = b.finish().unwrap();
    let work = |plan: &Plan| {
        WATCH.with(|watch| watch.set((usize::MAX, 0)));
        plan.validate().unwrap();
        WATCH.with(|watch| watch.replace((0, 0))).1
    };
    let pair = work(&p);
    p.bindings.to_mut().resize(512, row(first));
    assert_eq!(work(&p), pair);
    // Offset 64 ends an instruction only in the first body.
    p.code.to_mut()[second.offset as usize + 1] = 64;
    assert_eq!(
        Plan::decode(&p.encode()),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 1,
            field: "expr",
            error: CodeError::BadJump { pc: 0, target: 64 },
        })
    );
}

#[test]
fn fast_single_instruction_checks_and_non_lent_table_discriminants_fail_closed() {
    use exact_plan::CodeError;
    let mut b = PlanBuilder::new(1, 1);
    let ty = b.primitive(TypeKind::Bool);
    let init = b.constant(&Value::Bool(true));
    let slot = b.slot("flag", ty, init);
    let mut load = Asm::new();
    load.load_slot(slot);
    let subj = b.code(load);
    let derive = b.derive("d", ty, init);
    let mut load_derive = Asm::new();
    load_derive.load_derive(derive);
    let derived = b.code(load_derive);
    let unit = b.constant(&Value::Unit);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let (_reg, _arms) = b.region(RegionKind::When, Some(root), None, 0, subj, unit, 2);
    let num = b.constant(&Value::Number(1.0));
    let txt = b.constant(&Value::str("ok"));
    let row = |expr| BindingsRow {
        kind: BindingKind::Prop,
        id: 0,
        expr,
        written: true,
    };
    b.node(
        0,
        Some(root),
        None,
        1,
        &[row(num), row(txt), row(derived)],
        &[],
        None,
    );
    let plan = b.finish().unwrap();

    // Non-finite single-instruction Number literal is refused.
    let mut bad_num = plan.clone();
    bad_num.code.to_mut()[num.offset as usize + 1..num.offset as usize + 9]
        .copy_from_slice(&f64::NAN.to_le_bytes());
    assert_eq!(
        Plan::decode(&bad_num.encode()),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 0,
            field: "expr",
            error: CodeError::NonFinite { pc: 0 },
        })
    );

    // Out-of-bounds single-instruction Str literal is refused.
    let mut bad_str = plan.clone();
    bad_str.code.to_mut()[txt.offset as usize + 1..txt.offset as usize + 5]
        .copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(
        Plan::decode(&bad_str.encode()),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 1,
            field: "expr",
            error: CodeError::BadIndex {
                pc: 0,
                table: "strings",
                index: 999,
            },
        })
    );

    // Out-of-bounds single-instruction LoadSlot is refused.
    let mut bad_slot = plan.clone();
    bad_slot.code.to_mut()[subj.offset as usize + 1..subj.offset as usize + 5]
        .copy_from_slice(&99u32.to_le_bytes());
    assert_eq!(
        Plan::decode(&bad_slot.encode()),
        Err(PlanError::BadCode {
            table: "regions",
            row: 0,
            field: "subject",
            error: CodeError::BadIndex {
                pc: 0,
                table: "slots",
                index: 99,
            },
        })
    );

    // Invalid enum discriminant in a fast-decoded non-lent table (`regions.kind`) is refused.
    let mut bytes = plan.encode();
    // Corrupt `regions` kind byte (first byte of the regions payload, validated on decode).
    let mut bad_region_plan = plan.clone();
    bad_region_plan.regions[0].kind = RegionKind::Match;
    let alt = bad_region_plan.encode();
    let kind_at = bytes
        .iter()
        .zip(&alt)
        .position(|(a, b)| a != b)
        .expect("region kind byte position");
    bytes[kind_at] = 99;
    assert_eq!(
        Plan::decode(&bytes),
        Err(PlanError::UnknownEnum {
            table: "regions",
            field: "kind",
            value: 99,
        })
    );

    // Out-of-bounds single-instruction LoadDerive is refused.
    let mut bad_derive = plan.clone();
    bad_derive.code.to_mut()[derived.offset as usize + 1..derived.offset as usize + 5]
        .copy_from_slice(&77u32.to_le_bytes());
    assert_eq!(
        Plan::decode(&bad_derive.encode()),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 2,
            field: "expr",
            error: CodeError::BadIndex {
                pc: 0,
                table: "derives",
                index: 77,
            },
        })
    );
    assert!(Plan::decode(&plan.encode()).is_ok());
}
