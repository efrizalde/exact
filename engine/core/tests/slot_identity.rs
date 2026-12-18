#[path = "support/interim_plan.rs"]
mod interim_plan;
use exact_core::CoreSession;
use interim_plan::INTERIM_TEXT_PLAN;

#[test]
fn interim_text_plan_through_publication() {
    let mut session = CoreSession::new(1);
    session.boot_plan(INTERIM_TEXT_PLAN).unwrap();
    let revision = session.take_revision().unwrap();
    let records: Vec<_> = revision.delta.records().collect();
    assert!(
        matches!(&records[..], [(exact_core::scene_delta::NodeEdit::Created(node), Some(splice))] if node.text == "Hello world" && splice.index == 0)
    );
    assert!(session.take_revision().is_none());
    session.acknowledge(revision.epoch).unwrap();
    assert!(session.take_revision().is_none());
}

use exact_core::{
    door::{
        CapabilityClass::{self, *},
        CapabilityRecord, Completion, DoorVerdict, OwnerKind, ScopeId, SessionLifecycle,
    },
    scene_delta::{NodeEdit, ReaderProjection},
    slot::{PagedColumn, SlotId, PAGE_SIZE, SLOT_LIMIT},
    vm::{arithmetic_opcode_table, text_opcode_table, PlanLoader, VmBudget},
    CoreFault, CoreVerdict, RefusalCause,
};

fn refused(fault: CoreFault) -> CoreVerdict {
    CoreVerdict::Refused(RefusalCause::Fault(fault))
}
fn ticket(session: &mut CoreSession, class: CapabilityClass) -> CapabilityRecord {
    let scope = session.door().ui_scope();
    session.door().issue(scope, class).unwrap()
}
fn reply(cap: CapabilityRecord) -> Completion {
    Completion {
        class: cap.class,
        seq: cap.expected_seq,
    }
}
fn ack(session: &mut CoreSession) {
    let revision = session.take_revision().unwrap();
    session.acknowledge(revision.epoch).unwrap();
}
fn image(reader: &ReaderProjection) -> Vec<(SlotId, String)> {
    (0..reader.len())
        .map(|i| {
            let node = reader.node_at(i).unwrap();
            (node.id, node.text.try_string().unwrap())
        })
        .collect()
}
fn create(session: &mut CoreSession, text: &str) -> SlotId {
    session.turn(|t| t.create_text(text)).unwrap()
}

#[test]
fn pages_preserve_addresses_and_require_membership_and_generation() {
    let mut column = PagedColumn::default();
    let id = |slot| SlotId {
        slot,
        generation: 8,
    };
    let slots = [0, 1, 2, PAGE_SIZE as u32, SLOT_LIMIT - 1];
    for slot in slots {
        column.insert(id(slot), slot).unwrap();
    }
    let address = column.get(id(2)).unwrap() as *const _;
    assert_eq!(column.remove(id(1)), Some(1));
    assert_eq!(column.get(id(2)).unwrap() as *const _, address);
    assert_eq!(column.get(id(1)), None);
    assert_eq!(column.get(id(u32::MAX)), None);
    assert_eq!(
        column.insert(id(SLOT_LIMIT), 5),
        Err(CoreFault::AllocationRefused)
    );
    let stale = SlotId {
        generation: 7,
        ..id(2)
    };
    assert_eq!(column.get(stale), None);
    assert_eq!(column.remove(stale), None);
    assert_eq!(column.insert(stale, 9), Err(CoreFault::StaleSlot));
    assert_eq!(column.get(id(2)), Some(&2));
}

#[test]
fn quarantine_requires_the_removal_ack_and_elided_pairs_recycle() {
    let mut s = CoreSession::new(2);
    let a = create(&mut s, "a");
    let prefix = s.take_revision().unwrap();
    s.turn(|t| t.remove(a)).unwrap();
    let b = create(&mut s, "b");
    assert_ne!(a.slot, b.slot);
    s.acknowledge(prefix.epoch).unwrap();
    let c = create(&mut s, "c");
    assert_ne!(a.slot, c.slot);
    let removal = s.take_revision().unwrap();
    // b is now in the frozen prefix, with its removal in a later segment.
    s.turn(|t| t.remove(b)).unwrap();
    assert_eq!(s.acknowledge(removal.epoch + 1), Err(CoreFault::StaleBase));
    s.acknowledge(removal.epoch).unwrap();
    let reused = create(&mut s, "reused a");
    assert_eq!(
        reused,
        SlotId {
            slot: a.slot,
            generation: a.generation + 1
        }
    );
    let other = create(&mut s, "other");
    assert_ne!(other.slot, b.slot);
    ack(&mut s);
    assert_eq!(
        create(&mut s, "reused b"),
        SlotId {
            slot: b.slot,
            generation: b.generation + 1
        }
    );

    let mut s = CoreSession::new(3);
    for generation in 0..100 {
        let id = create(&mut s, "temporary");
        assert_eq!(
            id,
            SlotId {
                slot: 0,
                generation
            }
        );
        s.turn(|t| t.remove(id)).unwrap();
        assert!(s.take_revision().is_none());
    }
}

