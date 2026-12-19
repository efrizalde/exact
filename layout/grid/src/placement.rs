#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;
use alloc::collections::BTreeMap;

const CELLS_PER_CHARGE: usize = 64;
pub const MAX_GRID_TRACKS: usize = 4096;

pub(crate) fn track_limit_for(max: usize) -> LayoutRefusal {
    LayoutRefusal::GridTrackLimit { maximum: max }
}

pub(crate) fn track_limit() -> LayoutRefusal {
    track_limit_for(MAX_GRID_TRACKS)
}

fn extent_after(
    first: i64,
    end: i64,
    start: i64,
    span: i64,
    max: usize,
) -> Result<i64, LayoutRefusal> {
    let err = || track_limit_for(max);
    let end = start.checked_add(span).ok_or_else(err)?.max(end);
    let size = end.checked_sub(first.min(start)).ok_or_else(err)?;
    if size > max as i64 {
        return Err(err());
    }
    Ok(end)
}

fn line_index(line: i32, explicit: i64) -> i64 {
    let line = i64::from(line);
    if line < 0 {
        explicit + 1 + line
    } else {
        line - 1
    }
}

fn placement([start, end]: [GridLine; 2], explicit: i64) -> (Option<i64>, i64) {
    use GridLine::*;
    let line = |line| line_index(line, explicit);
    let span = |span: u32| i64::from(span.max(1));
    match (start, end) {
        (Line(a), Line(b)) => {
            let [a, b] = [line(a), line(b)];
            (Some(a.min(b)), (a - b).abs().max(1))
        }
        (Line(a), Span(n)) => (Some(line(a)), span(n)),
        (Span(n), Line(b)) => (Some(line(b) - span(n)), span(n)),
        (Line(a), Auto) => (Some(line(a)), 1),
        (Auto, Line(b)) => (Some(line(b) - 1), 1),
        (Span(n), _) | (_, Span(n)) => (None, span(n)),
        (Auto, Auto) => (None, 1),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Item {
    pub node: NodeKey,
    definite: [Option<i64>; 2],
    start: [i64; 2],
    span: [i64; 2],
}

impl Item {
    pub fn range(self, axis: usize, first: i64) -> core::ops::Range<usize> {
        let start = (self.start[axis] - first) as usize;
        start..start + self.span[axis] as usize
    }
}

#[derive(Clone, Copy)]
struct Candidate {
    start: [i64; 2],
    cell: [i64; 2],
}

impl Candidate {
    fn new(start: [i64; 2]) -> Self {
        Self { start, cell: start }
    }

    fn advance(&mut self, span: [i64; 2]) -> bool {
        self.cell[0] += 1;
        if self.cell[0] == self.start[0] + span[0] {
            self.cell[0] = self.start[0];
            self.cell[1] += 1;
        }
        self.cell[1] == self.start[1] + span[1]
    }
}

enum Phase {
    Gather(usize),
    Sort,
    Start,
    Probe(Candidate),
    Mark(Candidate),
    Placed,
    LockRows(i64),
    ClearOccupancy,
    Done,
}

#[derive(Default)]
struct Occupancy {
    origin: [i64; 2],
    /// Bitset for columns `0..64` relative to `origin[0]`, indexed by `row - origin[1]`.
    narrow: Vec<u64>,
    /// Overflow for columns `>= 64` relative to `origin[0]`.
    wide: BTreeMap<[usize; 2], u64>,
}

impl Occupancy {
    #[inline]
    fn is_set(&self, [column, row]: [i64; 2]) -> bool {
        let c = (column - self.origin[0]) as usize;
        let r = (row - self.origin[1]) as usize;
        if c < 64 {
            self.narrow
                .get(r)
                .is_some_and(|&bits| bits & (1u64 << c) != 0)
        } else {
            self.wide
                .get(&[r, c >> 6])
                .is_some_and(|&bits| bits & (1u64 << (c & 63)) != 0)
        }
    }

    #[inline]
    fn set(&mut self, [column, row]: [i64; 2]) {
        let c = (column - self.origin[0]) as usize;
        let r = (row - self.origin[1]) as usize;
        if c < 64 {
            if r >= self.narrow.len() {
                self.narrow.resize(r + 1, 0);
            }
            self.narrow[r] |= 1u64 << c;
        } else {
            *self.wide.entry([r, c >> 6]).or_default() |= 1u64 << (c & 63);
        }
    }

    fn retire(&mut self, arena: &FragmentArena) {
        self.narrow.clear();
        arena.retire_values(core::mem::take(&mut self.wide));
    }

    fn clear_step(&mut self) -> bool {
        self.narrow.clear();
        self.wide.pop_first().is_none()
    }
}

pub(crate) struct Placement {
    pub items: Vec<Item>,
    pub has_table_cells: bool,
    pub measure_intrinsic_rows: bool,
    pub intrinsic_grid_mode: Option<WritingMode>,
    pub out_of_flow: Vec<NodeKey>,
    explicit: [i64; 2],
    max_tracks: usize,
    pub first: [i64; 2],
    pub end: [i64; 2],
    pub coverage: [Option<BTreeMap<i64, i64>>; 2],
    children: BoxChildren,
    phase: Phase,
    ordered: BTreeMap<(i32, usize), Item>,
    order_zero: Vec<Item>,
    order_zero_cursor: usize,
    queue: [Vec<usize>; 3],
    group: usize,
    index: usize,
    occupied: Occupancy,
    locked_cursor: BTreeMap<i64, i64>,
    dense_cursor: BTreeMap<(Option<i64>, [i64; 2]), [i64; 2]>,
    locked_first: i64,
    max_auto_span: i64,
    minor: usize,
    dense: bool,
    cursor: [i64; 2],
}

impl Placement {
    pub fn retire(&mut self, arena: &FragmentArena) {
        arena.retire_values(core::mem::take(&mut self.ordered));
        self.occupied.retire(arena);
        arena.retire_values(core::mem::take(&mut self.locked_cursor));
        arena.retire_values(core::mem::take(&mut self.dense_cursor));
        for coverage in self.coverage.iter_mut().filter_map(Option::take) {
            arena.retire_values(coverage);
        }
    }

    pub fn new(
        explicit: [usize; 2],
        flow: GridAutoFlow,
        children: BoxChildren,
        capacity: usize,
        track_limit_override: Option<u32>,
    ) -> Result<Self, LayoutRefusal> {
        let max_tracks = track_limit_override.map_or(MAX_GRID_TRACKS, |n| n as usize);
        if explicit.into_iter().any(|count| count > max_tracks) {
            return Err(track_limit_for(max_tracks));
        }
        let minor = usize::from(flow.axis == GridFlowAxis::Column);
        Ok(Self {
            items: Vec::with_capacity(capacity),
            has_table_cells: false,
            measure_intrinsic_rows: false,
            intrinsic_grid_mode: None,
            out_of_flow: Vec::new(),
            explicit: explicit.map(|n| n as i64),
            max_tracks,
            first: [0; 2],
            end: explicit.map(|n| n as i64),
            coverage: Default::default(),
            children,
            phase: Phase::Gather(0),
            ordered: BTreeMap::new(),
            order_zero: Vec::new(),
            order_zero_cursor: 0,
            queue: Default::default(),
            group: 0,
            index: 0,
            occupied: Occupancy::default(),
            locked_cursor: BTreeMap::new(),
            dense_cursor: BTreeMap::new(),
            locked_first: 0,
            max_auto_span: 0,
            minor,
            dense: flow.packing == GridPacking::Dense,
            cursor: [0; 2],
        })
    }

    #[inline]
    fn enqueue_item(&mut self, item: Item, major: usize, minor: usize) {
        let definite = item.definite.map(|p| p.is_some());
        let group = match (definite[major], definite[minor]) {
            (true, true) => 0,
            (true, false) => 1,
            (false, _) => 2,
        };
        self.queue[group].push(self.items.len());
        self.items.push(item);
    }

    /// Absolute placement uses existing grid lines and the padding edges.
    pub fn positioned_lines(&self, axis: usize, [start, end]: [GridLine; 2]) -> [Option<i64>; 2] {
        use GridLine::*;
        let line = |line| line_index(line, self.explicit[axis]);
        let [start, end] = match (start, end) {
            (Line(a), Line(b)) => {
                let [a, b] = [line(a), line(b)];
                [Some(a.min(b)), (a != b).then_some(a.max(b))]
            }
            (Line(a), Span(n)) => [Some(line(a)), Some(line(a) + i64::from(n.max(1)))],
            (Span(n), Line(b)) => [Some(line(b) - i64::from(n.max(1))), Some(line(b))],
            (Line(a), Auto) => [Some(line(a)), None],
            (Auto, Line(b)) => [None, Some(line(b))],
            _ => [None; 2],
        };
        [start, end].map(|line| line.filter(|v| (self.first[axis]..=self.end[axis]).contains(v)))
    }

    pub fn step(&mut self, ctx: &StepContext<'_>) -> Result<bool, LayoutRefusal> {
        let minor = self.minor;
        let major = 1 - minor;
        match self.phase {
            Phase::Gather(i) => {
                let node = match self.children.step(ctx.tree) {
                    Some(Some(node)) => node,
                    Some(None) => return Ok(false),
                    None => {
                        if self.ordered.is_empty() {
                            self.occupied.origin = self.first;
                            self.phase = Phase::Start;
                        } else {
                            self.order_zero = core::mem::take(&mut self.items);
                            self.order_zero_cursor = 0;
                            for q in &mut self.queue {
                                q.clear();
                            }
                            self.items
                                .reserve(self.order_zero.len() + self.ordered.len());
                            self.phase = Phase::Sort;
                        }
                        return Ok(false);
                    }
                };
                self.phase = Phase::Gather(i + 1);
                let style = ctx.tree.style(node);
                if matches!(style.position, Position::Absolute | Position::Fixed) {
                    self.out_of_flow.push(node);
                    return Ok(false);
                }
                if style.display == Display::TableCell && !self.has_table_cells {
                    self.has_table_cells = ctx.tree.style(ctx.node).display == Display::Table;
                }
                if self
                    .intrinsic_grid_mode
                    .is_some_and(|mode| mode.is_vertical() != style.writing.mode.is_vertical())
                    && orthogonal_fit_reads_edges(style, ctx.tree.calc_table())
                {
                    self.measure_intrinsic_rows = true;
                    self.intrinsic_grid_mode = None;
                }
                let axes: [_; 2] = core::array::from_fn(|axis| {
                    placement(style.grid_item.placement[axis], self.explicit[axis])
                });
                let definite = axes.map(|(start, _)| start);
                let span = axes.map(|(_, span)| span);
                for axis in 0..2 {
                    if span[axis] > self.max_tracks as i64 {
                        return Err(track_limit_for(self.max_tracks));
                    }
                    if let Some(start) = definite[axis] {
                        self.end[axis] = extent_after(
                            self.first[axis],
                            self.end[axis],
                            start,
                            span[axis],
                            self.max_tracks,
                        )?;
                        self.first[axis] = self.first[axis].min(start);
                        if axis == minor && definite[major].is_some() {
                            self.locked_first = self.locked_first.min(start);
                        }
                    } else if axis == minor {
                        self.max_auto_span = self.max_auto_span.max(span[axis]);
                    }
                }
                let item = Item {
                    node,
                    definite,
                    start: [0; 2],
                    span,
                };
                if style.order == 0 {
                    self.enqueue_item(item, major, minor);
                } else {
                    self.ordered.insert((style.order, i), item);
                }
            }
            Phase::Sort => {
                let negative = self
                    .ordered
                    .first_key_value()
                    .is_some_and(|(&(ord, _), _)| ord < 0);
                let next = if negative {
                    self.ordered.pop_first().map(|(_, item)| item)
                } else if self.order_zero_cursor < self.order_zero.len() {
                    let item = self.order_zero[self.order_zero_cursor];
                    self.order_zero_cursor += 1;
                    Some(item)
                } else {
                    self.ordered.pop_first().map(|(_, item)| item)
                };
                if let Some(item) = next {
                    self.enqueue_item(item, major, minor);
                } else {
                    self.order_zero = Vec::new();
                    self.occupied.origin = self.first;
                    self.phase = Phase::Start;
                }
            }
            Phase::Start => {
                let Some(&index) = self.queue[self.group].get(self.index) else {
                    if self.group == 2 {
                        self.phase = Phase::ClearOccupancy;
                        return Ok(false);
                    }
                    self.group += 1;
                    self.index = 0;
                    if self.group == 2 {
                        self.end[minor] = extent_after(
                            self.first[minor],
                            self.end[minor],
                            self.first[minor],
                            self.max_auto_span,
                            self.max_tracks,
                        )?;
                        self.cursor = self.first;
                    }
                    return Ok(false);
                };
                let item = self.items[index];
                let mut start = self.first;
                let axes = item.definite;
                match self.group {
                    0 => {
                        let placed = axes.map(Option::unwrap);
                        if self.queue[1].is_empty() && self.queue[2].is_empty() {
                            // No auto-placed items will ever probe occupancy, so skip
                            // cell-by-cell occupancy bitset marking for O(1) definite placement.
                            self.items[index].start = placed;
                            self.phase = Phase::Placed;
                        } else {
                            self.phase = Phase::Mark(Candidate::new(placed));
                        }
                        return Ok(false);
                    }
                    1 => {
                        start[major] = axes[major].unwrap();
                        start[minor] = self.locked_first;
                        if !self.dense {
                            start[minor] = self
                                .locked_cursor
                                .get(&start[major])
                                .copied()
                                .unwrap_or(start[minor]);
                        }
                    }
                    _ => {
                        if self.dense {
                            if let Some(&saved) = self.dense_cursor.get(&(axes[minor], item.span)) {
                                start = saved;
                            } else if let Some(locked) = axes[minor] {
                                if locked < start[minor] {
                                    start[major] += 1;
                                }
                                start[minor] = locked;
                            }
                        } else {
                            start = self.cursor;
                            if let Some(locked) = axes[minor] {
                                if locked < start[minor] {
                                    start[major] += 1;
                                }
                                start[minor] = locked;
                            }
                        }
                    }
                }
                self.phase = Phase::Probe(Candidate::new(start));
            }
            Phase::Probe(candidate) => {
                let item = self.items[self.queue[self.group][self.index]];
                self.phase = self.probe(candidate, item)?;
            }
            Phase::Mark(mut candidate) => {
                let item = &mut self.items[self.queue[self.group][self.index]];
                for _ in 0..CELLS_PER_CHARGE {
                    self.occupied.set(candidate.cell);
                    if candidate.advance(item.span) {
                        item.start = candidate.start;
                        self.phase = Phase::Placed;
                        return Ok(false);
                    }
                }
                self.phase = Phase::Mark(candidate);
            }
            Phase::Placed => {
                let item = self.items[self.queue[self.group][self.index]];
                for axis in 0..2 {
                    self.end[axis] = extent_after(
                        self.first[axis],
                        self.end[axis],
                        item.start[axis],
                        item.span[axis],
                        self.max_tracks,
                    )?;
                    if let Some(coverage) = &mut self.coverage[axis] {
                        let start = item.start[axis];
                        *coverage.entry(start).or_default() += 1;
                        *coverage.entry(start + item.span[axis]).or_default() -= 1;
                    }
                }
                if self.group == 1 && !self.dense {
                    self.phase = Phase::LockRows(item.start[major]);
                    return Ok(false);
                }
                if self.group == 2 {
                    if self.dense {
                        let mut next = item.start;
                        if item.definite[minor].is_some() {
                            next[major] += item.span[major];
                        } else {
                            next[minor] += item.span[minor];
                        }
                        self.dense_cursor
                            .insert((item.definite[minor], item.span), next);
                    } else {
                        self.cursor = item.start;
                    }
                }
                self.index += 1;
                self.phase = Phase::Start;
            }
            Phase::LockRows(row) => {
                let item = self.items[self.queue[self.group][self.index]];
                let end = item.start[minor] + item.span[minor];
                self.locked_cursor
                    .entry(row)
                    .and_modify(|locked| *locked = (*locked).max(end))
                    .or_insert(end);
                if row + 1 == item.start[major] + item.span[major] {
                    self.index += 1;
                    self.phase = Phase::Start;
                } else {
                    self.phase = Phase::LockRows(row + 1);
                }
            }
            Phase::ClearOccupancy => {
                for _ in 0..CELLS_PER_CHARGE {
                    if self.occupied.clear_step()
                        && self.locked_cursor.pop_first().is_none()
                        && self.dense_cursor.pop_first().is_none()
                    {
                        self.phase = Phase::Done;
                        return Ok(true);
                    }
                }
            }
            Phase::Done => return Ok(true),
        }
        Ok(false)
    }

    fn probe(&self, mut candidate: Candidate, item: Item) -> Result<Phase, LayoutRefusal> {
        let minor = self.minor;
        let major = 1 - minor;
        for _ in 0..CELLS_PER_CHARGE {
            if self.group == 2 && candidate.start[minor] + item.span[minor] > self.end[minor] {
                candidate.start[major] += 1;
                candidate.start[minor] = self.first[minor];
                candidate = Candidate::new(candidate.start);
            }
            if candidate.cell == candidate.start {
                for axis in 0..2 {
                    extent_after(
                        self.first[axis],
                        self.end[axis],
                        candidate.start[axis],
                        item.span[axis],
                        self.max_tracks,
                    )?;
                }
            }
            if self.occupied.is_set(candidate.cell) {
                if self.group == 2 && item.definite[minor].is_some() {
                    candidate.start[major] += 1;
                } else {
                    candidate.start[minor] += 1;
                }
                candidate = Candidate::new(candidate.start);
            } else if candidate.advance(item.span) {
                return Ok(Phase::Mark(Candidate::new(candidate.start)));
            }
        }
        Ok(Phase::Probe(candidate))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_occupied_probe_batch_stops_after_64_cells() {
        let mut grid = Placement::new(
            [2_000, 1],
            GridAutoFlow::default(),
            BoxChildren::new(NodeKey::default()),
            1,
            None,
        )
        .unwrap();
        for column in 0..2_000 {
            grid.occupied.set([column, 0]);
        }
        grid.group = 2;
        let item = Item {
            node: NodeKey::default(),
            definite: [None; 2],
            start: [0, 0],
            span: [1, 1],
        };
        let mut candidate = Candidate::new([0, 0]);
        for batch in 1..=16 {
            let Phase::Probe(next) = grid.probe(candidate, item).unwrap() else {
                panic!("the probe ran past the occupied tracks");
            };
            assert_eq!(next.start, [batch * 64, 0]);
            candidate = next;
        }
    }
}
