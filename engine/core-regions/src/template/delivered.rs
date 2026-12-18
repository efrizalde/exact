//! A keyed region in the turn that delivers its list: the decoder of the reply named the
//! places at which the list differs from the one kept, and the occurrences kept there are the
//! only ones read (LLP 1190 C9.2).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::{Item, Own};
use exact_core_eval::{instruction, ResourcePart};
use exact_plan::{bytes::Reader, Items, Stdlib};

/// The resource a body reads whole, when it does nothing else.
#[inline]
pub fn resource(body: &[u8]) -> Option<u32> {
    const RESOURCE: u8 = Opcode::LoadResource as u8;
    const RETURN: u8 = Opcode::Return as u8;
    match *body {
        [RESOURCE, a, b, c, d, RETURN] => Some(u32::from_le_bytes([a, b, c, d])),
        _ => None,
    }
}

/// Whether a key's body reads nothing but its item and that item's index, whatever the item:
/// each instruction, run in order, computes from those and from the body's constants, and no
/// instruction left out here is one. A route's entry reads the plan's routes and may journal
/// a refusal, and the clock is the session's. Asked when a product's links are made, and by
/// the links that load any plan.
#[inline]
pub fn own(body: &[u8]) -> bool {
    own_with(body, true)
}

/// Whether a key's body reads nothing but its item (not even its index), so shifting an
/// identical item to another position keeps its key and identity unchanged.
#[inline]
pub(crate) fn own_item_only(body: &[u8]) -> bool {
    own_with(body, false)
}

#[inline]
fn own_with(body: &[u8], allow_index: bool) -> bool {
    use Opcode::{
        Add, BindLocal, Bool, Call, Concat, Div, DropLocal, Eq, Field, Ge, Gt, Le, List, LoadIndex,
        LoadItem, LoadLocal, Lt, Mul, Ne, Neg, Not, Number, Pop, Record, Rem, Return, Str, Sub,
        Unit, Unwrap,
    };
    let mut r = Reader::new(body);
    while !r.is_empty() {
        match instruction(&mut r) {
            Ok((LoadItem, [0, ..])) => {}
            Ok((LoadIndex, [0, ..])) if allow_index => {}
            Ok((Call, [call, ..])) if Stdlib::from_wire(call as u8).is_some_and(pure) => {}
            Ok((
                Number
                | Str
                | Unit
                | Bool
                | Add
                | Sub
                | Mul
                | Div
                | Rem
                | Neg
                | Field
                | Concat
                | Eq
                | Ne
                | Lt
                | Le
                | Gt
                | Ge
                | Not
                | Pop
                | Unwrap
                | BindLocal
                | LoadLocal
                | DropLocal
                | Record
                | List
                | Opcode::Some
                | Opcode::None
                | Return,
                _,
            )) => {}
            _ => return false,
        }
    }
    true
}

/// Whether a library entry's answer is its arguments' alone.
#[inline]
fn pure(call: Stdlib) -> bool {
    use Stdlib::*;
    matches!(
        call,
        ToFixed
            | FormatTime
            | ToString
            | Length
            | Range
            | EncodeRouteSegment
            | Join
            | Slice
            | Includes
            | ParseNumber
            | Concat
            | At
            | First
            | Max
            | Trim
            | Min
            | Floor
            | IsEmpty
            | IndexOf
            | Round
            | Ceil
            | StartsWith
            | ReplaceAll
            | EscapeHtml
            | SortBy
            | Split
            | EncodeURIComponent
            | EndsWith
            | Flat
            | Sum
            | ToLowerCase
            | ToUpperCase
            | Sin
            | Cos
            | CalendarDiff
            | FormatDecimal
            | FormatDate
            | FormatNumber
            | FormatDay
    )
}

impl Forest {
    /// [`Self::occurrences`] of a region in a product whose links name, by `from`, the
    /// resource whose delivered list each of some regions matches at its places: from the
    /// places alone where [`Self::at_places`] answers.
    pub fn delivered(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        from: fn(&Plan, u32) -> Option<u32>,
    ) -> Result<Occurrences, Trap> {
        match self.at_places(region, p, scope, kept, from) {
            Some(found) => Ok(found),
            None => self.occurrences(region, p, scope, kept),
        }
    }