#[test]
fn mount_generations_follow_commits_while_storage_waits_for_the_host() {
    let mut session = CoreSession::new(4);
    let first = create(&mut session, "first");
    ack(&mut session);
    let held = session.reader();
    session.turn(|turn| turn.remove(first)).unwrap();
    let failure = session.turn(|turn| {
        turn.create_text("abandoned")?;
        Err::<(), _>(CoreFault::InvalidPlan)
    });
    assert_eq!(failure, Err(refused(CoreFault::InvalidPlan)));
    let second = create(&mut session, "second");
    assert_ne!(first.slot, second.slot);
    assert_eq!(held.get(first).unwrap().mount_generation, 1);
    assert_eq!(session.reader().get(second).unwrap().mount_generation, 2);
}

#[test]
fn held_reader_survives_edit_removal_and_prepared_refusal() {
    let mut s = CoreSession::new(4);
    let a = create(&mut s, "old a");
    let b = create(&mut s, "old b");
    let held = s.reader();
    let original = image(&held);
    ack(&mut s);
    s.turn(|t| {
        t.set_text(a, "new")?;
        assert_eq!(t.read(a).unwrap().text, "old a");
        Ok(())
    })
    .unwrap();
    assert_eq!(image(&held), original);
    s.turn(|t| t.remove(b)).unwrap();
    assert_eq!(image(&held), original);
    s.limits().committed_effects = 0;
    #[cfg(debug_assertions)]
    let before = s.counters();
    let failed = s.turn(|t| {
        t.remove(a)?;
        t.create_text("new c")?;
        t.propose_effect(99)
    });
    assert_eq!(failed, Err(refused(CoreFault::AllocationRefused)));
    #[cfg(debug_assertions)]
    assert!(s.counters().pages_prepared > before.pages_prepared);
    assert_eq!(image(&held), original);
    assert_eq!(image(&s.reader()), vec![(a, "new".into())]);
    assert!(s.effects().is_empty());
}

#[test]
fn seeded_refused_turn_restores_all_three_owners_and_spends_once() {
    fn setup() -> (CoreSession, SlotId, SlotId) {
        let mut s = CoreSession::new(5);
        let (a, b) = s
            .turn(|t| Ok((t.create_text("a")?, t.create_text("b")?)))
            .unwrap();
        ack(&mut s);
        s.turn(|t| {
            t.set_text(a, "prior")?;
            t.remove(b)?;
            t.propose_effect(11)
        })
        .unwrap();
        (s, a, b)
    }
    let (mut control, _, _) = setup();
    let expected = control.take_revision().unwrap().delta.encode().unwrap();
    let (mut s, a, b) = setup();
    let cap = ticket(&mut s, Subscription);
    let cell = s.door().status_cell(cap).unwrap();
    let mut leaked = None;
    s.limits().committed_effects = 1;
    let (rev, stamp) = s.clocks();
    let fail = s.deliver(cap, reply(cap), |t| {
        leaked = Some(t.create_text("speculative")?);
        t.remove(a)?;
        t.propose_effect(22)
    });
    assert_eq!(fail, Err(refused(CoreFault::AllocationRefused)));
    assert!(s.clocks().0 > rev && s.clocks().1 > stamp);
    assert_eq!(s.effects(), &[11]);
    let first = s.status().unwrap();
    assert_eq!(cell.refusal(), first.refusal);
    assert_eq!(first.completion, Some(cap));
    assert_eq!(
        first.refusal,
        Some(RefusalCause::Fault(CoreFault::AllocationRefused))
    );
    assert!(s.pending_status_marker());
    for seq in [0, 1, 2] {
        let later = CapabilityRecord {
            expected_seq: Some(seq),
            ..cap
        };
        assert_eq!(
            s.deliver(later, reply(later), |_| Ok(())),
            Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
        );
    }
    assert_eq!(s.status(), Some(first));
    assert_eq!(s.take_revision().unwrap().delta.encode().unwrap(), expected);
    let other = ticket(&mut s, Timer);
    let result = s.deliver(other, reply(other), |t| {
        assert_eq!(t.pending_status(), Some(first));
        t.set_text(b, "stale")
    });
    assert_eq!(result, Err(refused(CoreFault::StaleSlot)));
    assert_eq!(s.effects(), &[11]);
    let restored = s
        .turn(|t| {
            assert_eq!(t.pending_statuses().len(), 2);
            assert_eq!(t.pending_statuses()[0], first);
            assert_eq!(t.pending_statuses()[1].completion, Some(other));
            t.create_text("committed")
        })
        .unwrap();
    assert_eq!(cell.refusal(), first.refusal);
    assert_eq!(Some(restored), leaked);
    assert!(!s.pending_status_marker());
    assert_eq!(
        s.outcomes()
            .iter()
            .filter(|r| r.completion == Some(cap))
            .count(),
        1
    );
    assert_eq!(s.reader().get(a).unwrap().text, "prior");
}

