//! A static container's children have independent lexical scopes. Keep their
//! direct row counts and dependencies in declaration order. Mounted collections
//! hold the rows, so a clean site needs no second copy of its tree.
use super::*;
use alloc::{boxed::Box, collections::BTreeSet};

pub struct Subscriptions {
    cells: Box<BTreeSet<usize>>,
    parts: Box<[Part]>,
}

impl Subscriptions {
    pub fn new(cells: BTreeSet<usize>, siblings: Option<Box<Siblings>>) -> Self {
        Self {
            cells: Box::new(cells),
            parts: siblings
                .map_or_else(Vec::new, |s| s.parts)
                .into_boxed_slice(),
        }
    }

    pub fn reads_any(&self, changed: &BTreeSet<usize>) -> bool {
        !changed.is_disjoint(&self.cells)
    }

    /// Even an unread local must reach its owner for the next event.
    pub fn candidate<V>(
        &self,
        changed: &BTreeSet<usize>,
        writes: &instances::LocalWrites<V>,
    ) -> Box<Siblings> {
        Box::new(Siblings {
            parts: self.parts.to_vec(),
            changed: changed.clone(),
            writes: writes.keys().cloned().collect(),
            ..Siblings::default()
        })
    }

    /// A design change can replace bindings without a graph write.
    pub fn invalidate(&mut self) {
        self.parts = Box::default();
    }
}

impl core::fmt::Debug for Subscriptions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.cells.fmt(f)
    }
}

#[derive(Default)]
pub struct Siblings {
    parts: Vec<Part>,
    stack: Vec<Frame>,
    changed: BTreeSet<usize>,
    writes: Vec<String>,
    disabled: bool,
    reused: bool,
}

struct Frame {
    parents: Vec<Part>,
    earlier: BTreeSet<usize>,
    start: (usize, usize, usize),
    volatile: bool,
}

#[derive(Clone, Default)]
pub(super) struct Part {
    path: Rc<str>,
    reads: Rc<BTreeSet<usize>>,
    pub(super) children: Rc<[Part]>,
    bytes: usize,
    outer: usize,
    pub(super) rows: usize,
    old_rows: usize,
    pub(super) reuse: bool,
    volatile: bool,
}

impl Siblings {
    /// A non-cell input or journal entry must be replayed on the next render.
    pub fn invalidate(&mut self) {
        if let Some(frame) = self.stack.last_mut() {
            frame.volatile = true;
        }
    }

    /// Panel selection needs every node. Retry a partial pass and prevent
    /// a pass with waiting panels from seeding reuse.
    pub fn require_complete(&mut self) -> bool {
        self.parts.clear();
        self.disabled = true;
        core::mem::take(&mut self.reused)
    }

    pub(super) fn retained(&self) -> &[Part] {
        if self.reused {
            &self.parts
        } else {
            &[]
        }
    }

    pub fn begin(
        &mut self,
        index: usize,
        path: &str,
        reads: &mut BTreeSet<usize>,
        start: (usize, usize, usize),
        remaining: usize,
        retain: impl FnOnce(usize) -> bool,
    ) -> Option<usize> {
        if self.disabled {
            return None;
        }
        let fresh = index == self.parts.len();
        if fresh {
            self.parts.push(Part {
                path: path.into(),
                ..Part::default()
            });
        }
        let part = &mut self.parts[index];
        part.old_rows = part.rows;
        // Only static paths split. Stop at the first arm or call, before a
        // key can contain separators. Replay on overflow for the exact trap.
        part.reuse = !fresh
            && !part.volatile
            && part.bytes <= remaining
            && self.changed.is_disjoint(&part.reads)
            && !self.writes.iter().any(|w| {
                w.strip_prefix(path)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', ':']))
            })
            && retain(part.outer);
        if part.reuse {
            self.reused = true;
            reads.extend(part.reads.iter().copied());
            return Some(part.bytes);
        }
        let children = part.children.to_vec();
        self.stack.push(Frame {
            parents: core::mem::replace(&mut self.parts, children),
            earlier: core::mem::take(reads),
            start,
            volatile: false,
        });
        None
    }

    pub fn finish(
        &mut self,
        index: usize,
        reads: &mut BTreeSet<usize>,
        end: (usize, usize, usize),
    ) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let children = core::mem::replace(&mut self.parts, frame.parents);
        let part = &mut self.parts[index];
        part.children = children.into();
        part.reads = Rc::new(core::mem::replace(reads, frame.earlier));
        reads.extend(part.reads.iter().copied());
        part.rows = end.0 - frame.start.0;
        part.bytes = end.1 - frame.start.1;
        part.outer = end.2 - frame.start.2;
        part.volatile = frame.volatile;
        if frame.volatile {
            self.invalidate();
        }
    }
}

#[derive(Default)]
pub(super) struct Replaced {
    pub paths: Vec<String>,
    pub fields: Vec<SlotId>,
}

impl Replaced {
    /// A call can own local state even when it emits no mounted rows.
    pub(super) fn record(&mut self, parts: &[Part]) {
        self.paths.extend(
            parts
                .iter()
                .filter(|p| !p.reuse && p.children.is_empty())
                .map(|p| String::from(&*p.path)),
        );
    }

    /// Only rendered spans need new fields. A split static wrapper stays
    /// mounted, so leave its descendants to their own collection.
    pub(super) fn place<V: Clone>(
        &mut self,
        parts: &[Part],
        turn: &mut Turn<'_>,
        parent: SlotId,
        nodes: &mut [Node<V>],
        previous: &Instances<V>,
        text: fn(&V) -> &str,
    ) -> Result<Vec<SlotId>, CoreFault> {
        let current = turn.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        let (mut before, mut after) = (0usize, 0usize);
        let mut dropped = Vec::new();
        let mut positions = Vec::with_capacity(nodes.len());
        let mut at = self.fields.len();
        for part in parts {
            if !part.reuse {
                let first = dropped.len();
                for at in before..before + part.old_rows {
                    dropped.push(current.order().select_logical(at as u32)?);
                }
                if part.children.is_empty() && previous.has_fields() {
                    self.fields.extend_from_slice(&dropped[first..]);
                }
                for at in after..after + part.rows {
                    positions.push(u32::try_from(at).map_err(|_| CoreFault::IntegerOverflow)?);
                }
            }
            before += part.old_rows;
            after += part.rows;
        }
        if before != current.order().len() as usize || positions.len() != nodes.len() {
            return Err(CoreFault::InvalidPlan);
        }
        while at < self.fields.len() {
            if let Some(children) = turn.collection(self.fields[at]) {
                self.fields.extend(children.iter());
            }
            at += 1;
        }
        let rows = nodes
            .iter_mut()
            .map(|node| take_fields(node, text))
            .collect();
        turn.replace_sites(parent, rows, Some((&dropped, &positions)))?;
        let placed = turn.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        positions
            .into_iter()
            .map(|at| placed.order().select_logical(at))
            .collect()
    }
}
