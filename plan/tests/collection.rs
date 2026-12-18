use exact_plan::{
    asm::Asm,
    builder::PlanBuilder,
    bytes::{Reader, Writer},
    collection::{
        Admission, CollectionPlan, Declaration, Error, Operation, Refusal, ServedPart, WriteSite,
        DIGEST, KEY_ASCENDING, MAGIC, ORIGIN, ROW_FIELDS, SERVED, SERVED_DIGEST, SERVED_ORDER,
    },
    ActionsId, ArmsId, BindingKind, BindingsRow, Code, FetchesId, FieldsId, FieldsRange, FieldsRow,
    ListMaximaRow, Opcode, Plan, PlanError, RegionKind, RegionsId, SlotsId, StrId, TypeKind,
    TypesId, TypesRow, Value,
};
use std::num::NonZeroU32;

fn simple_served(source: FetchesId) -> ServedPart {
    ServedPart {
        source,
        second_key: None,
        field_pointers: Vec::new(),
    }
}

fn notes(maxima: bool) -> (Plan, Declaration) {
    notes_with(maxima, false)
}

/// The Notes plan; `served`, its rows from a declared source with no writes.
fn notes_with(maxima: bool, served: bool) -> (Plan, Declaration) {
    let mut b = PlanBuilder::new(1, 1);
    let string = b.primitive(TypeKind::String);
    b.primitive(TypeKind::Number);
    let shape = b.record("Note", &[("id", string), ("title", string)]);
    let key = FieldsId(b.plan().types[shape.0 as usize].fields.start);
    if maxima {
        b.list_with_maximum(shape, NonZeroU32::new(2));
    }
    let unit = b.constant(&Value::Unit);
    let failure = b.record(
        "Failure",
        &[("code", string), ("message", string), ("reason", string)],
    );
    let outcome = b.option(failure);
    let none = b.constant(&Value::Option(None));
    let result = b.slot("saved", outcome, none);
    let mutation_result = b.slot("response", outcome, none);
    b.mutation("response", mutation_result, failure);
    let bool_ty = b.primitive(TypeKind::Bool);
    let disabled = b.constant(&Value::Bool(false));
    let enabled = b.constant(&Value::Bool(true));
    let pending = b.slot("notes.pending", bool_ty, enabled);
    let current = b.slot("notes.current", bool_ty, disabled);
    let collection_failure = b.slot("notes.failure", outcome, none);
    let saved_pending = b.slot("saved.pending", bool_ty, disabled);
    let mut number_bytes = [0; 8];
    number_bytes[7] = Opcode::Unit as u8;
    let number = b.constant(&Value::Number(f64::from_le_bytes(number_bytes)));
    let pitch = b.constant(&Value::Number(48.0));
    b.string_enum(&["id".into()]);
    let root = b.node(0, None, None, 0, &[], &[], None);
    let list = b.node(
        4,
        Some(root),
        None,
        1,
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
    b.region(RegionKind::When, Some(root), None, 0, disabled, unit, 2);
    let mut empty = Asm::new();
    empty.list(0);
    let empty = b.code(empty);
    let mut item_key = Asm::new();
    item_key.load_item(0).field(0);
    let item_key = b.code(item_key);
    let (region, _) = b.region(RegionKind::Each, Some(list), None, 0, empty, item_key, 1);
    b.region(RegionKind::Each, Some(root), None, 2, number, unit, 1);

    let draft_shape = b.record("NoteDraft", &[("title", string)]);
    let mut draft_code = Asm::new();
    draft_code.str(b.str("Draft")).record(draft_shape);
    let draft = b.code(draft_code);
    let mut edit_code = Asm::new();
    edit_code.str(b.str("id")).str(b.str("Edit")).record(shape);
    let edited = b.code(edit_code);
    let id = b.constant(&Value::str("id"));
    let mut action = Asm::new();
    action
        .str(StrId(0))
        .simple(Opcode::Pop)
        .simple(Opcode::Unit)
        .simple(Opcode::Pop);
    let body = b.code(action);
    let mut named_action = Asm::new();
    named_action
        .str(StrId(0))
        .simple(Opcode::Pop)
        .simple(Opcode::None)
        .simple(Opcode::Pop);
    let named_body = b.code(named_action);
    let sites = [
        ("add", Operation::Add, draft, None),
        ("save", Operation::Put, edited, Some(result)),
        ("remove", Operation::Remove, id, None),
    ]
    .map(|(name, operation, argument, result)| WriteSite {
        action: b.action(
            name,
            &[],
            if name == "add" {
                std::slice::from_ref(&mutation_result)
            } else {
                &[]
            },
            if result.is_some() { named_body } else { body },
        ),
        statement_offset: 6,
        operation,
        argument,
        result,
        pending: result.map(|_| saved_pending),
    });
    if served {
        let list = b.list(shape);
        let source = b.source("notes", &[], list);
        let (url, origin) = ("https://notes.test/all", "https://notes.test");
        b.fetch(source, "GET", url, origin, &[], &[], "", "", "");
        // A second source, of another type: no served declaration may name it.
        let flag = b.source("flag", &[], bool_ty);
        let (url, origin) = ("https://notes.test/flag", "https://notes.test");
        b.fetch(flag, "GET", url, origin, &[], &[], "", "", "");
    }
    (
        b.finish().unwrap(),
        Declaration {
            name: "notes".into(),
            shape,
            key,
            authority: if served { SERVED } else { ORIGIN },
            order: vec![KEY_ASCENDING],
            region,
            pitch: 48.0,
            pending,
            current,
            failure: collection_failure,
            sites: if served {
                Default::default()
            } else {
                Vec::from(sites).into()
            },
            entities: vec![String::new(); 2],
            served: served.then_some(simple_served(FetchesId(0))),
        },
    )
}

fn declaration_block(declarations: &[Declaration]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(declarations.len().try_into().unwrap());
    for decl in declarations {
        let Declaration {
            name,
            shape,
            key,
            authority,
            order,
            region,
            pitch,
            pending,
            current,
            failure,
            sites,
            entities,
            served,
        } = decl;
        w.string(name);
        w.u32(shape.0);
        w.u32(key.0);
        w.u8(*authority);
        w.u8(order.len().try_into().unwrap());
        w.bytes(order);
        w.u32(region.0);
        w.f64(*pitch);
        for id in [pending, current, failure] {
            w.u32(id.0);
        }
        w.u32(sites.len().try_into().unwrap());
        for site in sites {
            let WriteSite {
                action,
                statement_offset,
                operation,
                argument: Code { offset, len },
                result,
                pending,
            } = site;
            w.u32(action.0);
            w.u32(*statement_offset);
            w.u8(*operation as u8);
            w.u32(*offset);
            w.u32(*len);
            w.u32(result.map_or(u32::MAX, |id| id.0));
            w.u32(pending.map_or(u32::MAX, |id| id.0));
        }
        w.u32(entities.len().try_into().unwrap());
        for entity in entities {
            w.string(entity);
        }
        if let Some(ServedPart {
            source,
            second_key,
            field_pointers,
        }) = served
        {
            w.u32(source.0);
            if second_key.is_some() || !field_pointers.is_empty() || order == &[SERVED_ORDER] {
                w.u32(second_key.map_or(u32::MAX, |id| id.0));
                w.u32(field_pointers.len().try_into().unwrap());
                for ptr in field_pointers {
                    w.string(ptr);
                }
            }
        }
    }
    w.into_vec()
}

fn envelope(block: &[u8], body: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.bytes(MAGIC);
    w.u64(DIGEST);
    w.u32(block.len().try_into().unwrap());
    w.bytes(block);
    w.u32(body.len().try_into().unwrap());
    w.bytes(body);
    w.into_vec()
}

fn split(bytes: &[u8]) -> (&[u8], &[u8]) {
    let mut r = Reader::new(bytes);
    assert_eq!(r.bytes(4).unwrap(), MAGIC);
    assert_eq!(r.u64().unwrap(), DIGEST);
    let len = r.u32().unwrap();
    let block = r.bytes(len as usize).unwrap();
    let len = r.u32().unwrap();
    let body = r.bytes(len as usize).unwrap();
    assert!(r.is_empty());
    (block, body)
}

fn named(reason: Refusal) -> Error {
    Error::Collection {
        name: "notes".into(),
        reason,
    }
}

fn type_id(plan: &Plan, kind: TypeKind) -> TypesId {
    TypesId(plan.types.iter().position(|row| row.kind == kind).unwrap() as u32)
}

fn assert_refused(reason: Refusal, mutate: impl Fn(&mut Plan, &mut Declaration)) {
    let actual = outcomes(&mutate).map(|(_, _, encoded, opened)| (encoded, opened));
    let expected = Some(named(reason));
    assert_eq!(
        actual,
        [
            (expected.clone(), expected.clone()),
            (expected.clone(), expected)
        ],
        "typed encode and Open for both v6 formats"
    );
}

type Outcome = (Plan, Declaration, Option<Error>, Option<Error>);

/// The mutated plan, and its typed encode and Open, in both v6 formats.
fn outcomes(mutate: &dyn Fn(&mut Plan, &mut Declaration)) -> [Outcome; 2] {
    // The region's guard byte and its offset in the ordinary body.
    let guard = |plan: &Plan, decl: &Declaration| {
        let control = CollectionPlan::encode(plan, std::slice::from_ref(decl)).ok()?;
        let (_, guarded) = split(&control);
        let at = plan
            .encode()
            .iter()
            .zip(guarded)
            .position(|(o, g)| o != g)?;
        Some((at, guarded[at]))
    };
    [false, true].map(|maxima| {
        let (mut plan, mut decl) = notes(maxima);
        let before = guard(&plan, &decl).unwrap();
        let sites = decl.sites.clone();
        mutate(&mut plan, &mut decl);
        // A mutation that grows the plan moves the guard; find it with the original sites.
        let probe = Declaration {
            sites,
            ..decl.clone()
        };
        let (guard_at, guarded) = guard(&plan, &probe).unwrap_or(before);
        let mut body = plan.encode();
        assert_eq!(Plan::decode(&body), Ok(plan.clone()));
        assert_eq!(body[guard_at], RegionKind::Each as u8);
        body[guard_at] = guarded;
        let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
        let opened = CollectionPlan::decode(
            &envelope(&declaration_block(std::slice::from_ref(&decl)), &body),
            Admission::Open,
        );
        (plan, decl, encoded.err(), opened.err())
    })
}

#[test]
fn statement_cannot_point_into_an_operand() {
    assert_refused(Refusal::Statement, |_, decl| {
        decl.sites[0].statement_offset = 1;
    });
}

#[test]
fn statement_cannot_be_shared_by_two_sites() {
    assert_refused(Refusal::Statement, |_, decl| {
        decl.sites[1].action = decl.sites[0].action;
    });
}

#[test]
fn result_slots_cannot_be_shared_by_different_operations() {
    assert_refused(Refusal::ResultSlot, |_, decl| {
        decl.sites[0].result = decl.sites[1].result;
        decl.sites[0].pending = decl.sites[1].pending;
    });
}

#[test]
fn stripped_result_binding_is_refused_by_name() {
    assert_refused(Refusal::ResultSlot, |_, decl| {
        decl.sites[1].result = None;
        decl.sites[1].pending = None;
    });
}

#[test]
fn a_collection_status_slot_cannot_be_shared() {
    assert_refused(Refusal::StatusSlot, |_, decl| {
        decl.pending = decl.current;
    });
}

#[test]
fn an_opening_slot_starts_pending() {
    assert_refused(Refusal::StatusSlot, |plan, decl| {
        plan.slots[decl.pending.0 as usize].init = plan.slot(decl.current).init;
    });
}

#[test]
fn a_write_pending_slot_starts_clear() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        let id = decl.sites[1].pending.unwrap();
        plan.slots[id.0 as usize].init = plan.slot(decl.pending).init;
    });
}

