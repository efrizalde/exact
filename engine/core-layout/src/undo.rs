use super::{NodeMeta, SlotId};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::{FragmentArena, LinesId, NodeKey, Solver};

pub(super) enum DriverUndo {
    Insert {
        slot: SlotId,
        key: Option<NodeKey>,
        was_root: bool,
        was_abs: bool,
    },
    Text {
        slot: SlotId,
        text: super::DriverText,
        stale: bool,
    },
    Meta {
        slot: SlotId,
        old: Box<NodeMeta>,
    },
    Remove {
        slot: SlotId,
        old: Box<NodeMeta>,
        /// Its place among the roots, which the undo puts it back at.
        root_at: Option<usize>,
        was_abs: bool,
        old_button: Option<(bool, Solver)>,
    },
    RootAdded(SlotId),
    RootRemoved {
        slot: SlotId,
        at: usize,
    },
    AbsAdded(SlotId),
    AbsRemoved(SlotId),
    MathReader(SlotId, bool),
    InlineLines(SlotId, Option<LinesId>),
    RunChildren(SlotId, Option<Vec<NodeKey>>),
    ButtonChanged {
        key: NodeKey,
        old: Option<(bool, Solver)>,
    },
    /// A caption made a box of its own was given this key.
    Keyed(NodeKey),
}

const CHUNK: usize = 64;

/// The undo log grows a chunk at a time, keeping each record in its original allocation.
#[derive(Default)]
pub(super) struct UndoLog {
    full: Vec<Vec<DriverUndo>>,
    last: Vec<DriverUndo>,
}

impl UndoLog {
    pub(super) fn len(&self) -> usize {
        self.full.len() * CHUNK + self.last.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.full.is_empty() && self.last.is_empty()
    }

    pub(super) fn push(&mut self, undo: DriverUndo) {
        if self.last.len() == CHUNK {
            self.full.push(core::mem::replace(
                &mut self.last,
                Vec::with_capacity(CHUNK),
            ));
        }
        self.last.push(undo);
    }

    pub(super) fn pop(&mut self) -> Option<DriverUndo> {
        if self.last.is_empty() {
            self.last = self.full.pop()?;
        }
        self.last.pop()
    }

    pub(super) fn settle(&mut self) {
        debug_assert!(self.is_empty());
        if self.full.capacity() > CHUNK {
            self.full = Vec::new();
        }
    }

    pub(super) fn retire(self, arena: &FragmentArena) {
        arena.retire_values(self.full.into_iter().chain([self.last]).flatten());
    }
}
