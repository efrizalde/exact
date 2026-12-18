//! Each operand owns its link in the input's intrusive reader list. Unlinking an
//! operand touches at most its two neighbours, regardless of the input's fanout.
use super::*;

#[derive(Clone, Copy)]
struct Port(core::num::NonZeroUsize);
impl Port {
    // Each live reader has two input positions. Its index in Vec<Cell> is
    // small enough to double, and zero leaves room for a missing link.
    fn new(reader: CellId, index: usize) -> Self {
        debug_assert!(index < 2);
        Self(core::num::NonZeroUsize::new(2 * reader.0 + index + 1).unwrap())
    }
    fn reader(self) -> CellId {
        CellId((self.0.get() - 1) / 2)
    }
    fn index(self) -> usize {
        (self.0.get() - 1) % 2
    }
}
#[derive(Clone, Copy)]
struct Edge {
    input: CellId,
    prev: Option<Port>,
    next: Option<Port>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Links {
    head: Option<Port>,
    inputs: [Option<Edge>; 2],
    // Roots and unconditional operands of readers with a proven live path.
    pub proven: usize,
}

impl CellState {
    pub(super) fn rooted(&self) -> bool {
        self.roots.iter().any(|&count| count != 0)
    }
    pub(super) fn unused(&self) -> bool {
        self.links.head.is_none() && !self.rooted()
    }
}

impl DemandGraph {
    fn edge(&self, port: Port) -> Result<Edge, CoreFault> {
        self.get(port.reader())?
            .state
            .links
            .inputs
            .get(port.index())
            .copied()
            .flatten()
            .ok_or(CoreFault::InvalidPlan)
    }

    fn proof(&mut self, id: CellId, add: bool, journal: &mut TxnJournal) -> Result<(), CoreFault> {
        let mut next = Some(id);
        while let Some(id) = next {
            let links = &mut self.edit(id, journal)?.links;
            let count = links.proven;
            links.proven = if add {
                count.checked_add(1)
            } else {
                count.checked_sub(1)
            }
            .ok_or(CoreFault::IntegerOverflow)?;
            if (count == 0) == (links.proven == 0) {
                break;
            }
            next = links.inputs[0].map(|edge| edge.input);
        }
        Ok(())
    }

    pub(super) fn root(
        &mut self,
        id: CellId,
        kind: RootKind,
        add: bool,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let count = &mut self.edit(id, journal)?.roots[kind as usize];
        *count = if add {
            count.checked_add(1)
        } else {
            count.checked_sub(1)
        }
        .ok_or(CoreFault::InvalidPlan)?;
        self.proof(id, add, journal)
    }

    fn neighbour(&mut self, port: Port, journal: &mut TxnJournal) -> Result<&mut Edge, CoreFault> {
        self.edit(port.reader(), journal)?
            .links
            .inputs
            .get_mut(port.index())
            .and_then(Option::as_mut)
            .ok_or(CoreFault::InvalidPlan)
    }

    fn link(
        &mut self,
        port: Port,
        input: CellId,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let head = self.get(input)?.state.links.head;
        *self
            .edit(port.reader(), journal)?
            .links
            .inputs
            .get_mut(port.index())
            .ok_or(CoreFault::InvalidPlan)? = Some(Edge {
            input,
            prev: None,
            next: head,
        });
        if let Some(old) = head {
            self.neighbour(old, journal)?.prev = Some(port);
        }
        self.edit(input, journal)?.links.head = Some(port);
        if self.get(port.reader())?.state.links.proven != 0 && port.index() == 0 {
            self.proof(input, true, journal)?;
        }
        Ok(())
    }

    fn unlink(&mut self, port: Port, journal: &mut TxnJournal) -> Result<CellId, CoreFault> {
        let edge = self.edge(port)?;
        if let Some(prev) = edge.prev {
            self.neighbour(prev, journal)?.next = edge.next;
        } else {
            self.edit(edge.input, journal)?.links.head = edge.next;
        }
        if let Some(next) = edge.next {
            self.neighbour(next, journal)?.prev = edge.prev;
        }
        *self
            .edit(port.reader(), journal)?
            .links
            .inputs
            .get_mut(port.index())
            .ok_or(CoreFault::InvalidPlan)? = None;
        if self.get(port.reader())?.state.links.proven != 0 && port.index() == 0 {
            self.proof(edge.input, false, journal)?;
        }
        #[cfg(debug_assertions)]
        {
            self.counters.retired_edges += 1;
        }
        Ok(edge.input)
    }

    fn retire(&mut self, id: CellId, journal: &mut TxnJournal) -> Result<(), CoreFault> {
        let mut work = Vec::new();
        push(&mut work, id)?;
        while let Some(id) = work.pop() {
            let cell = self.get(id)?;
            if cell.expr.is_none() || !cell.state.unused() {
                continue;
            }
            let inputs = cell.state.links.inputs;
            self.edit(id, journal)?.committed = None;
            for (index, edge) in inputs.into_iter().enumerate() {
                if edge.is_some() {
                    let input = self.unlink(Port::new(id, index), journal)?;
                    push(&mut work, input)?;
                }
            }
        }
        Ok(())
    }
}

impl DemandTurn {
    fn known_live(&self, graph: &DemandGraph, id: CellId) -> Option<bool> {
        let cell = graph.cells.get(id.0)?;
        if cell.state.links.proven != 0 {
            Some(true)
        } else {
            cell.live
                .filter(|(r, _)| *r == self.revision)
                .map(|(_, live)| live)
        }
    }

