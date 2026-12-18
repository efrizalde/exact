use super::*;

#[derive(PartialEq, Eq)]
pub(super) enum EnclosingChange {
    Same,
    Context,
    Rows,
    Membership,
}

impl EnclosingChange {
    pub(super) fn refreshes_rows(&self) -> bool {
        matches!(self, Self::Membership | Self::Rows)
    }
}

impl List {
    pub(super) fn enclosing_reads(
        &self,
        mut reads: impl Iterator<Item = usize>,
        writes: &LocalWrites<Value>,
    ) -> bool {
        reads.any(|slot| {
            self.site
                .context
                .owner_slot(slot as u32)
                .is_some_and(|(address, _)| {
                    writes
                        .get(address)
                        .is_some_and(|slots| slots.contains_key(&(slot as u32)))
                })
        })
    }

    pub(super) fn enclosing_change(&self, p: &Plan, site: &SoleSite) -> EnclosingChange {
        let moved = site.frames.len() != self.site.frames.len()
            || site.frames.iter().zip(&self.site.frames).any(|(a, b)| {
                a.index != b.index
                    || match (&a.value, &b.value) {
                        (Some(a), Some(b)) => !rows::identical(a, b),
                        (None, None) => false,
                        _ => true,
                    }
            });
        if moved && self.subject_enclosing {
            return EnclosingChange::Membership;
        }
        // Formatting can rebuild equal text on every parent render.
        let same =
            |a: &Value, b: &Value| rows::identical(a, b) || a.is_str() && a.as_str() == b.as_str();
        let old = &self.site.context;
        let new = &site.context;
        let props_changed = !p.component_defs.is_empty() && !old.same_component_props(new, same);
        for &id in &self.subject_props {
            match (old.component_prop(id), new.component_prop(id)) {
                (Some(a), Some(b)) if same(a, b) => {}
                // A lazy argument records its own cells. Its other inputs are
                // the enclosing item and the values captured by outer calls.
                (None, None) if !props_changed && !moved || self.site.literal_argument(p, id) => {}
                _ => return EnclosingChange::Membership,
            }
        }
        if props_changed || moved && self.row_enclosing.get() {
            EnclosingChange::Rows
        } else if moved {
            EnclosingChange::Context
        } else {
            EnclosingChange::Same
        }
    }

    /// Invalidate only the mounted rows that read a changed cell when a strict subset
    /// of mounted rows depend on `changed` and no offscreen measured row reads `changed`
    /// (e.g. a streaming tail message or inline widget cell), avoiding O(N) whole-index
    /// invalidation (`LLP 1210.000` D6.3, S1).
    pub(super) fn invalidate_for_changes(
        &mut self,
        old: &List,
        index: &mut SizeIndex,
        changed: &BTreeSet<usize>,
    ) -> Result<(), IndexError> {
        let mut mounted_rows = 0usize;
        let mut dirty_indices = Vec::new();
        for m in old.mounted.iter() {
            if let Child::Row(i) = m.child {
                mounted_rows += 1;
                if !m.facts.reads().is_disjoint(changed) {
                    dirty_indices.push(i);
                }
            }
        }
        let offscreen_depends = changed.iter().any(|&cell| {
            let total = old
                .measured_reads
                .cells
                .get(cell as u64)
                .copied()
                .unwrap_or(0);
            if total == 0 {
                return false;
            }
            let mounted_measured = old
                .mounted
                .iter()
                .filter(|m| {
                    matches!(m.child, Child::Row(i) if old
                        .measured_reads
                        .rows
                        .get(i as u64)
                        .is_some_and(|r| r.contains(&cell)))
                })
                .count();
            total > mounted_measured
        });
        if mounted_rows > 1
            && !offscreen_depends
            && !dirty_indices.is_empty()
            && dirty_indices.len() < mounted_rows
        {
            for i in dirty_indices {
                self.measured_reads.forget(i);
                self.invalidate_row(index, &old.row(i).identity)?;
            }
            Ok(())
        } else {
            self.invalidate(index)
        }
    }

    pub(super) fn invalidate_row(&self, index: &mut SizeIndex, id: &str) -> Result<(), IndexError> {
        if self.zeroes.borrow().contains(id) {
            self.zeroes.borrow_mut().remove(id);
            self.revive(index, id)?;
        }
        index.invalidate_row(id).map(drop)
    }
}