#[test]
fn a_collection_repeat_uses_the_port_window() {
    assert_refused(Refusal::Region, |plan, decl| {
        plan.regions[decl.region.0 as usize].subject = plan.region(RegionsId(0)).subject;
    });
}

#[test]
fn result_slot_cannot_be_owned_by_an_arm() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.slots[decl.sites[1].result.unwrap().0 as usize].owner = Some(ArmsId(0));
    });
}

#[test]
fn result_slot_requires_an_optional_failure() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.slots[decl.sites[1].result.unwrap().0 as usize].ty = decl.shape;
    });
}

#[test]
fn status_slots_require_the_failure_fields() {
    assert_refused(Refusal::StatusSlot, |plan, decl| {
        let slot = plan.slot(decl.sites[1].result.unwrap());
        let first = plan.type_(plan.type_(slot.ty).elem.unwrap()).fields.start;
        plan.fields[first as usize].ty = type_id(plan, TypeKind::Number);
    });
}

#[test]
fn region_requires_a_virtualized_list_binding() {
    assert_refused(Refusal::Region, |plan, _| {
        plan.nodes.to_mut()[1].bindings.len = 0;
    });
}

#[test]
fn region_refuses_a_disabled_virtualized_binding() {
    assert_refused(Refusal::Region, |plan, _| {
        plan.bindings.to_mut()[0].expr = plan.region(RegionsId(0)).subject;
    });
}

