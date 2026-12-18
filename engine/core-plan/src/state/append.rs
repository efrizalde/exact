//! A flattened page derive reads the same cell as its resource. A keyed subject
//! may consume its append before an ordinary read would materialize the list.
use super::*;
use exact_core_data::projection;
use exact_core_eval::ResourcePart;
use exact_core_regions::template::{Kept, Occurrences};

pub(super) fn alias(p: &Plan, index: usize) -> Option<SlotsId> {
    let resource = exact_plan::bytecode::page_derive(p, index)?.resource;
    let cell = exact_core_data::cell(p, resource, ResourcePart::Value);
    Some(SlotsId(u32::try_from(cell).ok()?))
}

pub(super) fn lengths(p: &Plan, bytes: &[u8], steps: &mut [Step], deriving: u32) -> bool {
    if p.resource_pages.is_empty() {
        return false;
    }
    let mut patched = false;
    let mut code = exact_plan::bytecode::instructions(bytes).peekable();
    let mut ends = BTreeSet::new();
    for step in steps {
        let Some(Ok(load)) = code.next() else {
            return patched;
        };
        if matches!(load.op, Opcode::Map | Opcode::Filter) {
            ends.insert(load.args[0] as usize);
        }
        if !matches!(load.op, Opcode::LoadDerive | Opcode::LoadResource) {
            continue;
        }
        let Some(Ok(call)) = code.peek() else {
            return patched;
        };
        // In `xs.map(x => rows).length`, the call consumes the map result.
        if call.op != Opcode::Call
            || call.args[0] != exact_plan::Stdlib::Length as u64
            || ends.contains(&call.pc)
        {
            continue;
        }
        let id = load.args[0] as u32;
        let (resource, field) = match load.op {
            Opcode::LoadResource if p.pagination(exact_plan::ResourcesId(id)).is_some() => {
                (id as usize, None)
            }
            // A forward alias must still record the wait in Image::derive.
            Opcode::LoadDerive if id <= deriving => {
                let Some(flat) = exact_plan::bytecode::page_derive(p, id as usize) else {
                    continue;
                };
                (flat.resource, Some(flat.field))
            }
            _ => continue,
        };
        let cell = exact_core_data::cell(p, resource, ResourcePart::Value);
        if let Ok(cell) = u32::try_from(cell) {
            step.projected_length(SlotsId(cell), projection::length_index(field) as u32);
            patched = true;
        }
    }
    patched
}

pub(super) fn committed<'a>(p: &Plan, state: &'a State, id: DerivesId) -> Option<&'a Value> {
    let derived = state.derives.get(id.0 as usize)?.as_ref()?;
    derived.alias?;
    let resource = projection::resource_at(p.slots.len(), derived.slot.0 as usize)?;
    let book = state.data.as_deref()?;
    let cache = book.page_projections(resource)?;
    cache.committed(id.0 as usize, book.aggregate(resource, None)?)
}

pub(super) type Link = fn(
    &rows::Program<'_>,
    &Plan,
    u32,
    &mut dyn Scope,
    &dyn Kept,
) -> Result<Option<Occurrences>, Trap>;

pub(super) fn appended(
    program: &rows::Program<'_>,
    p: &Plan,
    region: u32,
    scope: &mut dyn Scope,
    kept: &dyn Kept,
) -> Result<Option<Occurrences>, Trap> {
    let Some((book, questions)) = program.member_questions else {
        return Ok(None);
    };
    let len = kept.unique_len(true);
    let Some(landing) = projection::landing(book, p, region, questions, len) else {
        return Ok(None);
    };
    if !exact_core_regions::template::delivered::own(&p.code_at(p.regions[region as usize].key)) {
        return Ok(None);
    }
    if let Some(((suffix, bytes), len)) = landing.append.zip(len) {
        let forest = crate::tabs::forest(crate::lists::cells::authored(program.program))?;
        if let Some(found) = forest.appended(region, p, scope, kept, len, bytes, suffix)? {
            if let Some(reads) = scope.reads() {
                reads.insert(landing.cell);
            }
            let total = found
                .keyed
                .iter()
                .fold(bytes, |sum, (_, key)| sum + key.bytes);
            landing.keys.record(region, total);
            return Ok(Some(found));
        }
    }
    // A new head or a remounted subject establishes its own complete key charge.
    let fresh = exact_core_regions::template::Fresh;
    let found = (program.links.occurrences)(program.program, p, region, scope, &fresh)?;
    let total = found.keyed.iter().map(|(_, key)| key.bytes).sum();
    landing.keys.record(region, total);
    Ok(Some(found))
}

impl rows::Program<'_> {
    pub(super) fn occurrences(
        &self,
        p: &Plan,
        region: u32,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
    ) -> Result<Occurrences, Trap> {
        if let Some(append) = self.page_append {
            if let Some(items) = append(self, p, region, scope, kept)? {
                return Ok(items);
            }
        }
        (self.links.occurrences)(self.program, p, region, scope, kept)
    }
}
