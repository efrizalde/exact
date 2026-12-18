//! The kept job written out whole, for a check that compares it before and after a
//! turn that is rolled back (LLP 1190 C5).
use super::TxnState;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use core::fmt::Write;

impl LayoutJob {
    /// Every member of the job, each named here so that a member added later is
    /// written or stated before this compiles. Written: the tree and its calculation
    /// table, what each box's parent asked it and was answered, the accepted roots and
    /// fragments, the boundaries that held, the turn's state, the work in progress and
    /// the shaping tables; and every reference the arena counts, each owned by a table
    /// or a child list (an unowned or a missing one is written as such). Not written:
    /// the counters that only advance (a rolled-back turn's epochs and serials are
    /// never issued again), the solvers' registry, fixed when the job is made, and the
    /// answer caches, whose entries of a rolled-back turn stay under an epoch no later
    /// question carries; their references are counted among the owners.
    /// Public for tests.
    pub fn state_text(&self) -> String {
        let LayoutJob {
            tree,
            registry: _,
            writes,
            applying,
            state,
        } = self;
        let crate::job::JobState {
            session,
            generation,
            serial: _,
            arena,
            caches,
            leaf_memos: _, // Non-owning epoch-keyed host-leaf memo hints.
            accepted_roots,
            patched_live,
            patched_above,
            txn,
            bookmarks: _, // Non-owning solver cache hints, stamped by the accepted fragment.
            pass_serial: _,
            last_root_run_serial: _,
            current,
            spare_work: _, // Non-owning reusable scratch frame pool.
            retired,
            reclaim_next,
            accepted,
            last_layout_used_cold: _, // Non-owning hint for lazy cache seeding from accepted.
            cancellations: _,
            shaping,
            shaper: _, // Session-local host shaper; holds no transactional tree state.
            inline_cache: _, // Non-owning epoch/version-keyed plain-text PreparedCore LRU cache.
            any_patched_descendant: _, // Conservative hint: false implies no observed node has has_patched_descendant.
        } = state;
        let mut out = format!("session {session} generation {generation}\n");
        tree.state_text(&mut out);
        let _ = writeln!(out, "calculations {:?}", tree.calc.expressions);
        let fragment = |out: &mut String, id: FragmentId| {
            let _ = writeln!(out, "  {id:?} = {:?}", arena.get(id));
        };
        let mut observed: Vec<_> = caches
            .nodes()
            .filter_map(|(key, cache)| Some((key, cache.observed.as_ref()?)))
            .collect();
        observed.sort_by_key(|(key, _)| *key);
        for (key, o) in &observed {
            let _ = writeln!(
                out,
                "observed {key:?} parent {:?} at {:?} run {} serial {} ineligible {} patched below {} standing {} lost {} accepted {:?}",
                o.parent(),
                o.parent_epoch,
                o.parent_run,
                o.run_serial,
                o.ineligible,
                o.has_patched_descendant,
                o.standing,
                o.lost,
                o.accepted(),
            );
            if let Some(id) = o.accepted() {
                fragment(&mut out, id);
            }
            for entry in o.questions.iter() {
                let _ = writeln!(out, "  asked {:?} {entry:?}", entry.solver());
            }
        }
        let mut roots: Vec<_> = accepted_roots.nodes().collect();
        roots.sort_by_key(|(key, _)| *key);
        for (key, (space, solver, id)) in &roots {
            let _ = writeln!(out, "root {key:?} {space:?} {solver:?}");
            fragment(&mut out, *id);
        }
        let mut patched: Vec<_> = patched_live.nodes().collect();
        patched.sort_by_key(|(key, _)| *key);
        for (key, (id, chain)) in &patched {
            let _ = writeln!(out, "held {key:?} {id:?} below {chain:?}");
        }
        let mut above: Vec<_> = patched_above.nodes().collect();
        above.sort_by_key(|(key, _)| *key);
        let _ = writeln!(out, "held below {above:?}\naccepted {accepted:?}");
        txn_text(txn, &mut out);
        let tables = shaping.as_ref().map(|store| store.tables());
        let _ = writeln!(
            out,
            "work {} retired {} reclaim {reclaim_next} writes {}{} shaping {} shaped {} {}",
            current.is_some(),
            retired.borrow().len(),
            writes.len(),
            if *applying { " part applied" } else { "" },
            tables.map_or(0, |t| t
                .pending
                .values()
                .map(|tickets| tickets.len())
                .sum::<usize>()),
            tables.map_or(0, |t| t.shapes.len()),
            tables.map_or(0, |t| t.shape_order.len()),
        );
        for check in tables.into_iter().flat_map(|t| &t.checking) {
            let _ = writeln!(out, "checking {check:?}");
        }
        // Every reference the arena counts, against the owners that hold one.
        let (counts, held, queued) = arena.references();
        let mut owned: crate::no_std_collections::HashMap<FragmentId, usize> = Default::default();
        let owners = caches
            .iter()
            .flat_map(|(_, cache)| cache.held().collect::<Vec<_>>());
        let asked = observed.iter().flat_map(|(_, o)| {
            let questions = o.questions.iter().filter_map(|entry| match entry {
                ObservedEntry::Box(_, _, _, fragment) => Some(*fragment),
                ObservedEntry::Intrinsic(..) => None,
            });
            questions.chain(o.accepted()).collect::<Vec<_>>()
        });
        let tables = roots.iter().map(|(_, (_, _, id))| *id);
        let tables = tables.chain(patched.iter().map(|(_, (id, _))| *id));
        for id in owners
            .chain(asked)
            .chain(tables)
            .chain(*accepted)
            .chain(held)
        {
            *owned.entry(id).or_default() += 1;
        }
        let mut unowned = Vec::new();
        for (id, count) in counts {
            let owners = owned.remove(&id).unwrap_or(0);
            if owners != count {
                unowned.push((id, count, owners));
            }
        }
        let mut missing: Vec<_> = owned.into_iter().collect();
        missing.sort();
        let _ = writeln!(
            out,
            "references without their owners {unowned:?}; owners of no fragment {missing:?}; releases queued {queued}",
        );
        out
    }
}

use super::ObservedEntry;

/// The turn's state, which between turns holds nothing but its scratch room.
fn txn_text(txn: &TxnState, out: &mut String) {
    let TxnState {
        validating: _,
        ending: _, // A suspended commit or rollback.
        ancestor_undo,
        active,
        turn_begun,
        flushed_since_turn: _,
        dirty,
        dirty_set,
        undo,
        observed_saved,
        roots_saved,
        patched_saved,
        legacy_saved,
        removed_on_commit,
        calculations: _,
        initial_slots: _,
        recycled,
        retired,
        retiring: _, // Walked or dropped before the turn ends.
        removing: _, // Complete before any other call.
        isolated: _, // Discarded before revalidation returns.
        scratch_heap,
        scratch_queued,
        scratch_solved,
        pending_obs: _,
    } = txn;
    let _ = writeln!(
        out,
        "turn active {active} begun {turn_begun} dirty {} {} undo {} suspended repair {} recycled {} saved {} {} {} {legacy_saved} removed {removed_on_commit:?} retired {retired:?} scratch {} {} {}",
        dirty.len(),
        dirty_set.len(),
        undo.len(),
        ancestor_undo.is_some(),
        recycled.len(),
        observed_saved.len(),
        roots_saved.len(),
        patched_saved.len(),
        scratch_heap.len(),
        scratch_queued.len(),
        scratch_solved.len(),
    );
}

mod compare;
