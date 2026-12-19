//! A sweep visits root derives, declared resources, then the member rows that
//! existed at its start. Each read is of a value settled in this turn.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Row {
    Derive(usize),
    Resource(usize),
    Member,
}

impl<
        const SENDS: bool,
        const CALLS: bool,
        const MEMBERS: bool,
        const PAGINATED: bool,
        const F: usize,
    > Data<SENDS, CALLS, MEMBERS, PAGINATED, F>
{
    fn producer<'a>(
        &self,
        plan: &Plan,
        cell: usize,
        roots: &dyn Fn(usize) -> Option<RootReads<'a>>,
    ) -> Option<(usize, Row)> {
        let offset = cell.checked_sub(self.local_slots)?;
        let scalar_end = self.resources.len() * 4;
        let pages_end = if PAGINATED {
            scalar_end + plan.resource_pages.len() * PAGE_CELLS
        } else {
            scalar_end
        };
        let index = if offset < scalar_end {
            offset / 4
        } else if offset < pages_end {
            plan.resource_pages[(offset - scalar_end) / PAGE_CELLS]
                .resource
                .0 as usize
        } else if let Some(&index) = self.failure_readers.get(offset - pages_end) {
            index
        } else {
            let start = pages_end + self.failure_readers.len() + plan.mutations.len() * 2;
            // From here on a cell is a derive's or one that no root binding reads, such as a
            // landing's: the map below names the derives.
            if offset < start {
                return None;
            }
            let derives = self.derive_cells.get_or_init(|| {
                (0..)
                    .map_while(roots)
                    .enumerate()
                    .filter_map(|(binding, root)| {
                        root.derive.map(|(cell, index)| (cell, (index, binding)))
                    })
                    .collect()
            });
            let &(index, binding) = derives.get(&cell)?;
            return Some((binding, Row::Derive(index)));
        };
        Some((self.resources[index].binding, Row::Resource(index)))
    }
}

pub(super) fn order<
    'a,
    const SENDS: bool,
    const CALLS: bool,
    const MEMBERS: bool,
    const PAGINATED: bool,
    const F: usize,
>(
    data: &Data<SENDS, CALLS, MEMBERS, PAGINATED, F>,
    plan: &Plan,
    edits: &mut [(usize, Box<Edit>)],
    roots: &dyn Fn(usize) -> Option<RootReads<'a>>,
) {
    let appends = |live: &Live| live.by_id.len() > live.ordinals.len();
    let mut adding = edits.iter().filter(|(_, edit)| appends(&edit.live));
    if adding.clone().nth(1).is_none()
        || !adding.any(|(_, edit)| {
            edit.live
                .join_reads
                .iter()
                .any(|&c| data.producer(plan, c, roots).is_some())
        })
    {
        return;
    }
    let reads = |i| roots(i).expect("root binding");
    let mut needed: Vec<_> = edits
        .iter()
        .filter(|(_, edit)| appends(&edit.live))
        .map(|(i, _)| (data.resources[*i].binding, Row::Resource(*i)))
        .collect();
    let candidates: BTreeMap<_, _> = edits.iter().map(|(i, e)| (*i, &e.live)).collect();
    let mut bindings = BTreeMap::new();
    while let Some((binding, row)) = needed.pop() {
        if bindings.insert(binding, row).is_none() {
            needed.extend(
                reads(binding)
                    .cells
                    .iter()
                    .filter_map(|&cell| data.producer(plan, cell, roots)),
            );
        }
    }
    // Binding order is topological even when declaration order is not.
    let mut settled = BTreeMap::new();
    let mut joins = BTreeMap::new();
    for (binding, row) in bindings {
        let earliest = |inputs: &BTreeSet<usize>, at| {
            inputs
                .iter()
                .filter_map(|&cell| data.producer(plan, cell, roots))
                .map(|(source, position)| settled[&source] + usize::from(position >= at))
                .max()
                .unwrap_or(0)
        };
        let all = reads(binding);
        let family = match row {
            Row::Resource(index) => data.resources[index].family().map(|f| (index, f)),
            _ => None,
        };
        let sweep = if let Some((index, family)) = family {
            let live = candidates.get(&index).copied().unwrap_or(&family.live);
            let join = earliest(&live.join_reads, row);
            joins.insert(index, join);
            // An appended row first runs next sweep. The aggregate first runs
            // after every listed member, including when the list is empty.
            (join + usize::from(appends(live))).max(earliest(all.cells, Row::Member)) + 1
        } else {
            earliest(all.cells, row).max(usize::from(all.after_alias))
        };
        settled.insert(binding, sweep);
    }
    edits.sort_unstable_by_key(|(index, _)| (joins.get(index).copied().unwrap_or(0), *index));
}