    /// One live reader suffices. Prove a guarded path from its root inward
    /// before testing equality here, even when this cell has many readers.
    pub(super) fn live(&mut self, graph: &mut DemandGraph, id: CellId) -> Result<bool, CoreFault> {
        if let Some(live) = self.known_live(graph, id) {
            return Ok(live);
        }
        // Reverse paths belong to the last committed DAG. Walking one is
        // scheduler work and does not consume the evaluator's call depth.
        self.traversal = self
            .traversal
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;
        let visiting = (self.stamp, self.traversal);
        graph
            .cells
            .get_mut(id.0)
            .ok_or(CoreFault::OutOfBounds)?
            .visiting = visiting;
        let mut path = Vec::new();
        push(&mut path, (id, graph.get(id)?.state.links.head))?;
        loop {
            let (cell, next) = path.last_mut().ok_or(CoreFault::InvalidPlan)?;
            let mut live = false;
            if let Some(port) = *next {
                let Some(reader_live) = self.known_live(graph, port.reader()) else {
                    let reader = graph
                        .cells
                        .get_mut(port.reader().0)
                        .ok_or(CoreFault::OutOfBounds)?;
                    if reader.visiting == visiting {
                        return Err(CoreFault::CycleDetected);
                    }
                    reader.visiting = visiting;
                    push(&mut path, (port.reader(), reader.state.links.head))?;
                    continue;
                };
                if reader_live {
                    live = if port.index() == 0 {
                        true
                    } else {
                        let expr = graph
                            .get(port.reader())?
                            .expr
                            .ok_or(CoreFault::InvalidPlan)?;
                        if expr.guarded() {
                            #[cfg(debug_assertions)]
                            {
                                graph.counters.guard_rechecks += 1;
                            }
                        }
                        let first = self.pull(
                            graph,
                            expr.first(),
                            0,
                            #[cfg(debug_assertions)]
                            true,
                        )?;
                        expr.second(first.value)? == Some(*cell)
                    };
                }
                if !live {
                    *next = graph.edge(port)?.next;
                    continue;
                }
            }
            graph.cells[cell.0].live = Some((self.revision, live));
            path.pop();
            if path.is_empty() {
                return Ok(live);
            }
        }
    }

    pub(super) fn mark(&mut self, graph: &mut DemandGraph, id: CellId) -> Result<(), CoreFault> {
        let cell = &mut graph.cells[id.0];
        if cell.frontier != self.revision {
            push(&mut self.frontier, id)?;
            cell.frontier = self.revision;
            #[cfg(debug_assertions)]
            {
                graph.counters.frontier_marks += 1;
            }
        }
        Ok(())
    }

    pub(super) fn readers(&mut self, graph: &mut DemandGraph, id: CellId) -> Result<(), CoreFault> {
        let mut port = graph.cells[id.0].state.links.head;
        while let Some(p) = port {
            self.mark(graph, p.reader())?;
            port = graph.edge(p)?.next;
        }
        Ok(())
    }

    /// Remove obsolete links before installing the final DAG. An old operand
    /// can become a reader of its old caller when a guard changes direction.
    pub(super) fn reconcile(
        &self,
        graph: &mut DemandGraph,
        journal: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let mut detached = Vec::new();
        for c in self
            .candidates
            .iter()
            .filter(|c| c.verified == self.revision)
        {
            let reads = c.memo.ok_or(CoreFault::InvalidPlan)?.reads;
            for (index, (edge, read)) in graph
                .get(c.id)?
                .state
                .links
                .inputs
                .into_iter()
                .zip(reads)
                .enumerate()
            {
                if edge.is_some_and(|e| Some(e.input) != read.map(|r| r.id)) {
                    let input = graph.unlink(Port::new(c.id, index), journal)?;
                    push(&mut detached, input)?;
                }
            }
        }
        for c in self
            .candidates
            .iter()
            .filter(|c| c.verified == self.revision)
        {
            let memo = c.memo.ok_or(CoreFault::InvalidPlan)?;
            for (index, read) in memo.reads.into_iter().enumerate() {
                let Some(read) = read else { continue };
                if graph
                    .get(c.id)?
                    .state
                    .links
                    .inputs
                    .get(index)
                    .ok_or(CoreFault::InvalidPlan)?
                    .is_none()
                {
                    graph.link(Port::new(c.id, index), read.id, journal)?;
                }
            }
        }
        for id in detached.into_iter().chain(self.released.iter().copied()) {
            graph.retire(id, journal)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn either_operand_and_an_empty_link_each_fit_one_word() {
        assert_eq!(
            core::mem::size_of::<Option<Port>>(),
            core::mem::size_of::<usize>()
        );
        for reader in [
            0,
            1,
            65_535,
            isize::MAX as usize / core::mem::size_of::<Cell>(),
        ] {
            for index in 0..2 {
                let port = Port::new(CellId(reader), index);
                assert_eq!((port.reader(), port.index()), (CellId(reader), index));
            }
        }
    }

    #[test]
    fn live_detects_reverse_cycles_and_can_retry_after_repair() {
        let mut s = crate::CoreSession::new(1);
        let a = s.derive(Expr::Read(CellId(1))).unwrap();
        let b = s.derive(Expr::Read(a)).unwrap();
        let mut turn = DemandTurn::new(Revision(1), DedupStamp(1));
        s.scratch.journal.begin(turn.stamp);
        for (reader, input) in [(a, b), (b, a)] {
            s.demand
                .link(Port::new(reader, 0), input, &mut s.scratch.journal)
                .unwrap();
        }
        assert_eq!(turn.live(&mut s.demand, a), Err(CoreFault::CycleDetected));
        s.demand
            .unlink(Port::new(b, 0), &mut s.scratch.journal)
            .unwrap();
        assert_eq!(turn.live(&mut s.demand, a), Ok(false));
    }
}
