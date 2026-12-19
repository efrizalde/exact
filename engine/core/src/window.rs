//! A logical list owns slots only for its visible range. A seek walks the two
//! range differences, retaining the identities of their intersection.
use crate::{
    directory::Directory,
    document::Document,
    layout_seam::{Constraints, LayoutKind},
    CoreFault, CoreSession, SlotId, Turn,
};
use alloc::{string::String, vec::Vec};
use core::ops::Range;

// Each parent has its own child order. This zero-width site marker is outside
// the allocator's slot range and can never alias a mounted child.
const WINDOW_END: SlotId = SlotId {
    slot: crate::slot::SLOT_LIMIT,
    generation: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRequest {
    Seek,
    HeldEdge,
    DeferredEdge,
}

#[derive(Default, Clone)]
struct RequestQueue {
    head: u64,
    tail: u64,
    rows: Directory<Range<u32>>,
}
impl RequestQueue {
    fn push(&mut self, range: Range<u32>) -> Result<(), CoreFault> {
        let next = self
            .tail
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;
        self.rows.put(self.tail, range);
        self.tail = next;
        Ok(())
    }
    fn pop(&mut self) -> Option<Range<u32>> {
        let range = self.rows.get(self.head)?.clone();
        self.rows.remove(self.head);
        self.head += 1;
        Some(range)
    }
}
#[derive(Clone)]
pub struct Window {
    len: u32,
    visible: Range<u32>,
    version: u64,
    pending: [RequestQueue; 3],
    members: Directory<SlotId>,
}
impl Window {
    pub fn visible(&self) -> Range<u32> {
        self.visible.clone()
    }
    pub fn member(&self, index: u32) -> Option<SlotId> {
        self.members.get(u64::from(index)).copied()
    }
    pub fn queued(&self, kind: WindowRequest, offset: u64) -> Option<Range<u32>> {
        let q = &self.pending[kind as usize];
        q.rows.get(q.head.checked_add(offset)?).cloned()
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn pending(&self, kind: WindowRequest) -> Option<Range<u32>> {
        self.queued(kind, 0)
    }
}
impl CoreSession {
    pub fn window(&self, root: SlotId) -> Option<&Window> {
        self.keyed.windows.get(root.bits())
    }
    fn edit_window(&mut self, root: SlotId) -> Result<&mut Window, CoreFault> {
        self.scratch.journal.before_keyed(&self.keyed)?;
        self.keyed
            .windows
            .get_mut(root.bits())
            .ok_or(CoreFault::StaleSlot)
    }
}
impl Turn<'_> {
    pub(crate) fn remove_window(&mut self, root: SlotId) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.scratch.journal.before_keyed(&s.keyed)?;
            let mut pending = Vec::new();
            pending.try_reserve(1)?;
            pending.push(root);
            while let Some(id) = pending.pop() {
                if let Some(w) = s.window(id) {
                    pending.try_reserve(w.visible().len())?;
                    for index in w.visible() {
                        pending.push(w.member(index).ok_or(CoreFault::StaleSlot)?);
                    }
                }
                s.keyed.window_owners.remove(id.bits());
                s.stage(crate::journal::Write::Remove(id))?;
            }
            Ok(())
        })
    }
    pub fn mount_window(&mut self, root: SlotId, len: u32) -> Result<(), CoreFault> {
        self.stage(|s| {
            if s.window(root).is_some() {
                return Err(CoreFault::StaleSlot);
            }
            s.layout.require_container(root)?;
            s.scratch.journal.before_keyed(&s.keyed)?;
            let children = s.keyed.children(root)?;
            children.insert_in_turn(children.len(), WINDOW_END, 0)?;
            s.keyed.windows.put(
                root.bits(),
                Window {
                    len,
                    visible: 0..0,
                    version: 0,
                    pending: Default::default(),
                    members: Default::default(),
                },
            );
            Ok(())
        })
    }
    pub fn queue_window(
        &mut self,
        root: SlotId,
        kind: WindowRequest,
        range: Range<u32>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let window = s.edit_window(root)?;
            if range.start > range.end || range.end > window.len {
                return Err(CoreFault::OutOfBounds);
            }
            window.pending[kind as usize].push(range)
        })
    }
}

fn difference(a: Range<u32>, b: &Range<u32>) -> impl Iterator<Item = u32> {
    (a.start..a.end.min(b.start)).chain(a.start.max(b.end)..a.end)
}
impl Document<'_, '_> {
    pub fn mount_window(&mut self, len: u32) -> Result<(), CoreFault> {
        self.turn.mount_window(self.root, len)
    }
    pub fn queue_window(
        &mut self,
        kind: WindowRequest,
        range: Range<u32>,
    ) -> Result<(), CoreFault> {
        self.turn.queue_window(self.root, kind, range)
    }
    /// Render only arrivals. A later refused document phase also restores the
    /// pending request, the previous receipt version and every departed slot.
    pub fn apply_window(
        &mut self,
        kind: WindowRequest,
        mut render: impl FnMut(u32) -> Result<(LayoutKind, String), CoreFault>,
    ) -> Result<(), CoreFault> {
        if let Some(fault) = self.turn.fault {
            return Err(fault);
        }
        let result = self.apply(kind, &mut render);
        self.turn.guarded(|_| result)
    }
    fn apply(
        &mut self,
        kind: WindowRequest,
        render: &mut impl FnMut(u32) -> Result<(LayoutKind, String), CoreFault>,
    ) -> Result<(), CoreFault> {
        let root = self.root;
        let w = self.turn.session.edit_window(root)?;
        let Some(next) = w.pending[kind as usize].pop() else {
            return Ok(());
        };
        let previous = w.visible();
        if next == previous {
            return Ok(());
        }
        let version = w
            .version
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;
        let first = previous.start.max(next.start);
        let anchor = if first < previous.end.min(next.end) {
            w.member(first).ok_or(CoreFault::StaleSlot)?
        } else {
            WINDOW_END
        };
        for index in difference(previous.clone(), &next) {
            let s = &mut self.turn.session;
            #[cfg(debug_assertions)]
            {
                s.counters.window_row_visits += 1;
            }
            let w = s.edit_window(root)?;
            let id = w.member(index).ok_or(CoreFault::StaleSlot)?;
            w.members.remove(index.into());
            s.keyed.window_owners.remove(id.bits());
            self.turn.remove(id)?;
        }
        for index in difference(next.clone(), &previous) {
            #[cfg(debug_assertions)]
            {
                self.turn.session.counters.window_row_visits += 1;
            }
            let (kind, text) = render(index)?;
            let id = self.turn.layout_node(
                &text,
                Some(root),
                kind,
                Constraints::default(),
                Default::default(),
            )?;
            let before = if index < first { anchor } else { WINDOW_END };
            self.turn.session.place_child(root, id, before, None)?;
            self.turn
                .session
                .edit_window(root)?
                .members
                .put(index.into(), id);
            self.turn.session.keyed.window_owners.put(id.bits(), root);
        }
        let w = self.turn.session.edit_window(root)?;
        w.visible = next;
        w.version = version;
        Ok(())
    }
    pub fn member(&self, index: u32) -> Option<SlotId> {
        self.turn.session.window(self.root)?.member(index)
    }
}
