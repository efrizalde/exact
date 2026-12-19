//! A static container's children have independent lexical scopes. Keep their
//! direct row counts and dependencies in declaration order. Mounted collections
//! hold the rows, so a clean site needs no second copy of its tree.
use super::*;
use alloc::{boxed::Box, collections::BTreeSet};

pub struct Subscriptions<V> {
    cells: Box<BTreeSet<usize>>,
    parts: Box<[Part<V>]>,
}

impl<V: Clone + Default> Subscriptions<V> {
    pub fn new(cells: BTreeSet<usize>, siblings: Option<Box<Siblings<V>>>) -> Self {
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
    pub fn candidate(
        &self,
        changed: &BTreeSet<usize>,
        writes: &instances::LocalWrites<V>,
    ) -> Box<Siblings<V>> {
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

impl<V> core::fmt::Debug for Subscriptions<V> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.cells.fmt(f)
    }
}

#[derive(Default)]
pub struct Siblings<V> {
    parts: Vec<Part<V>>,
    stack: Vec<Frame<V>>,
    changed: BTreeSet<usize>,
    writes: Vec<String>,
    disabled: bool,
    reused: bool,
}

struct Frame<V> {
    parents: Vec<Part<V>>,
    earlier: BTreeSet<usize>,
    start: (usize, usize, usize),
    volatile: bool,
}

#[derive(Clone, Default)]
pub(super) struct Part<V> {
    item: Option<V>,
    first_else: bool,
    path: Rc<str>,
    reads: Rc<BTreeSet<usize>>,
    children: Rc<[Part<V>]>,
    bytes: usize,
    outer: usize,
    pub(super) rows: usize,
    old_rows: usize,
    pub(super) reuse: bool,
    volatile: bool,
}

impl<V: Clone + Default> Siblings<V> {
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

    /// Reuse a row at its current index only when the complete key order
    /// stands. A structural change replaces the entire site, including its
    /// old frame addresses and any zero-width occurrences.
    pub fn occurrences(&mut self, paths: &[String], items: &[V], same: fn(&V, &V) -> bool) {
        if self.disabled {
            return;
        }
        if self.parts.len() != paths.len()
            || self
                .parts
                .iter()
                .zip(paths)
                .any(|(p, path)| &*p.path != path)
        {
            self.parts = paths
                .iter()
                .map(|path| Part {
                    path: path.as_str().into(),
                    ..Part::default()
                })
                .collect();
        }
        for (part, item) in self.parts.iter_mut().zip(items) {
            if !part.item.as_ref().is_some_and(|old| same(old, item)) {
                part.item = Some(item.clone());
                part.volatile = true;
            }
        }
    }

    pub fn guard_reads(&self, index: usize) -> Option<Rc<BTreeSet<usize>>> {
        let row = self.parts.get(index)?;
        (row.first_else && !row.volatile && !self.changed.is_disjoint(&row.reads))
            .then(|| row.reads.clone())
    }

    pub fn begin(
        &mut self,
        index: usize,
        path: &str,
        reads: &mut BTreeSet<usize>,
        start: (usize, usize, usize),
        remaining: usize,
        guard_unchanged: bool,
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
        // A keyed prefix includes the full length-delimited identity.
        // Replay on overflow so the binding that exceeds the limit reports it.
        part.reuse = !fresh
            && !part.volatile
            && part.bytes <= remaining
            && (guard_unchanged || self.changed.is_disjoint(&part.reads))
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
        first_else: bool,
    ) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let children = core::mem::replace(&mut self.parts, frame.parents);
        let part = &mut self.parts[index];
        part.first_else = first_else;
        part.children = children.into();
        part.reads = Rc::new(core::mem::replace(reads, frame.earlier));
        reads.extend(part.reads.iter().copied());
        part.rows = if part.is_loop() {
            part.children.iter().map(|row| row.rows).sum()
        } else {
            end.0 - frame.start.0
        };
        part.bytes = end.1 - frame.start.1;
        part.outer = end.2 - frame.start.2;
        part.volatile = frame.volatile;
        if frame.volatile {
            self.invalidate();
        }
    }
}

impl<V> Siblings<V> {
    pub(super) fn retained(&self) -> &[Part<V>] {
        if self.reused {
            &self.parts
        } else {
            &[]
        }
    }
}

impl<V> Part<V> {
    fn is_loop(&self) -> bool {
        self.children
            .first()
            .is_some_and(|child| child.item.is_some())
    }

    pub(super) fn below(&self) -> &[Self] {
        if self.is_loop() {
            &[]
        } else {
            &self.children
        }
    }
}

/// Keyed occurrences place rows in the same collection as the site.
/// A static wrapper places its children one level below.
pub(super) fn spans<V>(parts: &[Part<V>]) -> impl Iterator<Item = &Part<V>> {
    parts.iter().flat_map(|part| {
        if !part.reuse && part.is_loop() && part.children.iter().any(|row| row.reuse) {
            &*part.children
        } else {
            core::slice::from_ref(part)
        }
    })
}

#[derive(Default)]
pub(super) struct Replaced {
    pub paths: Vec<String>,
    pub fields: Vec<SlotId>,
}

impl Replaced {
    /// A call can own local state even when it emits no mounted rows.
    pub(super) fn record<V>(&mut self, parts: &[Part<V>]) {
        self.paths.extend(
            spans(parts)
                .filter(|p| !p.reuse && p.below().is_empty())
                .map(|p| String::from(&*p.path)),
        );
    }

    /// Only rendered spans need new fields. A split static wrapper stays
    /// mounted, so leave its descendants to their own collection.
    pub(super) fn place<V: Clone>(
        &mut self,
        parts: &[Part<V>],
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
        for part in spans(parts) {
            if !part.reuse {
                let first = dropped.len();
                for at in before..before + part.old_rows {
                    dropped.push(current.order().select_logical(at as u32)?);
                }
                if part.below().is_empty() && previous.has_fields() {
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
