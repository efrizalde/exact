//! A settled `pages.map(p => p.items).flat()` subscribes to the page cell. A keyed
//! list consumes only the new chunk. Other readers request the complete value lazily.
use crate::{Book, Question};
use alloc::{collections::BTreeMap, vec::Vec};
use core::cell::{OnceCell, RefCell};
use exact_core_eval::{ResourcePart, Trap, ValueSize};
use exact_plan::{
    bytecode::{instructions, page_derive, page_projection, PageProjection, MAX_LIST_STEPS},
    Items, Opcode, Plan, Value,
};

#[cfg(test)]
mod tests;

fn chunk(page: &Value, field: usize) -> Option<&[Value]> {
    let Value::Record(fields) = page else {
        return None;
    };
    let Value::List(items) = fields.get(field)? else {
        return None;
    };
    Some(items.as_slice())
}

pub(crate) struct View {
    flat: PageProjection,
    maximum: Option<usize>,
    value: OnceCell<Value>,
    #[cfg(debug_assertions)]
    reads: core::cell::Cell<usize>,
    // Dropping a materialized prefix visits every element. Charge it to the next full read.
    previous: RefCell<Option<Value>>,
}

impl View {
    fn committed(&self, chunks: &[Value]) -> &Value {
        self.value.get_or_init(|| self.collect_iter(chunks.iter()))
    }

    fn collect_iter<'a>(&self, pages: impl Iterator<Item = &'a Value> + Clone) -> Value {
        #[cfg(debug_assertions)]
        self.reads.set(self.reads.get() + 1);
        self.previous.borrow_mut().take();
        let total: usize = pages
            .clone()
            .map(|page| chunk(page, self.flat.field).expect("checked page").len())
            .sum();
        let mut out = Vec::with_capacity(total);
        for page in pages {
            out.extend_from_slice(chunk(page, self.flat.field).expect("checked page"));
        }
        Value::list(out)
    }
}

/// A draft carries the new cumulative extent. Neither a refused turn nor an
/// unanswered request changes the extent used to validate the next page.
#[derive(Clone)]
pub struct Costs {
    size: ValueSize,
    lengths: Items,
    keys: KeyCharges,
}

/// Page count comes first, then cumulative list lengths in record field order.
pub fn length_index(field: Option<usize>) -> usize {
    field.map_or(0, |i| i + 1)
}

impl Costs {
    fn length(&self, field: usize) -> usize {
        self.lengths[length_index(Some(field))]
            .as_number()
            .expect("page length") as usize
    }
}

impl Question {
    /// The private page cell shares its counts with the draft. Only a full
    /// resource read needs the page records themselves.
    pub fn page_lengths(&self) -> Option<Value> {
        match &self.page_change()?.delta {
            super::Delta::Put { costs, .. } => Some(Value::List(costs.lengths.clone())),
            super::Delta::Clear => Some(Value::list(Vec::new())),
            super::Delta::Keep => None,
        }
    }
}

pub struct Cache {
    views: BTreeMap<usize, View>,
    costs: Option<Costs>,
}

pub(crate) fn group_views(p: &Plan) -> BTreeMap<usize, BTreeMap<usize, View>> {
    let mut grouped: BTreeMap<usize, BTreeMap<usize, View>> = BTreeMap::new();
    for (i, row) in p.derives.iter().enumerate() {
        let Some(flat) = page_derive(p, i) else {
            continue;
        };
        grouped.entry(flat.resource).or_default().insert(
            i,
            View {
                flat,
                maximum: p.list_maximum(row.ty).map(|n| n.get() as usize),
                value: OnceCell::new(),
                #[cfg(debug_assertions)]
                reads: Default::default(),
                previous: RefCell::new(None),
            },
        );
    }
    grouped
}

impl Cache {
    pub(crate) fn new(views: BTreeMap<usize, View>) -> Self {
        Self { views, costs: None }
    }

    pub(super) fn prefix_size(&self, previous: usize) -> ValueSize {
        self.costs
            .as_ref()
            .filter(|_| previous != 0)
            .map_or_else(ValueSize::container, |costs| costs.size)
    }

    pub(super) fn project(
        &self,
        page: &Value,
        previous: usize,
        size: ValueSize,
    ) -> Result<Costs, Trap> {
        let prefix = self.costs.as_ref().filter(|_| previous != 0);
        // Each projected list is a subtree of the page. Its flattened result
        // cannot exceed the aggregate's depth, node count or string bytes.
        let fields = match page {
            Value::Record(fields) => fields.as_slice(),
            _ => &[],
        };
        let mut lengths = Vec::with_capacity(1 + fields.len());
        lengths.push(Value::Number((previous + 1) as f64));
        for (i, field) in fields.iter().enumerate() {
            let old = prefix.map_or(0, |costs| costs.length(i));
            let n = match field {
                Value::List(items) => old + items.len(),
                _ => 0,
            };
            lengths.push(Value::Number(n as f64));
        }
        for view in self.views.values() {
            let flat = &view.flat;
            let n = lengths
                .get(length_index(Some(flat.field)))
                .and_then(Value::as_number)
                .ok_or(Trap::Malformed { pc: flat.pc })? as usize;
            if !within_steps(previous + 1, n) {
                return Err(Trap::IterationLimit { pc: flat.pc });
            }
            if view.maximum.is_some_and(|limit| n > limit) {
                return Err(Trap::ValueTooLarge { pc: flat.pc });
            }
        }
        Ok(Costs {
            size,
            lengths: lengths.into(),
            keys: KeyCharges::default(),
        })
    }