#[test]
fn key_field_requires_string_type() {
    assert_refused(Refusal::Key, |plan, decl| {
        plan.fields[decl.key.0 as usize].ty = type_id(plan, TypeKind::Number);
    });
}

#[test]
fn collection_key_excludes_string_enums() {
    assert_refused(Refusal::Key, |plan, decl| {
        plan.fields[decl.key.0 as usize].ty = TypesId(
            plan.types
                .iter()
                .position(|ty| ty.kind == TypeKind::String && ty.fields.len > 0)
                .unwrap() as u32,
        );
    });
}

#[test]
fn collection_region_inherits_its_list_arm() {
    // A site with a parent is refused at plan validation if its arm disagrees with its parent's.
    let (mut plan, decl) = notes(false);
    plan.regions[decl.region.0 as usize].arm = Some(ArmsId(0));
    assert_eq!(
        plan.validate().err(),
        Some(PlanError::BadReference {
            table: "regions",
            row: decl.region.0,
            field: "arm",
        })
    );
    assert_eq!(
        CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).err(),
        Some(Error::Format(PlanError::BadReference {
            table: "regions",
            row: decl.region.0,
            field: "arm",
        }))
    );
}

#[test]
fn collection_pitch_matches_its_list_height_estimate() {
    assert_refused(Refusal::Pitch, |_, decl| decl.pitch = 96.0);
}

#[test]
fn a_mutation_cannot_write_a_collection_result_slot() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.mutations[0].slot = decl.sites[1].result.unwrap();
    });
}

#[test]
fn an_action_cannot_write_a_collection_pending_slot() {
    assert_refused(Refusal::ResultSlot, |plan, decl| {
        plan.writes[0].slot = decl.sites[1].pending.unwrap();
    });
}

fn append_code(plan: &mut Plan, asm: Asm) -> Code {
    let bytes = asm.finish();
    let code = Code {
        offset: plan.code.len() as u32,
        len: bytes.len() as u32,
    };
    plan.code.to_mut().extend_from_slice(&bytes);
    code
}

#[test]
fn branching_argument_must_span_both_returns() {
    let (mut plan, mut decl) = notes(false);
    let mut asm = Asm::new();
    let otherwise = asm.label();
    let a = plan.strings.len() as u32;
    plan.strings.extend(["a".into(), "b".into()]);
    asm.bool(true)
        .jump_if_false(otherwise)
        .str(StrId(a))
        .simple(Opcode::Return);
    asm.place(otherwise).str(StrId(a + 1));
    let whole = append_code(&mut plan, asm);
    assert_eq!(whole.len, 19);
    let control = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, body) = split(&control);
    let actual = [
        whole,
        Code {
            offset: whole.offset,
            len: 13,
        },
        Code {
            offset: whole.offset + 13,
            len: 6,
        },
    ]
    .map(|code| {
        decl.sites[2].argument = code;
        (
            CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).err(),
            CollectionPlan::decode(
                &envelope(&declaration_block(std::slice::from_ref(&decl)), body),
                Admission::Open,
            )
            .err(),
        )
    });
    let bad = || Some(named(Refusal::Argument));
    assert_eq!(actual, [(None, None), (bad(), bad()), (bad(), bad())]);
}

#[test]
fn argument_parameter_bounds_match_the_ordinary_action_validator() {
    let (mut plan, mut decl) = notes(false);
    let mut asm = Asm::new();
    asm.load_param(0);
    let code = append_code(&mut plan, asm);
    let action = decl.sites[2].action;
    let mut ordinary = plan.clone();
    assert_eq!(ordinary.action(action).params.len, 0);
    ordinary.actions[action.0 as usize].body = code;
    assert_eq!(Plan::decode(&ordinary.encode()), Ok(ordinary));

    decl.sites[2].argument = code;
    let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_ok());
}

#[test]
fn argument_cannot_start_at_the_final_return() {
    assert_refused(Refusal::Argument, |_, decl| {
        let code = &mut decl.sites[0].argument;
        code.offset += code.len - 1;
        code.len = 1;
    });
}

#[test]
fn argument_cannot_omit_the_first_instruction() {
    assert_refused(Refusal::Argument, |_, decl| {
        let code = &mut decl.sites[1].argument;
        code.offset += 5;
        code.len -= 5;
    });
}

#[test]
fn argument_cannot_start_inside_an_operand() {
    assert_refused(Refusal::Argument, |plan, decl| {
        let number = plan.region(RegionsId(2)).subject;
        let argument = Code {
            offset: number.offset + number.len - 2,
            len: 2,
        };
        assert_eq!(
            plan.code(argument),
            [Opcode::Unit as u8, Opcode::Return as u8]
        );
        assert!(plan.check_code(argument).is_ok());
        decl.sites[0].argument = argument;
    });
}

#[test]
fn argument_cannot_span_two_code_units() {
    assert_refused(Refusal::Argument, |_, decl| {
        let next = decl.sites[1].argument;
        let code = &mut decl.sites[0].argument;
        assert_eq!(code.offset + code.len, next.offset);
        code.len += next.len;
    });
}

#[test]
fn ordinary_tail_refusal_precedes_argument_instruction_refusal() {
    let (plan, mut decl) = notes(true);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, body) = split(&bytes);
    decl.sites[0].argument.len = 1; // Str without its operand.
    let block = declaration_block(&[decl]);
    assert_eq!(
        CollectionPlan::decode(&envelope(&block, body), Admission::Open),
        Err(named(Refusal::Argument))
    );
    assert_eq!(
        CollectionPlan::decode(&envelope(&block, &body[..body.len() - 1]), Admission::Open),
        Err(Error::Format(PlanError::Truncated {
            needed: 4,
            available: 3,
        }))
    );
}

#[test]
fn entities_name_each_field_of_the_shape() {
    let (plan, mut decl) = notes(false);
    decl.entities.pop();
    assert_eq!(
        CollectionPlan::encode(&plan, &[decl]),
        Err(Error::Collection {
            name: "notes".into(),
            reason: Refusal::Shape,
        })
    );
}

#[test]
fn collection_envelope_roundtrips_the_notes_declaration() {
    for maxima in [false, true] {
        let (plan, decl) = notes(maxima);
        let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
        let decoded = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
        assert_eq!(decoded.plan(), &plan);
        assert_eq!(decoded.declaration(), &decl);
        assert_eq!(
            CollectionPlan::encode(decoded.plan(), std::slice::from_ref(decoded.declaration()))
                .unwrap(),
            bytes
        );
        let (block, body) = split(&bytes);
        assert_eq!(block, declaration_block(&[decl]));
        assert_eq!(block.len(), 136);
        assert_eq!(bytes.len() - body.len(), 156);
        let original = plan.encode();
        assert_eq!(body.len(), original.len());
        let differences: Vec<_> = original
            .iter()
            .copied()
            .zip(body.iter().copied())
            .filter(|(ordinary, selected)| ordinary != selected)
            .collect();
        assert_eq!(differences, [(RegionKind::Each as u8, 255)]);
        println!(
            "maxima={maxima} declaration={} B, body={} B, envelope={} B",
            block.len(),
            body.len(),
            bytes.len()
        );
    }
}

