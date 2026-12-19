//! Each layout parent owns one mixed child order. A zero-width marker names
//! the end of the repeated site even when it is empty or has a trailing sibling.
use super::*;
use crate::splices::{coalesce_splices, PendingSplices, TurnSplices};
impl Turn<'_> {
    /// Positions from the root to this node in the turn's candidate child orders.
    pub fn document_order(&self, mut id: SlotId) -> Result<Vec<u32>, CoreFault> {
        let mut order = Vec::new();
        while let Some(parent) = self.session.layout.parent(id)? {
            let children = self
                .session
                .keyed
                .child_order(parent)
                .ok_or(CoreFault::InvalidPlan)?;
            order.push(children.rank_rendered(id)?);
            id = parent;
        }
        order.reverse();
        Ok(order)
    }
}

impl Collections {
    // A declared parent with no other children can use the source order
    // directly. Its trailing site marker contributes no rendered width.
    fn child_order(&self, p: SlotId) -> Option<&CountedOrderTree> {
        self.parents
            .get(p.bits())
            .or_else(|| self.get(p).map(|c| &c.order))
    }
    pub(crate) fn children(&mut self, p: SlotId) -> Result<&mut CountedOrderTree, CoreFault> {
        let orders = &self.orders;
        let items = &self.items;
        self.parents.get_or_insert_with(p.bits(), || {
            let Some(collection) = Self::lookup(items, p) else {
                return Ok(CountedOrderTree::new(orders.clone()));
            };
            let mut order = collection.order.try_clone()?;
            order.insert_in_turn(order.len(), p, 0)?;
            Ok(order)
        })
    }
}
fn cut(index: u32, remove: u32) -> SpliceEdit {
    SpliceEdit::Replace {
        index,
        remove,
        insert: Vec::new(),
    }
}
impl CoreSession {
    fn stage_children<const N: usize>(
        &mut self,
        p: SlotId,
        edits: [SpliceEdit; N],
    ) -> Result<(), CoreFault> {
        if self.scratch.splices.last().is_none_or(|b| b.parent != p) {
            self.scratch.splices.try_reserve(1)?;
            self.scratch.splices.push(SpliceBatch {
                base: self.scene_base(),
                parent: p,
                edits: crate::splices::StagedEdits::Many(Vec::new()),
            });
        }
        let batch = self.scratch.splices.last_mut().unwrap();
        batch.edits.append(edits)
    }
    // Sort references, leaving the turn buffer in journal order. Each parent
    // gets one composition, in the order its edits were staged.
    pub(crate) fn apply_splices(
        &mut self,
        epoch: u64,
        reader: &mut crate::scene_delta::ReaderProjection,
        pending: &mut crate::scene_delta::Pending,
    ) -> Result<(), CoreFault> {
        let batches = &self.scratch.splices;
        let base = self.scene.splice_base();
        if batches.iter().any(|batch| batch.base != base) {
            return Err(CoreFault::StaleBase);
        }
        match batches.as_slice() {
            [] => return Ok(()),
            [batch] => {
                return pending.splice(
                    batch,
                    reader,
                    epoch,
                    #[cfg(debug_assertions)]
                    &mut self.counters,
                )
            }
            _ => {}
        }
        let mut order = Vec::new();
        order.try_reserve_exact(batches.len())?;
        order.extend(
            batches
                .iter()
                .enumerate()
                .map(|(i, b)| (b.parent.bits(), i)),
        );
        order.sort_unstable();
        let mut slices: Vec<&[SpliceEdit]> = Vec::new();
        for group in order.chunk_by(|a, b| a.0 == b.0) {
            let parent = batches[group[0].1].parent;
            slices.clear();
            slices.try_reserve(group.len())?;
            slices.extend(group.iter().map(|&(_, i)| &*batches[i].edits));
            pending.splice_batches(
                base,
                parent,
                &slices,
                reader,
                epoch,
                #[cfg(debug_assertions)]
                &mut self.counters,
            )?;
        }
        Ok(())
    }
    /// Whether the turn's splices leave some parent's child order other than the reader's,
    /// each parent's batches composed from the order the turn began with
    /// (`1190/quiet-head`). A parent whose children grow or shrink has changed.
    pub(crate) fn orders_changed(&self, epoch: u64) -> Result<bool, CoreFault> {
        let batches = &self.scratch.splices;
        #[cfg(test)]
        if self.seeds.splices_change {
            return Ok(!batches.is_empty());
        }
        let mut parents = Vec::new();
        parents.try_reserve_exact(batches.len())?;
        parents.extend(
            batches
                .iter()
                .enumerate()
                .map(|(i, b)| (b.parent.bits(), i)),
        );
        parents.sort_unstable();
        for group in parents.chunk_by(|a, b| a.0 == b.0) {
            let grows = |&(_, i): &(u64, usize)| {
                let grows = |e: &SpliceEdit| match e {
                    SpliceEdit::Replace { remove, insert, .. } => {
                        insert.len() as i64 - *remove as i64
                    }
                    _ => 0,
                };
                batches[i].edits.iter().map(grows).sum::<i64>()
            };
            if group.iter().map(grows).sum::<i64>() != 0 {
                return Ok(true);
            }
            let (base, parent) = (batches[group[0].1].base, batches[group[0].1].parent);
            let start = self.scene.reader.child_order(parent);
            let mut net = PendingSplices::new(base, parent, start.clone());
            let mut work = 0;
            for &(_, i) in group {
                work += batches[i].edits.len() as u64;
                let turn = TurnSplices {
                    base,
                    parent,
                    anchors: &[],
                    edits: &batches[i].edits,
                    head: epoch,
                };
                net.base = base;
                net = coalesce_splices(&net, turn)?;
            }
            let kept = net.keeps(&start, &mut work);
            self.table.count(|c| c.orders_recomposed += work);
            if !kept {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn insert_child(
        &mut self,
        p: SlotId,
        id: SlotId,
        before: Option<&mut InsertPoint>,
    ) -> Result<(), CoreFault> {
        self.scratch.journal.before_keyed(&self.keyed)?;
        if matches!(before.as_deref(),Some(InsertPoint::Before(anchor)) if *anchor == p)
            && self.keyed.parents.get(p.bits()).is_none()
        {
            // The first child is already appended. Its source order is installed
            // by the same receipt before the next edit can observe it.
            return self.stage_children(
                p,
                [SpliceEdit::Replace {
                    index: 0,
                    remove: 0,
                    insert: vec![id],
                }],
            );
        }
        let order = self.keyed.children(p)?;
        let at = match before.as_deref() {
            Some(InsertPoint::Before(anchor)) => order.rank_logical(*anchor)?,
            Some(InsertPoint::Next { at, .. }) => *at,
            None => order.len(),
        };
        let index = order.insert_in_turn(at, id, 1)?;
        // Mount appended the physical box. Only a following rendered sibling
        // changes its placement; a trailing zero-width site is already in place.
        let following = match before.as_deref() {
            Some(InsertPoint::Next { following, .. }) => *following,
            _ if index + 1 < order.rendered_len() => Some(order.select_rendered(index + 1)?.0),
            _ => None,
        };
        if let Some(point) = before {
            *point = InsertPoint::Next {
                at: at + 1,
                following,
            };
        }
        if let Some(next) = following {
            self.layout.place_before(
                id,
                p,
                Some(next),
                None,
                &mut self.scratch.journal,
                &mut self.layout_links.driver,
            )?;
        }
        let previous = self
            .scratch
            .splices
            .last_mut()
            .filter(|b| b.parent == p)
            .and_then(|b| b.edits.last_mut());
        if let Some(SpliceEdit::Replace {
            index: start,
            remove: 0,
            insert,
        }) = previous
        {
            if index.checked_sub(*start) == Some(insert.len() as u32) {
                insert.try_reserve(1)?;
                insert.push(id);
                return Ok(());
            }
        }
        self.stage_children(
            p,
            [SpliceEdit::Replace {
                index,
                remove: 0,
                insert: vec![id],
            }],
        )
    }
    pub(crate) fn place_child(
        &mut self,
        p: SlotId,
        id: SlotId,
        anchor: SlotId,
        forward: Option<bool>,
    ) -> Result<(), CoreFault> {
        let order = self.keyed.children(p)?;
        let old = order.rank_logical(id)?;
        let target = order.rank_logical(anchor)?;
        let to = target - u32::from(old < target);
        if old == to {
            return Ok(());
        }
        let before = order
            .select_rendered(order.rank_rendered(anchor)?)
            .ok()
            .map(|v| v.0);
        let (from, dest, width) = order.move_in_turn(id, to)?;
        if from == dest {
            return Ok(());
        }
        self.layout.place_before(
            id,
            p,
            before,
            forward,
            &mut self.scratch.journal,
            &mut self.layout_links.driver,
        )?;
        self.stage_children(
            p,
            [
                SpliceEdit::Require {
                    index: from,
                    handle: id,
                },
                SpliceEdit::Move {
                    index: from,
                    count: width,
                    dest_after_removal: dest,
                },
            ],
        )
    }
    // A list replacement retires old rows first. Stage their parent edits together
    // before each subtree starts appending edits for its own children.
    pub(super) fn detach_leading_rows(
        &mut self,
        parent: SlotId,
        edits: &[KeyedEdit],
        positioned: bool,
    ) -> Result<usize, CoreFault> {
        if !matches!(edits, [KeyedEdit::Delete(_), KeyedEdit::Delete(_), ..]) {
            return Ok(0);
        }
        let mut detached = 0;
        let (mut start, mut len) = (0, 0);
        let mut ids = [SlotId::initial(0); crate::order_tree::FANOUT];
        for chunk in edits.chunks(ids.len()) {
            let mut count = 0;
            for edit in chunk {
                let KeyedEdit::Delete(id) = *edit else { break };
                if self.layout.parent(id) != Ok(Some(parent)) {
                    break;
                }
                ids[count] = id;
                count += 1;
            }
            // Position bindings must still see each intermediate collection.
            if !positioned {
                let order = &mut self.keyed.edit(parent).order;
                let mut rows = &ids[..count];
                while !rows.is_empty() {
                    let (_, n) = order.remove_rows(rows)?;
                    rows = &rows[n..];
                }
            }
            let mut rows = &ids[..count];
            while !rows.is_empty() {
                let (index, n) = self.keyed.children(parent)?.remove_rows(rows)?;
                if len > 0 && index != start {
                    self.stage_children(parent, [cut(start, len)])?;
                    len = 0;
                }
                // Check each handle at its original position before the cut.
                start = index;
                for &handle in &rows[..n] {
                    self.stage_children(
                        parent,
                        [SpliceEdit::Require {
                            index: start + len,
                            handle,
                        }],
                    )?;
                    len += 1;
                }
                rows = &rows[n..];
            }
            detached += count;
            if count < chunk.len() {
                break;
            }
        }
        if len > 0 {
            self.stage_children(parent, [cut(start, len)])?;
        }
        Ok(detached)
    }
    pub(crate) fn detach_order(
        &mut self,
        id: SlotId,
        handled_parent: Option<SlotId>,
    ) -> Result<(), CoreFault> {
        let parent = self.layout.parent(id).ok().flatten();
        if parent.is_none() && self.keyed.child_order(id).is_none() && self.window(id).is_none() {
            return Ok(());
        }
        self.scratch.journal.before_keyed(&self.keyed)?;
        self.keyed.windows.remove(id.bits());
        // Skip a parent whose order was staged as a run or will be cleared as it leaves.
        if let Some(p) = parent.filter(|p| Some(*p) != handled_parent) {
            let order = self.keyed.children(p)?;
            let (index, remove) = order.remove_in_turn(id)?;
            self.stage_children(
                p,
                [
                    SpliceEdit::Require { index, handle: id },
                    cut(index, remove),
                ],
            )?;
        }
        if let Some(order) = self.keyed.child_order(id) {
            let remove = order.rendered_len();
            if remove > 0 {
                self.stage_children(id, [cut(0, remove)])?
            }
            self.keyed.parents.remove(id.bits());
            self.keyed.detach(id);
        }
        Ok(())
    }
}

#[test]
fn a_lone_child_edit_stays_in_the_turn_buffer() {
    let mut s = CoreSession::new(1);
    let parent = SlotId::initial(7);
    let child = SlotId::initial(13);
    let start = s.scratch.mark();
    let one = || SpliceEdit::Replace {
        index: 0,
        remove: 0,
        insert: vec![child],
    };
    s.stage_children(parent, [one()]).unwrap();
    let first = s.scratch.mark();
    let batch = &s.scratch.splices[0];
    assert!(core::slice::from_ref(batch)
        .as_ptr_range()
        .contains(&batch.edits.as_ptr().cast()));
    let require = SpliceEdit::Require {
        index: 0,
        handle: child,
    };
    s.stage_children(parent, [require, cut(0, 1)]).unwrap();
    let batch = &s.scratch.splices[0];
    assert!(matches!(&batch.edits[..], [
        SpliceEdit::Replace { insert, .. },
        SpliceEdit::Require { handle, .. },
        SpliceEdit::Replace { remove: 1, .. }
    ] if insert == &[child] && *handle == child));
    s.stage_children(child, [cut(0, 2)]).unwrap();
    s.scratch.reset(first);
    assert_eq!(s.scratch.splices.len(), 1);
    assert!(matches!(&s.scratch.splices[0].edits[..], [
        SpliceEdit::Replace { insert, .. }
    ] if insert == &[child]));
    s.stage_children(child, [cut(0, 2)]).unwrap();
    assert!(!s.scratch.reset_step(start, 1));
    assert!((0..5).any(|_| s.scratch.reset_step(start, 1)));
    assert!(s.scratch.splices.is_empty());
}