    /// The occurrences of a region whose subject is the resource `from` names, read whole, and
    /// whose key is its item's own ([`own`]), in the turn that delivers that resource a list
    /// whose decoder named the places: at every other place the occurrence kept there stands,
    /// and at a named place whose key is the kept one that key's identity and bytes do. `None`
    /// for any other region and turn, none of whose keys has run, and where a key is another
    /// than the kept one: the region is then matched whole, and runs what ran here again.
    fn at_places(
        &self,
        region: u32,
        p: &Plan,
        scope: &mut dyn Scope,
        kept: &dyn Kept,
        from: fn(&Plan, u32) -> Option<u32>,
    ) -> Option<Occurrences> {
        // The landing: the source after those of the plan's mutations, which no instruction
        // reads, holds the delivered list, its places, and what it was decoded against, in
        // the turn that delivers it.
        let Ok(Value::Record(landing)) = scope.mutation(p.mutations.len(), false, 0) else {
            return None;
        };
        let resource = from(p, region)?;
        let Ok(Value::List(items)) = scope.resource(resource, ResourcePart::Value, 0) else {
            return None;
        };
        let reg = self.region_exec(p, region).ok()?;
        let key = reg.key.as_ref()?;
        match &landing[..] {
            [Value::List(reply), Value::List(places), _, _, Value::List(raw_runs)] => {
                let row = &p.regions[region as usize];
                let old_len = kept.unique_len(false)?;
                if !Items::ptr_eq(&items, reply) || !own_item_only(&p.code_at(row.key)) {
                    return None;
                }
                if raw_runs.len() % 3 != 0 {
                    return None;
                }
                let mut runs = Vec::with_capacity(raw_runs.len() / 3);
                let mut covered = 0usize;
                for chunk in raw_runs.chunks_exact(3) {
                    let o = chunk[0].as_number()? as usize;
                    let n = chunk[1].as_number()? as usize;
                    let l = chunk[2].as_number()? as usize;
                    if l == 0 || o + l > old_len || n + l > items.len() {
                        return None;
                    }
                    covered += l;
                    runs.push((o, n, l));
                }
                if covered + places.len() != items.len() {
                    return None;
                }
                let mut keyed = Vec::with_capacity(places.len());
                for place in places.iter() {
                    let index = place.as_number()? as usize;
                    let item = items.get(index)?;
                    let mut frame = Own {
                        frame: Item::row(scope, Some(region), item, index),
                        beyond: Default::default(),
                    };
                    let raw = key.run(p, &mut frame).ok()?;
                    debug_assert!(!frame.beyond.get(), "a key read beyond its item");
                    let identity = crate::typed(key.return_pc(), raw.clone()).ok()?;
                    let collides_survivor = kept.identity_index(&identity).is_some_and(|old_idx| {
                        runs.iter()
                            .any(|&(o, _, l)| old_idx >= o && old_idx < o + l)
                    });
                    if collides_survivor
                        || keyed
                            .iter()
                            .any(|(_, k): &(usize, Keyed)| k.identity == identity)
                    {
                        return None;
                    }
                    keyed.push((
                        index,
                        Keyed {
                            identity,
                            bytes: raw.text_len().saturating_add(24),
                            key: raw,
                            item: item.clone(),
                            own: true,
                        },
                    ));
                }
                Some(Occurrences {
                    len: items.len(),
                    keyed,
                    runs: Some(runs),
                })
            }
            [Value::List(reply), Value::List(places), ..] => {
                if !Items::ptr_eq(&items, reply) || places.is_empty() {
                    return None;
                }
                let mut keyed = Vec::new();
                for place in places.iter() {
                    let index = place.as_number()? as usize;
                    let item = items.get(index)?;
                    if kept.stands(index, item).is_some() {
                        continue;
                    }
                    let mut frame = Own {
                        frame: Item::row(scope, Some(region), item, index),
                        beyond: Default::default(),
                    };
                    let key = key.run(p, &mut frame).ok()?;
                    debug_assert!(!frame.beyond.get(), "a key read beyond its item");
                    let occurrence = Keyed {
                        identity: kept.identity(index, &key)?,
                        bytes: key.text_len().saturating_add(24),
                        key,
                        item: item.clone(),
                        own: true,
                    };
                    keyed.push((index, occurrence));
                }
                let len = items.len();
                Some(Occurrences {
                    len,
                    keyed,
                    runs: None,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