#[test]
fn an_old_reader_stops_at_the_magic() {
    let (plan, decl) = notes(false);
    let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
    for input in [&bytes[..4], &bytes] {
        assert_eq!(Plan::decode(input), Err(PlanError::BadMagic));
        assert_eq!(Plan::decode_terminal(input), Err(PlanError::BadMagic));
        assert_eq!(
            Plan::decode_snapshot(input, "snapshot"),
            Err(PlanError::BadMagic)
        );
    }
    let bytes = Box::leak(bytes.into_boxed_slice());
    assert_eq!(Plan::decode_static(bytes), Err(PlanError::BadMagic));
}

#[test]
fn a_stripped_envelope_is_not_a_plan() {
    for maxima in [false, true] {
        let (plan, decl) = notes(maxima);
        let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
        let (block, body) = split(&bytes);
        assert_eq!(
            Plan::decode(body),
            Err(PlanError::UnknownEnum {
                table: "regions",
                field: "kind",
                value: 255,
            })
        );
        let unguarded = envelope(block, &plan.encode());
        assert_eq!(Plan::decode(&plan.encode()), Ok(plan));
        assert_eq!(
            CollectionPlan::decode(&unguarded, Admission::Open),
            Err(named(Refusal::BodyGuard))
        );
    }
}

#[test]
fn a_reader_without_the_port_names_the_collection() {
    let (_, decl) = notes(false);
    let block = declaration_block(&[decl]);
    let bytes = envelope(&block, b"invalid v6");
    let declaration_end = 16 + block.len();
    for payload in [&bytes[..declaration_end], &bytes] {
        assert_eq!(
            CollectionPlan::decode(payload, Admission::NoPort),
            Err(named(Refusal::NoPort))
        );
    }
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_err());
}

#[test]
fn in_place_consumers_refuse_the_collection_by_name() {
    let (plan, decl) = notes(false);
    let block = declaration_block(std::slice::from_ref(&decl));
    let bytes = envelope(&block, b"invalid v6");
    let declaration_end = 16 + block.len();
    assert_eq!(
        CollectionPlan::decode(&bytes[..declaration_end], Admission::InPlace),
        Err(named(Refusal::ReplaceWhole))
    );
    let bytes = CollectionPlan::encode(&plan, &[decl]).unwrap();
    assert_eq!(
        CollectionPlan::decode(&bytes, Admission::InPlace),
        Err(named(Refusal::ReplaceWhole))
    );
    assert_eq!(
        named(Refusal::ReplaceWhole).to_string(),
        "collection \"notes\": replace the whole collection plan"
    );
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_ok());
}

#[test]
fn malformed_envelopes_are_refused_before_the_body() {
    let (plan, decl) = notes(false);
    let block = declaration_block(std::slice::from_ref(&decl));
    let bytes = envelope(&block, b"invalid v6");
    for at in 0..block.len() {
        // Short input and dishonest block lengths exercise different read boundaries.
        for input in [&bytes[..16 + at], &envelope(&block[..at], b"invalid v6")] {
            let error = CollectionPlan::decode(input, Admission::Open).unwrap_err();
            assert!(
                matches!(
                    error,
                    Error::Format(PlanError::Truncated { .. } | PlanError::BadCount(_))
                        | Error::Collection {
                            reason: Refusal::Declaration(
                                PlanError::Truncated { .. } | PlanError::BadCount(_)
                            ),
                            ..
                        }
                ),
                "at {at}: {error:?}"
            );
        }
    }

    let mut wrong_digest = bytes.clone();
    wrong_digest[4] ^= 1;
    assert_eq!(
        CollectionPlan::decode(&wrong_digest, Admission::Open),
        Err(Error::Format(PlanError::FormatDigestMismatch {
            expected: DIGEST,
            actual: DIGEST ^ 1
        }))
    );
    let len_at = 16 + block.len();
    let mut wrong_length = bytes.clone();
    wrong_length[len_at..len_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        CollectionPlan::decode(&wrong_length, Admission::Open),
        Err(Error::Format(PlanError::Truncated {
            needed: u32::MAX as usize,
            available: b"invalid v6".len()
        }))
    );
    let mut trailing = bytes;
    trailing.push(0);
    assert_eq!(
        CollectionPlan::decode(&trailing, Admission::Open),
        Err(Error::Format(PlanError::TrailingBytes(1)))
    );

    type RefusalCase = (Refusal, fn(&mut Declaration));
    let cases: &[RefusalCase] = &[
        (Refusal::Authority, |d| d.authority = 1),
        (Refusal::Order, |d| d.order.push(KEY_ASCENDING)),
        (Refusal::Order, |d| d.order = vec![1]),
        (Refusal::Pitch, |d| d.pitch = f64::NAN),
        (Refusal::Pitch, |d| d.pitch = f64::INFINITY),
        (Refusal::Pitch, |d| d.pitch = 0.0),
        (Refusal::Pitch, |d| d.pitch = -1.0),
        (Refusal::Shape, |d| d.shape = TypesId(u32::MAX)),
        (Refusal::Shape, |d| d.shape = TypesId(0)),
        (Refusal::Key, |d| d.key = FieldsId(u32::MAX)),
        (Refusal::Key, |d| d.key.0 += 2),
        (Refusal::Region, |d| d.region = RegionsId(u32::MAX)),
        (Refusal::Region, |d| d.region = RegionsId(0)),
        (Refusal::Region, |d| d.region = RegionsId(2)),
        (Refusal::Action, |d| d.sites[0].action = ActionsId(u32::MAX)),
        (Refusal::Statement, |d| {
            d.sites[0].statement_offset = u32::MAX
        }),
        (Refusal::Argument, |d| d.sites[0].argument.len = u32::MAX),
        (Refusal::ResultSlot, |d| {
            d.sites[0].result = Some(SlotsId(u32::MAX - 1))
        }),
    ];
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, guarded) = split(&encoded);
    // An invalid ordinary tail must never hide a declaration-field refusal.
    let mut broken_body = guarded.to_vec();
    broken_body.pop();
    let valid_block = declaration_block(std::slice::from_ref(&decl));
    assert_ne!(
        CollectionPlan::decode(&envelope(&valid_block, &broken_body), Admission::Open),
        CollectionPlan::decode(&encoded, Admission::Open)
    );
    for (reason, mutate) in cases {
        let mut bad = decl.clone();
        mutate(&mut bad);
        let expected = Err(named(reason.clone()));
        assert_eq!(
            CollectionPlan::encode(&plan, std::slice::from_ref(&bad)),
            expected
        );
        let bad_block = declaration_block(&[bad]);
        assert_eq!(
            CollectionPlan::decode(&envelope(&bad_block, &broken_body), Admission::Open),
            Err(named(reason.clone()))
        );
        if matches!(reason, Refusal::Authority | Refusal::Order | Refusal::Pitch) {
            assert_eq!(
                CollectionPlan::decode(&envelope(&bad_block, b"invalid v6"), Admission::NoPort),
                Err(named(reason.clone()))
            );
        }
    }

    let two = [decl.clone(), decl];
    assert_eq!(
        CollectionPlan::encode(&plan, &two),
        Err(named(Refusal::Count))
    );
    assert_eq!(
        CollectionPlan::decode(
            &envelope(&declaration_block(&two), b"invalid v6"),
            Admission::Open
        ),
        Err(named(Refusal::Count))
    );
}