    pub(crate) fn invalidate(&mut self, reset: bool) {
        self.costs = None;
        for view in self.views.values_mut() {
            let old = view.value.take();
            if reset {
                view.previous.get_mut().take();
            } else if old.is_some() {
                *view.previous.get_mut() = old;
            }
        }
    }

    pub(super) fn commit_reads(&mut self, reads: BTreeMap<usize, Value>) {
        for (derive, value) in reads {
            let _ = self.views[&derive].value.set(value);
        }
    }

    pub(crate) fn install(&mut self, costs: Costs) {
        self.costs = Some(costs);
    }

    #[cfg(debug_assertions)]
    pub fn full_reads(&self, derive: usize) -> Option<usize> {
        Some(self.views.get(&derive)?.reads.get())
    }

    pub fn keys(&self) -> Option<&KeyCharges> {
        Some(&self.costs.as_ref()?.keys)
    }

    pub fn committed(&self, derive: usize, pages: &Value) -> Option<&Value> {
        let view = self.views.get(&derive)?;
        let Value::List(chunks) = pages else {
            return None;
        };
        Some(view.committed(chunks))
    }
}

// Map charges one step per page. Flat charges once for each page and each item.
fn within_steps(pages: usize, items: usize) -> bool {
    items + 2 * pages <= MAX_LIST_STEPS as usize
}

pub fn resource_at(local_slots: usize, cell: usize) -> Option<usize> {
    let offset = cell.checked_sub(local_slots)?;
    (offset % 4 == ResourcePart::Value as usize).then_some(offset / 4)
}

/// Read the settled flattened derive without building a second list of whole pages.
pub fn committed(book: &dyn Book, resource: usize, derive: usize) -> Option<&Value> {
    let pages = book.resources().rows.get(resource)?.pages()?;
    let view = pages.projection.views.get(&derive)?;
    Some(view.committed(&pages.chunks))
}

pub(crate) fn read(
    book: &dyn Book,
    local_slots: usize,
    cell: usize,
    derive: usize,
    questions: Option<&BTreeMap<usize, Question>>,
) -> Option<Value> {
    let resource = resource_at(local_slots, cell)?;
    let pages = book.resources().rows.get(resource)?.pages()?;
    let view = pages.projection.views.get(&derive)?;
    if let Some(change) = questions
        .and_then(|q| q.get(&resource))
        .filter(|q| q.list_changed())
        .and_then(Question::page_change)
    {
        // Share a full read within the draft. A refusal discards it with the new page.
        let mut reads = change.projections.borrow_mut();
        return Some(
            reads
                .entry(derive)
                .or_insert_with(|| match &change.delta {
                    super::Delta::Clear => view.collect_iter(core::iter::empty()),
                    super::Delta::Put { index, page, .. } => view
                        .collect_iter(pages.chunks[..*index].iter().chain(core::iter::once(page))),
                    super::Delta::Keep => unreachable!(),
                })
                .clone(),
        );
    }
    Some(view.committed(&pages.chunks).clone())
}

/// Only a page chain remembers prefix charges. An item-local key has the
/// same cost in every occurrence of its region in this generation.
#[derive(Clone, Default)]
pub struct KeyCharges(RefCell<BTreeMap<u32, usize>>);

impl KeyCharges {
    pub fn get(&self, region: u32) -> Option<usize> {
        self.0.borrow().get(&region).copied()
    }

    pub fn record(&self, region: u32, bytes: usize) {
        self.0.borrow_mut().insert(region, bytes);
    }
}

pub struct Landing<'a> {
    pub cell: usize,
    pub keys: &'a KeyCharges,
    pub append: Option<(&'a [Value], usize)>,
}

pub fn landing<'a>(
    book: &dyn Book,
    p: &Plan,
    region: u32,
    questions: &'a BTreeMap<usize, Question>,
    kept: Option<usize>,
) -> Option<Landing<'a>> {
    let body = p.code_at(p.regions.get(region as usize)?.subject);
    let mut code = instructions(&body);
    let first = code.next()?.ok()?;
    let direct = code.next()?.ok()?.op == Opcode::Return && code.next().is_none();
    let (resource, field) = if direct && first.op == Opcode::LoadResource {
        (first.args[0] as usize, None)
    } else {
        let flat = if direct && first.op == Opcode::LoadDerive {
            page_derive(p, first.args[0] as usize)?
        } else {
            page_projection(p, &body)?
        };
        (flat.resource, Some(flat.field))
    };
    let change = questions.get(&resource)?.page_change()?;
    let super::Delta::Put { index, page, costs } = &change.delta else {
        return None;
    };
    let append = kept.and_then(|len| {
        if *index == 0 {
            return None;
        }
        let prefix = book.page_projections(resource)?.costs.as_ref()?;
        let items = if let Some(field) = field {
            let chunk = chunk(page, field)?;
            if len != prefix.length(field) || !within_steps(*index + 1, len + chunk.len()) {
                return None;
            }
            chunk
        } else {
            if len != *index {
                return None;
            }
            core::slice::from_ref(page)
        };
        Some((items, prefix.keys.get(region)?))
    });
    Some(Landing {
        cell: book.cell(resource, ResourcePart::Value),
        keys: &costs.keys,
        append,
    })
}