#[test]
fn admission_reserves_stamps_and_outcome_before_opening() {
    let mut s = CoreSession::new(18);
    let cap = ticket(&mut s, Timer);
    let initial = s.clocks();
    for (clock, records) in [(2, 1), (3, 0)] {
        s.limits().clock_ceiling = clock;
        s.limits().outcome_records = records;
        assert_eq!(
            s.deliver(cap, reply(cap), |_| -> Result<(), _> {
                panic!("entered action")
            }),
            Err(CoreVerdict::ResourceExhausted)
        );
        assert_eq!(s.clocks(), initial);
        assert!(s.outcomes().is_empty());
        assert!(!s.pending_status_marker());
    }
    s.limits().outcome_records = 1;
    assert_eq!(s.deliver(cap, reply(cap), |_| Ok(())), Ok(()));
    assert_eq!(s.outcomes().len(), 1);
}

#[test]
fn seeded_busy_identity_scope_sequence_and_suspension() {
    let mut s = CoreSession::new(42);
    let ui = ticket(&mut s, Timer);
    let scope = s.door().durable_scope(111);
    let durable = s.door().issue(scope, Resource).unwrap();
    s.turn(|t| {
        assert_eq!(
            t.deliver(ui, reply(ui), |_| Ok(())),
            Err(CoreVerdict::Door(DoorVerdict::Busy))
        );
        t.create_text("ready")
    })
    .unwrap();
    let seq = ticket(&mut s, Subscription);
    let canceled = ticket(&mut s, Timer);
    s.door().set_lifecycle(SessionLifecycle::Suspended);
    for cap in [ui, durable, seq] {
        assert_eq!(
            s.deliver(cap, reply(cap), |_| Ok(())),
            Err(CoreVerdict::Door(DoorVerdict::Suspended))
        );
    }
    ack(&mut s);
    s.door().cancel(canceled).unwrap();
    s.door().set_lifecycle(SessionLifecycle::Active);
    assert_eq!(
        s.deliver(canceled, reply(canceled), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
    );
    for fake in [
        CapabilityRecord {
            session_id: 9,
            ..ui
        },
        CapabilityRecord {
            scope_id: scope,
            ..ui
        },
        CapabilityRecord {
            owner_kind: OwnerKind::Durable,
            ..ui
        },
        CapabilityRecord {
            class: Resource,
            ..ui
        },
        CapabilityRecord {
            ticket_gen: ui.ticket_gen + 1,
            ..ui
        },
    ] {
        assert_eq!(
            s.deliver(fake, reply(fake), |_| Ok(())),
            Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
        );
    }
    assert_eq!(
        s.deliver(
            ui,
            Completion {
                class: Resource,
                seq: None
            },
            |_| Ok(())
        ),
        Err(CoreVerdict::Door(DoorVerdict::WrongClass))
    );
    assert_eq!(
        s.deliver(
            seq,
            Completion {
                class: Subscription,
                seq: Some(1)
            },
            |_| Ok(())
        ),
        Err(CoreVerdict::Door(DoorVerdict::WrongSequence))
    );
    s.deliver(seq, reply(seq), |_| Ok(())).unwrap();
    assert_eq!(
        s.deliver(seq, reply(seq), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::WrongSequence))
    );
    let next = CapabilityRecord {
        expected_seq: Some(1),
        ..seq
    };
    s.deliver(next, reply(next), |_| Ok(())).unwrap();
    s.reload_plan(INTERIM_TEXT_PLAN).unwrap();
    assert_eq!(s.reader().node_at(0).unwrap().text, "Hello world");
    assert_eq!(
        s.deliver(ui, reply(ui), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
    );
    s.deliver(durable, reply(durable), |_| Ok(())).unwrap();
    let replacement = ticket(&mut s, Resource);
    assert_eq!(replacement.ticket_slot, durable.ticket_slot);
    assert_eq!(replacement.ticket_gen, durable.ticket_gen + 1);
    let aba = CapabilityRecord {
        ticket_gen: durable.ticket_gen,
        ..replacement
    };
    assert_eq!(
        s.deliver(aba, reply(aba), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
    );
    s.deliver(replacement, reply(replacement), |_| Ok(()))
        .unwrap();
    let mut restarted = CoreSession::new(43);
    assert_eq!(
        restarted.deliver(durable, reply(durable), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
    );
    assert_eq!(
        s.door().issue(ScopeId::UiGeneration(0), Timer),
        Err(CoreFault::StaleScope)
    );
    let op = s.door().issue(scope, Resource).unwrap();
    s.door().set_lifecycle(SessionLifecycle::Suspended);
    s.door().retire_scope(scope).unwrap();
    s.door().set_lifecycle(SessionLifecycle::Active);
    assert_eq!(s.door().issue(scope, Resource), Err(CoreFault::StaleScope));
    assert_eq!(
        s.deliver(op, reply(op), |_| Ok(())),
        Err(CoreVerdict::Door(DoorVerdict::InvalidIdentity))
    );
}

// Keep the malformed input mutations outside the loader.
fn program(ops: &[(u8, u32)]) -> Vec<u8> {
    let mut bytes = INTERIM_TEXT_PLAN.to_vec();
    bytes.truncate(bytes.len() - 10);
    bytes[8..12].copy_from_slice(&34u32.to_le_bytes());
    let mut ints = vec![2];
    ints.extend_from_slice(&7i64.to_le_bytes());
    ints.push(2);
    ints.extend_from_slice(&0i64.to_le_bytes());
    bytes.splice(36..36, ints);
    bytes[16..20].copy_from_slice(&(5 * ops.len() as u32).to_le_bytes());
    for (op, arg) in ops {
        bytes.push(*op);
        bytes.extend_from_slice(&arg.to_le_bytes());
    }
    bytes
}

#[test]
fn seeded_invalid_opcode_and_malformed_sections() {
    let table = text_opcode_table();
    for length in 0..INTERIM_TEXT_PLAN.len() {
        assert!(PlanLoader::load(&INTERIM_TEXT_PLAN[..length], &table).is_err());
    }
    let mut s = CoreSession::new(6);
    for (at, byte, expected) in [
        (0, 0, CoreFault::InvalidPlan),
        (4, 2, CoreFault::InvalidPlan),
        (8, 255, CoreFault::InvalidPlan),
        (16, 9, CoreFault::InvalidPlan),
        (20, 0, CoreFault::InvalidPlan),
        (25, 255, CoreFault::InvalidPlan),
        (36, 9, CoreFault::InvalidPlan),
        (37, 255, CoreFault::InvalidOpcode),
        (38, 1, CoreFault::OutOfBounds),
        (43, 1, CoreFault::OutOfBounds),
        (37, 2, CoreFault::UnsupportedOpcode),
    ] {
        let mut bytes = INTERIM_TEXT_PLAN.to_vec();
        bytes[at] = byte;
        assert_eq!(s.boot_plan(&bytes), Err(CoreVerdict::InvalidPlan(expected)));
    }
    assert!(s.outcomes().is_empty());
    assert!(s.reader().is_empty());
    let mut bytes = INTERIM_TEXT_PLAN.to_vec();
    bytes.push(0);
    assert!(PlanLoader::load(&bytes, &table).is_err());
}

#[test]
fn seeded_vm_traps_after_create_leave_no_scene_or_effects() {
    let table = arithmetic_opcode_table();
    let mut s = CoreSession::new(7);
    let existing = create(&mut s, "committed");
    let normal = VmBudget::default();
    for (tail, budget, fault) in [
        (vec![(0, 1), (0, 2), (2, 0)], normal, CoreFault::DivByZero),
        (
            vec![(0, 1)],
            VmBudget { steps: 2, ..normal },
            CoreFault::StepBudgetExceeded,
        ),
        (
            vec![(3, 2)],
            VmBudget { depth: 1, ..normal },
            CoreFault::DepthBudgetExceeded,
        ),
        (vec![(2, 0)], normal, CoreFault::StackUnderflow),
        (vec![(0, 1), (1, 0)], normal, CoreFault::TypeMismatch),
        (
            vec![(0, 1), (0, 2)],
            VmBudget { stack: 1, ..normal },
            CoreFault::AllocationRefused,
        ),
    ] {
        let mut ops = vec![(0, 0), (1, 0)];
        ops.extend(tail);
        let bytes = program(&ops);
        let plan = PlanLoader::load(&bytes, &table).unwrap();
        let cap = ticket(&mut s, Timer);
        assert_eq!(
            s.deliver(cap, reply(cap), |t| {
                t.propose_effect(30)?;
                t.set_text(existing, "wrong")?;
                t.execute(&plan, &table, budget)
            }),
            Err(refused(fault))
        );
        assert_eq!(s.reader().len(), 1);
        assert_eq!(s.reader().get(existing).unwrap().text, "committed");
        assert!(s.effects().is_empty());
    }
    assert_eq!(
        create(&mut s, "next"),
        SlotId {
            slot: 1,
            generation: 0
        }
    );
}

#[test]
fn direct_suffix_splices_apply_in_sequence_and_freeze_published_bytes() {
    let mut s = CoreSession::new(8);
    let (a, b, c) = s
        .turn(|t| {
            Ok((
                t.create_text("a")?,
                t.create_text("b")?,
                t.create_text("c")?,
            ))
        })
        .unwrap();
    let prefix = s.take_revision().unwrap();
    let frozen = prefix.delta.encode().unwrap();
    s.turn(|t| {
        t.remove(a)?;
        t.remove(c)?;
        t.set_text(b, "first edit")
    })
    .unwrap();
    let d = create(&mut s, "d");
    let e = create(&mut s, "e");
    s.turn(|t| {
        t.set_text(b, "last edit")?;
        t.remove(d)
    })
    .unwrap();
    let counts = s.counters();
    assert!(s.take_revision().is_none());
    assert_eq!(counts, s.counters());
    assert_eq!(frozen, prefix.delta.encode().unwrap());
    s.acknowledge(prefix.epoch).unwrap();
    let suffix = s.take_revision().unwrap();
    assert_eq!(suffix.base, prefix.epoch);
    let mut order = vec![a, b, c];
    let mut updated = vec![];
    for (edit, splice) in suffix.delta.records() {
        if let NodeEdit::Updated(n) = edit {
            updated.push((n.id, n.text.try_string().unwrap()));
        }
        if let Some(splice) = splice {
            let i = splice.index as usize;
            order.splice(i..i + splice.remove_count as usize, splice.inserted);
        }
    }
    assert_eq!(order, [b, e]);
    assert_eq!(updated, [(b, "last edit".to_string())]);
    s.acknowledge(suffix.epoch).unwrap();
    let counts = s.counters();
    assert!(s.take_revision().is_none());
    assert_eq!(counts, s.counters());
}

#[test]
fn one_slot_commit_and_refusal_have_flat_structural_work() {
    for n in [10, 100, 1_000, 10_000] {
        let mut s = CoreSession::new(9);
        let ids = s
            .turn(|t| {
                (0..n)
                    .map(|_| t.create_text("base"))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap();
        ack(&mut s);
        for index in [0, n / 2, n - 1] {
            let id = ids[index];
            #[cfg(debug_assertions)]
            let visits = {
                // The reader covers the collection. The new suffix covers the edited slot.
                let depth = |slot: u32| match slot {
                    0..16 => 1,
                    16..256 => 2,
                    256..4096 => 3,
                    _ => 4,
                };
                depth(ids[n - 1].slot) + depth(id.slot)
            };
            #[cfg(debug_assertions)]
            let start = s.counters();
            s.turn(|t| t.set_text(id, "edit")).unwrap();
            #[cfg(debug_assertions)]
            {
                let commit = s.counters();
                assert_eq!(commit.arena_row_visits - start.arena_row_visits, 1);
                assert_eq!(
                    commit.settlement_row_visits - start.settlement_row_visits,
                    1
                );
                assert_eq!(commit.directory_visits - start.directory_visits, visits);
                assert_eq!(commit.reader_row_reads - start.reader_row_reads, 2);
                assert_eq!(commit.delta_row_reads - start.delta_row_reads, 0);
            }
            let revision = s.take_revision().unwrap();
            assert_eq!(revision.delta.records().count(), 1);
            s.acknowledge(revision.epoch).unwrap();

            s.limits().committed_effects = 0;
            #[cfg(debug_assertions)]
            let start = s.counters();
            assert_eq!(
                s.turn(|t| {
                    t.set_text(id, "discard")?;
                    t.propose_effect(42)
                }),
                Err(refused(CoreFault::AllocationRefused))
            );
            #[cfg(debug_assertions)]
            let refusal = s.counters();
            #[cfg(debug_assertions)]
            {
                assert_eq!(refusal.arena_row_visits - start.arena_row_visits, 1);
                assert_eq!(
                    refusal.settlement_row_visits - start.settlement_row_visits,
                    1
                );
                assert_eq!(refusal.directory_visits - start.directory_visits, visits);
                assert_eq!(refusal.reader_row_reads - start.reader_row_reads, 2);
                assert_eq!(refusal.delta_row_reads - start.delta_row_reads, 0);
                assert_eq!(refusal.journal_replays - start.journal_replays, 1);
            }
            assert!(s.take_revision().is_none());
            #[cfg(debug_assertions)]
            assert_eq!(refusal, s.counters());
        }
    }
}

#[test]
fn refused_allocations_restore_free_and_quarantine_heads() {
    let mut s = CoreSession::new(51);
    let first = create(&mut s, "first");
    let second = create(&mut s, "second");
    ack(&mut s);
    s.turn(|t| {
        t.remove(first)?;
        t.remove(second)
    })
    .unwrap();
    let removal = s.take_revision().unwrap();
    let never_sent = create(&mut s, "free list");
    s.turn(|t| t.remove(never_sent)).unwrap();
    s.acknowledge(removal.epoch).unwrap();
    let mut speculative = vec![];
    let result = s.turn(|t| {
        for _ in 0..4 {
            speculative.push(t.create_text("candidate")?);
        }
        Err::<(), _>(CoreFault::OutOfBounds)
    });
    assert_eq!(result, Err(refused(CoreFault::OutOfBounds)));
    let committed = s
        .turn(|t| {
            (0..4)
                .map(|_| t.create_text("sealed"))
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap();
    assert_eq!(committed, speculative);
    for (actual, old) in committed.iter().zip([never_sent, first, second]) {
        assert_eq!(
            *actual,
            SlotId {
                slot: old.slot,
                generation: old.generation + 1
            }
        );
    }
}

#[test]
fn net_equal_writes_do_not_publish_or_overwrite_the_snapshot() {
    let mut s = CoreSession::new(52);
    let id = create(&mut s, "base");
    ack(&mut s);
    let held = s.reader();
    let pages = s.counters().pages_prepared;
    s.turn(|t| {
        t.set_text(id, "intermediate")?;
        assert_eq!(t.read(id).unwrap().text, "base");
        t.set_text(id, "base")
    })
    .unwrap();
    assert_eq!(s.counters().pages_prepared, pages);
    assert!(s.take_revision().is_none());
    assert_eq!(s.reader().get(id), held.get(id));
    s.turn(|t| t.set_text(id, "unsent")).unwrap();
    s.turn(|t| t.set_text(id, "base")).unwrap();
    assert!(s.take_revision().is_none());
}

#[test]
fn reload_trap_preserves_ui_scope_and_mounted_nodes() {
    let mut s = CoreSession::new(53);
    let a = create(&mut s, "before reload");
    let cap = ticket(&mut s, Timer);
    let bytes = program(&[(0, 0), (1, 0), (1, 0)]);
    assert_eq!(
        s.reload_plan(&bytes),
        Err(refused(CoreFault::StackUnderflow))
    );
    assert_eq!(s.reader().get(a).unwrap().text, "before reload");
    s.deliver(cap, reply(cap), |t| t.set_text(a, "delivered"))
        .unwrap();
}