#[test]
fn site_count_is_independent_of_the_turn_limit() {
    let (mut plan, mut decl) = notes(false);
    for mut site in decl.sites.clone().into_iter().cycle().take(6) {
        let action = plan.action(site.action).clone();
        site.action = ActionsId(plan.actions.len() as u32);
        plan.actions.push(action);
        decl.sites.push(site);
    }
    assert_eq!(decl.sites.len(), 9);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    assert_eq!(
        CollectionPlan::decode(&bytes, Admission::Open)
            .unwrap()
            .declaration(),
        &decl
    );
}

#[path = "support/collection_symbols.rs"]
mod collection_symbols;

#[test]
#[ignore = "link check requires an unstripped test binary"]
fn selected_collection_symbols_are_detected_by_the_link_check() {
    assert!(collection_symbols::has_collection_code());
}

/// Push a record type of string fields named `fields`.
fn push_record(plan: &mut Plan, name: &str, fields: &[&str]) -> TypesId {
    let string = type_id(plan, TypeKind::String);
    let start = plan.fields.len() as u32;
    for field in fields {
        plan.strings.push(*field);
        let name = StrId(plan.strings.len() as u32 - 1);
        plan.fields.push(FieldsRow { name, ty: string });
    }
    plan.strings.push(name);
    plan.types.push(TypesRow {
        kind: TypeKind::Record,
        elem: None,
        fields: FieldsRange {
            start,
            len: fields.len() as u32,
        },
        name: StrId(plan.strings.len() as u32 - 1),
    });
    if !plan.list_maxima.is_empty() {
        plan.list_maxima.push(ListMaximaRow { maximum: 0 });
    }
    TypesId(plan.types.len() as u32 - 1)
}

/// Point the declaration at a row of string fields `row` keyed by its field
/// `key`, and make the save site a set whose argument builds a record of
/// `draft`'s fields (the row itself when `None`), one string per field.
fn set_in(
    row: &'static [&'static str],
    key: u32,
    draft: Option<&'static [&'static str]>,
) -> impl Fn(&mut Plan, &mut Declaration) {
    move |plan, decl| {
        let shape = push_record(plan, "Row", row);
        let (ty, count) = match draft {
            Some(fields) => (push_record(plan, "#collection-set", fields), fields.len()),
            None => (shape, row.len()),
        };
        decl.shape = shape;
        decl.entities = vec![String::new(); row.len()];
        decl.key = FieldsId(plan.type_(shape).fields.start + key);
        if key != 0 {
            // The window's repeat keys each row by the declared key's field.
            let mut asm = Asm::new();
            asm.load_item(0).field(key as u16);
            plan.regions[decl.region.0 as usize].key = append_code(plan, asm);
        }
        let mut asm = Asm::new();
        for _ in 0..count {
            asm.str(StrId(0));
        }
        asm.record(ty);
        decl.sites[1].operation = Operation::Set;
        decl.sites[1].argument = append_code(plan, asm);
    }
}

/// Point the declaration at a row `(id, title, body)` and make the save site a
/// set whose argument builds a record of `fields`, by name.
fn set_of(fields: &'static [&'static str]) -> impl Fn(&mut Plan, &mut Declaration) {
    set_in(&["id", "title", "body"], 0, Some(fields))
}

/// The numbers a decoded envelope gives the save site.
fn opened_numbers(plan: &Plan, decl: &Declaration) -> Option<Vec<u32>> {
    let bytes = CollectionPlan::encode(plan, std::slice::from_ref(decl)).unwrap();
    let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    opened.set_fields(&opened.declaration().sites[1])
}

#[test]
fn a_set_that_builds_the_row_itself_changes_every_field_after_a_leading_key() {
    for (plan, decl, encoded, opened) in outcomes(&set_in(&["id", "title", "body"], 0, None)) {
        assert_eq!((encoded, opened), (None, None));
        assert_eq!(opened_numbers(&plan, &decl), Some(vec![1, 2]));
    }
    // Places are identity: a row draft's first field is the key, however the
    // row's fields are named. Here it would be `"decoy"` beside the key `"actual-key"`.
    assert_refused(Refusal::SetFields, set_in(&["id", "id", "title"], 1, None));
}

#[test]
fn a_set_draft_of_another_type_needs_names_that_identify_one_row_field() {
    assert_refused(
        Refusal::SetFields,
        set_in(&["id", "title", "title"], 0, Some(&["id", "title"])),
    );
    assert_refused(
        Refusal::SetFields,
        set_in(&["id", "id", "title"], 1, Some(&["id", "id", "title"])),
    );
}

#[test]
fn a_set_site_names_fields_of_the_row_after_its_key() {
    for (fields, numbers) in [
        (&["id", "body"][..], vec![2]),
        (&["id", "title", "body"][..], vec![1, 2]),
    ] {
        for (plan, decl, encoded, opened) in outcomes(&set_of(fields)) {
            assert_eq!((encoded, opened), (None, None), "{fields:?}");
            let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
            let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
            let site = &opened.declaration().sites[1];
            assert_eq!(opened.set_fields(site), Some(numbers.clone()));
            assert_eq!(opened.set_fields(&opened.declaration().sites[0]), None);
        }
    }
}

#[test]
fn a_set_site_whose_argument_lies_outside_the_plan_has_no_fields() {
    let (mut plan, mut decl) = notes(false);
    set_of(&["id", "title", "body"])(&mut plan, &mut decl);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    let pool = opened.plan().code_len() as u32;
    let mut site = opened.declaration().sites[1].clone();
    for argument in [
        Code {
            offset: pool,
            len: 4,
        },
        Code {
            offset: pool - 1,
            len: 2,
        },
        Code {
            offset: u32::MAX,
            len: u32::MAX,
        },
    ] {
        site.argument = argument;
        assert_eq!(opened.set_fields(&site), None, "{argument:?}");
    }
}

