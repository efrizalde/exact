use super::*;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};

fn text_key(fields: &[Scalar], key: usize) -> Option<&str> {
    match fields.get(key) {
        Some(Scalar::Utf8(s)) => Some(s.as_str()),
        _ => None,
    }
}

impl Turn<'_> {
    /// Reconcile a complete snapshot of string-keyed rows at one mounted parent.
    pub fn replace_keyed(
        &mut self,
        parent: SlotId,
        mut rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        let compare = |held: &KeyedRow, wanted: &Vec<Scalar>, key| {
            let held_key = match held.key(key) {
                Some(Scalar::Utf8(s)) => s.as_str(),
                _ => return None,
            };
            (held_key == text_key(wanted, key)?).then(|| held.equals_fields(wanted.as_slice()))
        };
        if self.update_matching(parent, &mut rows, compare, core::mem::take)? {
            return Ok(());
        }
        self.replace_order(parent, rows)
    }

    /// Compare each pair once. A different key (None) needs order reconciliation.
    /// Delay taking fields until every key agrees so the fallback sees all rows.
    pub(super) fn update_matching<T>(
        &mut self,
        parent: SlotId,
        rows: &mut [T],
        compare: impl Fn(&KeyedRow, &T, usize) -> Option<bool>,
        take: impl Fn(&mut T) -> Vec<Scalar>,
    ) -> Result<bool, CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        if current.order().len() as usize != rows.len() {
            return Ok(false);
        }
        let mut changed = Vec::new();
        for (index, (id, wanted)) in current.iter().zip(rows.iter()).enumerate() {
            let held = current.row(id).ok_or(CoreFault::StaleBase)?;
            // Two keys per pair, then the fields of each matching pair.
            self.table_work().count(|c| c.keys_compared += 2);
            let Some(equal) = compare(held, wanted, current.schema.key_field) else {
                return Ok(false);
            };
            self.table_work().count(|c| c.keys_compared += 1);
            if !equal {
                changed.try_reserve(1)?;
                changed.push((index, id));
            }
        }
        if !changed.is_empty() {
            let mut edits = Vec::new();
            edits.try_reserve_exact(changed.len())?;
            for (index, id) in changed {
                let fields = take(&mut rows[index]);
                edits.push(KeyedEdit::Update { id, fields });
            }
            let base = current.base();
            self.apply_keyed(KeyedReceipt { base, edits })?;
        }
        Ok(true)
    }

    pub(super) fn replace_order(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        self.replace_sites(parent, rows, None)
    }

    /// Insert every row into an empty collection, keeping the edit buffer
    /// for the next parent in this walk.
    pub(super) fn populate(
        &mut self,
        base: ReceiptBase,
        rows: impl ExactSizeIterator<Item = Vec<Scalar>>,
        edits: &mut Vec<KeyedEdit>,
        inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        if rows.len() == 0 {
            return Ok(());
        }
        self.table_work()
            .count(|c| c.keys_compared += 2 * rows.len() as u64);
        edits.try_reserve_exact(rows.len())?;
        for (i, fields) in rows.enumerate() {
            let at = u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?;
            edits.push(KeyedEdit::Insert { at, fields });
        }
        self.apply_batch(base, edits, inserted)
    }

    /// Each root site has its own key prefix, so matches and moves never
    /// cross sites. A partial render supplies the old slots in order and
    /// the absolute new positions for just the sites being replaced.
    pub(super) fn replace_sites(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
        selected: Option<(&[SlotId], &[u32])>,
    ) -> Result<(), CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        let string_key = |fields: &[Scalar]| match fields.get(current.schema.key_field) {
            Some(Scalar::Utf8(s)) => Ok(s.clone()),
            _ => Err(CoreFault::TypeMismatch),
        };
        if selected.is_none()
            && current.order().is_empty()
            && rows
                .iter()
                .all(|row| text_key(row, current.schema.key_field).is_some())
        {
            return self.populate(current.base(), rows.into_iter(), &mut Vec::new(), None);
        }
        // Each key's occurrences, in collection order: the nth wanted row with a key takes
        // its nth current occurrence, and occurrences beyond the wanted count are deleted.
        let mut old = BTreeMap::<_, VecDeque<_>>::new();
        let mut record = |(index, id)| {
            let row = current.row(id).ok_or(CoreFault::StaleBase)?;
            let key = match row.key(current.schema.key_field) {
                Some(Scalar::Utf8(s)) => s.clone(),
                _ => return Err(CoreFault::TypeMismatch),
            };
            old.entry(key).or_default().push_back((index, id, row));
            Ok::<_, CoreFault>(())
        };
        match selected {
            Some((ids, _)) => ids.iter().copied().enumerate().try_for_each(&mut record)?,
            None => current.iter().enumerate().try_for_each(record)?,
        }
        let mut wanted = BTreeMap::<_, usize>::new();
        // Each current row's key is read once and each wanted row's twice.
        self.table_work().count(|c| {
            let current = old.values().map(VecDeque::len).sum::<usize>();
            c.keys_compared += (current + 2 * rows.len()) as u64
        });
        for row in &rows {
            *wanted.entry(string_key(row)?).or_default() += 1;
        }
        let mut retired = Vec::new();
        let mut remaining = BTreeSet::new();
        for (key, occurrences) in &mut old {
            let keep = wanted.get(key).copied().unwrap_or(0);
            for (position, id, _) in occurrences.drain(keep.min(occurrences.len())..) {
                retired.push((position, id));
            }
            remaining.extend(occurrences.iter().map(|(index, ..)| *index));
        }
        // Retirement follows the previous display order, also after rows have moved.
        retired.sort_unstable_by_key(|(position, _)| *position);
        let mut edits: Vec<_> = retired
            .into_iter()
            .map(|(_, id)| KeyedEdit::Delete(id))
            .collect();
        for (i, row) in rows.into_iter().enumerate() {
            let at = match selected {
                Some((_, positions)) => positions[i],
                None => u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?,
            };
            let reused = old
                .get_mut(&string_key(&row)?)
                .and_then(VecDeque::pop_front);
            if let Some((before, id, fields)) = reused {
                if remaining.first() != Some(&before) {
                    edits.push(KeyedEdit::Move {
                        id,
                        dest_after_removal: at,
                    });
                }
                remaining.remove(&before);
                if !fields.equals_fields(&row) {
                    edits.push(KeyedEdit::Update { id, fields: row });
                }
            } else {
                edits.push(KeyedEdit::Insert { at, fields: row });
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let base = current.base();
        self.apply_keyed(KeyedReceipt { base, edits })
    }
}
