use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::{SlotsId, Value};

pub(super) fn initial_writes<const DATA: bool, const SELECT: u32>(
    plan: &Plan,
    session: &Session<DATA, SELECT>,
) -> Vec<Write> {
    plan.slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.owner.is_none())
        .map(|(index, _)| {
            let slot = SlotsId(index as u32);
            write(plan, slot, session.slot(slot).expect("settled root slot"))
        })
        .collect()
}

pub(super) fn write(plan: &Plan, slot: SlotsId, value: &Value) -> Write {
    let mut text = String::new();
    exact_core_plan::untyped(value, &mut text);
    Write {
        slot: plan.str(plan.slot(slot).name).into(),
        value: text,
        source: None,
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Capture each write's source before the next handler replaces the write PCs.
    pub(super) fn append_writes(&mut self, slots: &[SlotsId], writes: &mut Vec<Write>) {
        let session = self.session.as_ref().expect("committed session");
        writes.extend(slots.iter().map(|&slot| {
            let row = write(
                &self.plan,
                slot,
                session.slot(slot).expect("committed slot"),
            );
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            let row = self.inspect.locate_write(row, session.last_write_pc(slot));
            row
        }));
    }

    pub(super) fn record_with_arrival(
        &mut self,
        cause: Cause,
        verdict: Verdict,
        writes: Vec<Write>,
        arrival: Option<Arrival>,
    ) -> Verdict {
        let verdict = self.record_turn(cause, verdict, writes, arrival);
        #[cfg(not(exact_core_no_std))]
        if matches!(verdict, Verdict::Accepted | Verdict::CommitRefused) {
            self.timing.arm.commit_arrival(arrival);
            self.retire_clock_arm();
        }
        verdict
    }

    pub(super) fn record_turn(
        &mut self,
        cause: Cause,
        verdict: Verdict,
        writes: Vec<Write>,
        arrival: Option<Arrival>,
    ) -> Verdict {
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        let (verdict, writes) = {
            let mut writes = writes;
            let verdict = self.present_authored(verdict, &mut writes);
            (verdict, writes)
        };
        // Observe every committed interval, even if a later turn undoes it before the host reads.
        #[cfg(any(exact_orientationlock, feature = "development"))]
        if verdict == Verdict::Accepted {
            self.refresh_orientation();
        }
        let effects = self.work_events();
        let index = self.recorded();
        self.log.turns.push(Turn {
            index,
            cause,
            reads: Vec::new(),
            writes,
            verdict,
            released: effects.released,
            cancelled: effects.cancelled,
            url: self.url.clone(),
            arrival,
        });
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.record_dev_detail();
        verdict
    }
}