const SET_CASES: [(&str, &[&str]); 7] = [
    ("the key's field", &["id", "id"]),
    ("an unknown number", &["id", "note"]),
    ("a repeated number", &["id", "title", "title"]),
    ("descending numbers", &["id", "body", "title"]),
    ("no number", &["id"]),
    ("the key after a field", &["title", "id"]),
    ("no key", &["title"]),
];

/// The cases an admission does not refuse as `SetFields`, by typed encode and by Open.
fn admitted_set_cases(
    admission: impl Fn(&Plan, &Declaration, Option<Error>) -> Option<Error>,
) -> Vec<&'static str> {
    SET_CASES
        .iter()
        .filter(|(_, fields)| {
            outcomes(&set_of(fields))
                .into_iter()
                .any(|(plan, decl, encoded, opened)| {
                    [encoded, opened].into_iter().any(|error| {
                        admission(&plan, &decl, error) != Some(named(Refusal::SetFields))
                    })
                })
        })
        .map(|(case, _)| *case)
        .collect()
}

#[test]
fn a_set_site_is_refused_at_decode_unless_its_numbers_are_fields_ascending_after_the_key() {
    assert_eq!(admitted_set_cases(|_, _, error| error), Vec::<&str>::new());
}

#[test]
fn seeded_admission_of_a_set_with_no_number_is_found() {
    // The seed admits a set whose draft holds the key alone.
    let seeded = |plan: &Plan, decl: &Declaration, error: Option<Error>| {
        let code = plan.code(decl.sites[1].argument);
        let draft = u32::from_le_bytes(code[code.len() - 5..code.len() - 1].try_into().unwrap());
        let key_alone = plan.type_(TypesId(draft)).fields.len == 1
            && plan.str(
                plan.field(plan.type_(TypesId(draft)).fields.iter().next().unwrap())
                    .name,
            ) == "id";
        if key_alone {
            None
        } else {
            error
        }
    };
    assert_eq!(admitted_set_cases(seeded), ["no number"]);
}

#[test]
fn a_set_argument_that_is_a_scalar_is_refused_as_a_set() {
    assert_refused(Refusal::SetFields, |plan, decl| {
        set_of(&["id", "title"])(plan, decl);
        let mut asm = Asm::new();
        asm.str(StrId(0));
        decl.sites[1].argument = append_code(plan, asm);
    });
}

#[test]
fn a_set_argument_must_build_its_draft_last() {
    // The draft is built, then a field of it is returned.
    assert_refused(Refusal::SetFields, |plan, decl| {
        set_of(&["id", "title"])(plan, decl);
        let draft = plan.types.len() as u32 - 1;
        let mut asm = Asm::new();
        asm.str(StrId(0))
            .str(StrId(0))
            .record(TypesId(draft))
            .field(0);
        decl.sites[1].argument = append_code(plan, asm);
    });
    // A branch passes the draft to the final `Return`.
    assert_refused(Refusal::SetFields, |plan, decl| {
        set_of(&["id", "title"])(plan, decl);
        let draft = plan.types.len() as u32 - 1;
        let mut asm = Asm::new();
        let end = asm.label();
        asm.str(StrId(0))
            .str(StrId(0))
            .bool(true)
            .jump_if_false(end)
            .record(TypesId(draft));
        asm.place(end);
        decl.sites[1].argument = append_code(plan, asm);
    });
}

/// The most fields the store's catalog holds, which is more than a row holds
/// (`ROW_FIELDS`, what a `Field` instruction addresses). The store writes the catalog in one batch with the new head (`store/collection/src/
/// origin.rs`, `open`): a batch holds 4,194,304 bytes (`MAX_BATCH_BYTES`,
/// `store/api/src/lib.rs`), each entry charged a 6-byte header with its key and value
/// (`ENTRY_HEADER_BYTES`, `Batch::new`). The catalog's key is 3 bytes, the head's key 7
/// and its value 8 (`store/collection/src/origin/records.rs`). The catalog's value is 30
/// bytes, the app id and the collection name (each at least one byte) and 6 bytes a field
/// (a u32 number, a scalar byte, a nullable byte; `records::catalog`). So
/// 6 + 3 + 32 + 6n + 6 + 7 + 8 <= 4,194,304, and n <= 699,040.
const MOST_CATALOG_FIELDS: usize = 699_040;

/// A declaration of `count` fields, encoded.
fn row_of(count: usize) -> Result<Vec<u8>, Error> {
    let (mut plan, mut decl) = notes(false);
    let names: Vec<String> = (0..count).map(|n| format!("f{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shape = push_record(&mut plan, "Row", &names);
    decl.shape = shape;
    decl.key = FieldsId(plan.type_(shape).fields.start);
    decl.entities = vec![String::new(); count];
    CollectionPlan::encode(&plan, std::slice::from_ref(&decl))
}

#[test]
fn a_row_holds_what_a_field_read_addresses_and_one_more_is_refused() {
    assert!(ROW_FIELDS < MOST_CATALOG_FIELDS);
    assert_eq!(
        ROW_FIELDS - 1,
        usize::from(u16::MAX),
        "the last index a `Field` holds"
    );
    let refused = row_of(ROW_FIELDS + 1).unwrap_err();
    assert!(format!("{refused:?}").contains("TooLarge"), "{refused:?}");
}

#[test]
fn a_row_of_the_most_fields_a_row_holds_encodes() {
    for count in [256, ROW_FIELDS] {
        let (mut plan, mut decl) = notes(false);
        let names: Vec<String> = (0..count).map(|n| format!("f{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let shape = push_record(&mut plan, "Row", &names);
        decl.shape = shape;
        decl.key = FieldsId(plan.type_(shape).fields.start);
        decl.entities = vec![String::new(); count];
        let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
        let bytes = bytes.unwrap_or_else(|e| panic!("{count} fields: {e:?}"));
        let decoded = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
        assert_eq!(decoded.declaration(), &decl, "{count} fields");
    }
}

/// The notes plan with `sites` set sites on a row `(id, title, body)`, each in its own
/// action, whose arguments each build the row itself from 255 strings: one argument all
/// share, or one each. Each argument is 256 instructions and its unit's `Return`.
fn sharing(sites: usize, shared: bool) -> CollectionPlan {
    let (mut plan, mut decl) = notes(false);
    let row: &'static [&'static str] = &["id", "title", "body"];
    set_in(row, 0, None)(&mut plan, &mut decl);
    let set = decl.sites[1].clone();
    decl.sites.retain(|site| site.operation != Operation::Set);
    let argument = |plan: &mut Plan| {
        let mut asm = Asm::new();
        for _ in 0..255 {
            asm.str(StrId(0));
        }
        asm.record(decl.shape);
        append_code(plan, asm)
    };
    let shared_argument = argument(&mut plan);
    for _ in 0..sites {
        let action = plan.action(set.action).clone();
        let mut site = set.clone();
        site.action = ActionsId(plan.actions.len() as u32);
        plan.actions.push(action);
        site.argument = match shared {
            true => shared_argument,
            false => argument(&mut plan),
        };
        decl.sites.push(site);
    }
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    CollectionPlan::decode(&bytes, Admission::Open).unwrap()
}

/// The law of admission's pass over the arguments: it reads at most three times the code
/// pool's instructions, one byte or more each, whatever the sharing: the pool once, each
/// argument's framing check once more, and each set's argument once more however many
/// sites share it.
fn within_instruction_bound(visits: u32, plan: &CollectionPlan) -> bool {
    visits as usize <= 3 * plan.plan().code_len()
}

/// Each case: its name, its sites and whether they share one argument.
const CASES: [(&str, usize, bool); 4] = [
    ("32 sharing", 32, true),
    ("64 sharing", 64, true),
    ("256 sharing", 256, true),
    ("256 distinct", 256, false),
];

#[test]
fn admission_reads_a_shared_set_argument_once() {
    for (name, sites, shared) in CASES {
        let plan = sharing(sites, shared);
        let started = std::time::Instant::now();
        let visits = plan.argument_instruction_visits();
        let pool = plan.plan().code_len();
        println!(
            "{name}: {visits} instruction visits, pool {pool} B, {:?}",
            started.elapsed()
        );
        assert!(within_instruction_bound(visits, &plan), "{name}: {visits}");
        assert_eq!(plan.argument_site_visits() as usize, 3 * (sites + 2));
    }
}

/// The seed: admission that checks each set site's argument, as it did, read through the
/// same counted walk: the pool once, and each set site's argument once.
#[test]
fn a_set_check_for_each_site_that_shares_its_argument_exceeds_the_bound() {
    for (name, sites, shared) in CASES {
        let plan = sharing(sites, shared);
        let unshared = plan.argument_instruction_visits();
        let set_sites = plan.declaration().sites.iter();
        let set_sites = set_sites.filter(|site| site.operation == Operation::Set);
        let per_site: u32 = set_sites
            .map(|site| plan.set_check_instruction_visits(site))
            .sum();
        let pool_walk = unshared - unique_set_visits(&plan);
        let seeded = pool_walk + per_site;
        println!("{name}: seeded {seeded} instruction visits");
        assert_eq!(within_instruction_bound(seeded, &plan), !shared, "{name}");
    }
}

/// The instructions the set checks of `plan`'s distinct set arguments read.
fn unique_set_visits(plan: &CollectionPlan) -> u32 {
    let mut seen = std::collections::HashSet::new();
    let sites = plan.declaration().sites.iter();
    sites
        .filter(|site| site.operation == Operation::Set && seen.insert(site.argument.offset))
        .map(|site| plan.set_check_instruction_visits(site))
        .sum()
}

#[test]
fn an_entity_name_the_reader_refuses_is_refused_by_validate() {
    let (plan, mut decl) = notes(false);
    decl.entities[1] = "e".repeat(exact_plan::bytes::MAX_COUNT + 1);
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
    assert_eq!(encoded.err(), Some(named(Refusal::TooLarge)));
}

#[test]
fn an_entity_count_the_bytes_left_cannot_hold_is_refused_before_a_name_is_read() {
    let (plan, decl) = notes(false);
    let control = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let (_, body) = split(&control);
    let mut block = declaration_block(std::slice::from_ref(&decl));
    // The block ends with the entities: a u32 count, then a u32 length a name.
    let at = block.len() - 4 - 4 * decl.entities.len();
    // More entries than four-byte entries fit, fewer than one-byte ones.
    let count = (block.len() - at - 4) / 4 + 1;
    assert!(count <= block.len() - at - 4);
    block[at..at + 4].copy_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
    let refused = CollectionPlan::decode(&envelope(&block, body), Admission::Open);
    let count = u32::try_from(count).unwrap();
    let count = Refusal::Declaration(PlanError::BadCount(count));
    assert_eq!(refused.err(), Some(named(count)));
}

/// A set argument of one-byte instructions (4,096 `Unit`, `Pop` pairs before the row)
/// reads near three visits a byte: past twice the pool, within the law's three.
#[test]
fn a_set_argument_of_one_byte_instructions_reads_near_three_visits_a_byte() {
    let (mut plan, mut decl) = notes(false);
    let row: &'static [&'static str] = &["id", "title", "body"];
    set_in(row, 0, None)(&mut plan, &mut decl);
    let mut asm = Asm::new();
    for _ in 0..4096 {
        asm.simple(Opcode::Unit).simple(Opcode::Pop);
    }
    for _ in 0..255 {
        asm.str(StrId(0));
    }
    asm.record(decl.shape);
    let set = decl
        .sites
        .iter()
        .position(|s| s.operation == Operation::Set);
    decl.sites[set.unwrap()].argument = append_code(&mut plan, asm);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    let opened = CollectionPlan::decode(&bytes, Admission::Open).unwrap();
    let visits = opened.argument_instruction_visits();
    let pool = opened.plan().code_len();
    println!("{visits} instruction visits, pool {pool} B");
    assert!(visits as usize > 2 * pool, "{visits} visits, pool {pool} B");
    assert!(within_instruction_bound(visits, &opened));
}

/// A served declaration's envelope: its source after the declaration's fields, under the
/// served digest, read back equal; the origin envelope of the same plan keeps the origin
/// digest.
fn served_round_trips(bytes: &[u8], expected: &Declaration) -> Result<(), String> {
    if bytes[4..12] != SERVED_DIGEST.to_le_bytes() {
        return Err("not under the served digest".into());
    }
    let opened = CollectionPlan::decode(bytes, Admission::Open).map_err(|e| e.to_string())?;
    (opened.declaration() == expected)
        .then_some(())
        .ok_or_else(|| format!("{:?}", opened.declaration()))
}

#[test]
fn a_served_declaration_round_trips_under_its_own_digest() {
    let (plan, decl) = notes_with(false, true);
    let bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    assert_eq!(served_round_trips(&bytes, &decl), Ok(()));
    let (plan, origin) = notes(false);
    let origin = CollectionPlan::encode(&plan, &[origin]).unwrap();
    assert_eq!(origin[4..12], DIGEST.to_le_bytes());
    // The other admissions refuse it as they refuse an origin envelope.
    for (admission, reason) in [
        (Admission::NoPort, Refusal::NoPort),
        (Admission::InPlace, Refusal::ReplaceWhole),
    ] {
        assert_eq!(
            CollectionPlan::decode(&bytes, admission),
            Err(named(reason))
        );
    }
}

#[path = "collection/paged.rs"]
mod paged;
#[path = "collection/projected_order.rs"]
mod projected_order;

#[test]
fn a_served_declaration_names_its_source_and_has_no_writes() {
    let (plan, decl) = notes_with(false, true);
    let encode = |decl: &Declaration| CollectionPlan::encode(&plan, std::slice::from_ref(decl));
    let mut written = notes(false).1;
    written.authority = SERVED;
    written.served = decl.served.clone();
    assert_eq!(encode(&written), Err(named(Refusal::Authority)));
    let mut sourceless = decl.clone();
    sourceless.served = None;
    assert_eq!(encode(&sourceless), Err(named(Refusal::Authority)));
    let mut origin_with_source = decl.clone();
    origin_with_source.authority = ORIGIN;
    assert_eq!(encode(&origin_with_source), Err(named(Refusal::Authority)));
    let mut missing = decl.clone();
    missing.served = Some(simple_served(FetchesId(2)));
    assert_eq!(encode(&missing), Err(named(Refusal::Source)));
}

/// A served declaration's source answers a list of the collection's rows: one that
/// answers anything else is refused, at encode and at decode.
#[test]
fn a_served_source_of_another_type_is_refused() {
    let (plan, decl) = notes_with(false, true);
    let mut other = decl.clone();
    other.served = Some(simple_served(FetchesId(1)));
    let encode = |decl: &Declaration| CollectionPlan::encode(&plan, std::slice::from_ref(decl));
    assert_eq!(encode(&other).map(|_| ()), Err(named(Refusal::Source)));
    // The valid envelope's guarded body, beside a block naming the other source.
    let valid = encode(&decl).unwrap();
    let mut r = Reader::new(&valid);
    r.bytes(12).unwrap();
    let len = r.u32().unwrap() as usize;
    r.bytes(len).unwrap();
    let len = r.u32().unwrap() as usize;
    let body = r.bytes(len).unwrap();
    let block = declaration_block(std::slice::from_ref(&other));
    let mut bytes = envelope(&block, body);
    bytes[4..12].copy_from_slice(&SERVED_DIGEST.to_le_bytes());
    let decoded = CollectionPlan::decode(&bytes, Admission::Open).map(|_| ());
    assert_eq!(decoded, Err(named(Refusal::Source)));
}

/// A served key may be a number; an origin key may not.
#[test]
fn a_number_key_is_admitted_for_a_served_declaration_only() {
    for served in [false, true] {
        let (mut plan, decl) = notes_with(false, served);
        let number = type_id(&plan, TypeKind::Number);
        plan.fields[decl.key.0 as usize].ty = number;
        let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
        match served {
            true => assert!(encoded.is_ok(), "{encoded:?}"),
            false => assert_eq!(encoded, Err(named(Refusal::Key))),
        }
    }
}

/// Seeds: the served part written under the origin digest, and an origin block under the
/// served digest. Each is refused, and the round trip's check refuses both.
#[test]
fn seeded_served_part_under_the_wrong_digest_fails_the_check() {
    let (plan, decl) = notes_with(false, true);
    let mut bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&decl)).unwrap();
    bytes[4..12].copy_from_slice(&DIGEST.to_le_bytes());
    assert!(served_round_trips(&bytes, &decl).is_err());
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_err());
    let (plan, origin) = notes(false);
    let mut bytes = CollectionPlan::encode(&plan, std::slice::from_ref(&origin)).unwrap();
    bytes[4..12].copy_from_slice(&SERVED_DIGEST.to_le_bytes());
    assert!(served_round_trips(&bytes, &origin).is_err());
    assert!(CollectionPlan::decode(&bytes, Admission::Open).is_err());
}

/// A collection row's field is a string, number or bool, or in a served row an option of
/// one, by the one rule the engine opens rows by (`collection::row_field`, which
/// `Declaration::validate` applies at encode and at Open): a served row with a `string[]`
/// field and an origin row with an option field are refused, and a served row with an
/// option field is admitted.
#[test]
fn a_row_field_the_engine_cannot_hold_is_refused() {
    let list_field = |plan: &mut Plan, decl: &Declaration| {
        let string = type_id(plan, TypeKind::String);
        plan.types.push(TypesRow {
            kind: TypeKind::List,
            elem: Some(string),
            fields: Default::default(),
            name: plan.types[string.0 as usize].name,
        });
        if !plan.list_maxima.is_empty() {
            plan.list_maxima
                .resize(plan.types.len(), exact_plan::ListMaximaRow { maximum: 0 });
        }
        let title = plan.types[decl.shape.0 as usize].fields.start + 1;
        plan.fields[title as usize].ty = TypesId(plan.types.len() as u32 - 1);
    };
    let option_field = |plan: &mut Plan, decl: &Declaration| {
        let string = type_id(plan, TypeKind::String);
        plan.types.push(TypesRow {
            kind: TypeKind::Option,
            elem: Some(string),
            fields: Default::default(),
            name: plan.types[string.0 as usize].name,
        });
        if !plan.list_maxima.is_empty() {
            plan.list_maxima
                .resize(plan.types.len(), exact_plan::ListMaximaRow { maximum: 0 });
        }
        let title = plan.types[decl.shape.0 as usize].fields.start + 1;
        plan.fields[title as usize].ty = TypesId(plan.types.len() as u32 - 1);
    };
    let (mut plan, decl) = notes_with(false, true);
    list_field(&mut plan, &decl);
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
    assert_eq!(encoded.map(|_| ()), Err(named(Refusal::Shape)));
    let (mut plan, decl) = notes_with(false, false);
    option_field(&mut plan, &decl);
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
    assert_eq!(encoded.map(|_| ()), Err(named(Refusal::Shape)));
    let (mut plan, decl) = notes_with(false, true);
    option_field(&mut plan, &decl);
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
    assert!(encoded.is_ok(), "{encoded:?}");
}

/// A served source's name names one request: with a second fetch row of that name (another
/// URL), the bound row and a lookup by name could differ, so the envelope is refused.
#[test]
fn a_served_source_named_by_two_requests_is_refused() {
    let (mut plan, decl) = notes_with(false, true);
    let at = decl.served.as_ref().unwrap().source.0 as usize;
    let second = plan.fetches[at].clone();
    plan.fetches.push(second);
    let encoded = CollectionPlan::encode(&plan, std::slice::from_ref(&decl));
    assert_eq!(encoded.map(|_| ()), Err(named(Refusal::Source)));
}
