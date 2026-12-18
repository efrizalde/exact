//! Contract text rows at a keyed scene parent.
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use no_std_prelude::*;
pub mod template;
use exact_core_eval::{Scope, Step, Trap};
use exact_plan::{Plan, Value};
struct Region<B = template::ExecBody> {
    subject: B,
    key: Option<B>,
    /// The subject is computed in place, where no slot or derive has refused a number
    /// that is not finite: its NaNs are made the one NaN before its items are retained.
    computed: bool,
}
pub use exact_core::keyed::text::{attach, find, role, views};
pub type Row = exact_core::keyed::text::Row<Value>;
use exact_core::{layout_seam::Constraints, CoreFault, SlotId, Turn};
pub fn mount(turn: &mut Turn<'_>, space: Constraints, rows: Vec<Row>) -> Result<SlotId, CoreFault> {
    exact_core::keyed::text::mount(turn, space, rows, Value::text)
}
pub fn reconcile(turn: &mut Turn<'_>, parent: SlotId, rows: Vec<Row>) -> Result<(), CoreFault> {
    exact_core::keyed::text::reconcile(turn, parent, rows, Value::text)
}
use alloc::collections::{BTreeMap, BTreeSet};
use exact_plan::{Opcode, SlotsId};

// A window subscribes to captured slots even when a component or a fill
// supplies the value before the read reaches the enclosing item.
fn read_slot(
    context: &exact_core::keyed::instances::Context<Value>,
    outer: &mut dyn Scope,
    track_owned: bool,
    id: SlotsId,
    pc: usize,
) -> Result<Value, Trap> {
    let Some(value) = context.render_slot(id.0) else {
        return outer.slot(id, pc);
    };
    if track_owned {
        if let Some(reads) = outer.reads() {
            reads.insert(id.0 as usize);
        }
    }
    Ok(value.clone())
}

pub(crate) struct Item<'a> {
    region: Option<u32>,
    value: Option<&'a Value>,
    index: Option<usize>,
    outer: &'a mut dyn Scope,
    context: exact_core::keyed::instances::Context<Value>,
    initializing: BTreeMap<u32, Value>,
    track_owned: bool,
    track: Option<&'a dyn Fn(template::WindowRead)>,
}
impl<'a> Item<'a> {
    fn inputs(
        context: &exact_core::keyed::instances::Context<Value>,
        outer: &'a mut dyn Scope,
        track: Option<&'a dyn Fn(template::WindowRead)>,
    ) -> Self {
        Self {
            region: None,
            value: None,
            index: None,
            outer,
            context: context.clone(),
            initializing: Default::default(),
            track_owned: true,
            track,
        }
    }

    fn row(outer: &'a mut dyn Scope, region: Option<u32>, value: &'a Value, index: usize) -> Self {
        Self {
            index: Some(index),
            ..Self::branch(outer, region, Some(value))
        }
    }

    fn branch(outer: &'a mut dyn Scope, region: Option<u32>, value: Option<&'a Value>) -> Self {
        Self {
            region,
            value,
            index: None,
            outer,
            context: Default::default(),
            initializing: BTreeMap::new(),
            track_owned: false,
            track: None,
        }
    }

    fn forwards_payload(&self) -> bool {
        if self.region.is_some() {
            return false;
        }
        if let Some(record) = self.track {
            record(template::WindowRead::Enclosing);
        }
        true
    }
}
// Lexical frames resolve props, slots and payloads locally. All other
// dependencies belong to the same outer graph and read set.
macro_rules! forward_reads {
    ($outer:ident) => {
        fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
            self.$outer.derive(id, pc)
        }
        fn resource(
            &mut self,
            index: u32,
            part: exact_core_eval::ResourcePart,
            pc: usize,
        ) -> Result<Value, Trap> {
            self.$outer.resource(index, part, pc)
        }
        fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
            self.$outer.mutation(index, failed, pc)
        }
        fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            self.$outer.resource_failure(index, pc)
        }
        fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
            self.$outer.mutation_failure(index, pc)
        }
        fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
            self.$outer.executable(id)
        }
        fn clock(&mut self) -> Option<f64> {
            self.$outer.clock()
        }
        fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
            self.$outer.routes()
        }
        fn refuse(&mut self, intent: &str, message: &str) {
            self.$outer.refuse(intent, message)
        }
        fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
            self.$outer.reads()
        }
    };
}
pub(crate) use forward_reads;

impl Scope for Item<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let value = match self.context.component_prop(derive) {
            Some(value) => Some(value.clone()),
            None => self.outer.component_prop(plan, derive, pc, depth)?,
        };
        if let (Some(_), Some(record)) = (&value, self.track) {
            record(template::WindowRead::Prop(derive));
        }
        Ok(value)
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some(v) = self.initializing.get(&id.0) {
            return Ok(v.clone());
        }
        read_slot(&self.context, self.outer, self.track_owned, id, pc)
    }
    crate::forward_reads!(outer);
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if self.region.is_none() {
            return self.outer.cut(region);
        }
        if region.is_some() && self.region == region {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.bound(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_none())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.bound(depth - 1, pc)
        }
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.item(depth, pc);
        }
        if depth == 0 {
            self.value
                .filter(|_| self.index.is_some())
                .cloned()
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.item(depth - 1, pc)
        }
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if self.forwards_payload() {
            return self.outer.index(depth, pc);
        }
        if depth == 0 {
            self.index
                .map(|i| Value::Number(i as f64))
                .ok_or(Trap::BadScope { pc, depth })
        } else {
            self.outer.index(depth - 1, pc)
        }
    }
}
// A cached argument or a kept row records its own reads and contributes them to its caller.
fn finish_reads(scope: &mut dyn Scope, prior: Option<BTreeSet<usize>>) -> BTreeSet<usize> {
    let (Some(cells), Some(prior)) = (scope.reads(), prior) else {
        return BTreeSet::new();
    };
    let reads = core::mem::replace(cells, prior);
    cells.extend(&reads);
    reads
}

pub(crate) enum Props {
    Captured(alloc::rc::Rc<[Value]>),
    Lazy {
        args: alloc::rc::Rc<[template::ExecBody]>,
        cache: Vec<Option<(Value, BTreeSet<usize>)>>,
    },
}

/// Lexical frame of one mounted `component_uses` occurrence (`LLP 1243.002` D2):
/// anchors `cut(Some(carrier_region))` to depth 0, resolves `def.props` placeholders
/// from the captured prop values (or by lazily evaluating caller argument expressions in `outer`),
/// and resolves def-local slots from `context` (or `initializing` during first-render slot init).
pub(crate) struct ComponentFrame<'a> {
    pub(crate) carrier_region: u32,
    pub(crate) props_start: u32,
    pub(crate) props: Props,
    pub(crate) context: exact_core::keyed::instances::Context<Value>,
    pub(crate) initializing: BTreeMap<u32, Value>,
    pub(crate) outer: &'a mut dyn Scope,
    pub(crate) track_owned: bool,
}

impl Scope for ComponentFrame<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        let Some(index) = derive.checked_sub(self.props_start) else {
            return self.outer.component_prop(plan, derive, pc, depth);
        };
        let index = index as usize;
        match &mut self.props {
            Props::Captured(values) if index < values.len() => Ok(Some(values[index].clone())),
            Props::Lazy { args, cache } if index < args.len() => {
                // A header, key and row can share the value but subscribe separately.
                if let Some((value, reads)) = &cache[index] {
                    if let Some(cells) = self.outer.reads() {
                        cells.extend(reads);
                    }
                    return Ok(Some(value.clone()));
                }
                if depth >= 64 {
                    return Err(Trap::CallDepth { pc });
                }
                let prior = self.outer.reads().map(core::mem::take);
                let value = match &args[index] {
                    template::ExecBody::Literal(code) => template::eval_literal(plan, *code),
                    template::ExecBody::Steps(steps) => exact_core_eval::run_at_depth(
                        steps,
                        plan,
                        &mut Item::inputs(&self.context, self.outer, None),
                        depth + 1,
                    ),
                };
                let reads = finish_reads(self.outer, prior);
                let value = value?;
                cache[index] = Some((value.clone(), reads));
                Ok(Some(value))
            }
            _ => self.outer.component_prop(plan, derive, pc, depth),
        }
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        if let Some(v) = self.initializing.get(&id.0) {
            return Ok(v.clone());
        }
        read_slot(&self.context, self.outer, self.track_owned, id, pc)
    }
    crate::forward_reads!(outer);
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        if region == Some(self.carrier_region) {
            Some(0)
        } else {
            self.outer.cut(region)?.checked_add(1)
        }
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.bound(depth - 1, pc)
        }
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.item(depth - 1, pc)
        }
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth == 0 {
            Err(Trap::BadScope { pc, depth })
        } else {
            self.outer.index(depth - 1, pc)
        }
    }
}

/// The bytes every row of one candidate materializes, together.
struct Budget(usize);
impl Budget {
    fn usage(
        &self,
        rows: usize,
        hook: &Option<&mut (dyn template::Sole + '_)>,
    ) -> (usize, usize, usize) {
        (
            rows,
            self.0,
            hook.as_deref().map_or(0, template::Sole::outer_bytes),
        )
    }

    fn reuse(
        &mut self,
        scope: &mut dyn Scope,
        position: usize,
        path: &str,
        rows: usize,
        hook: &mut Option<&mut (dyn template::Sole + '_)>,
        guard_unchanged: bool,
    ) -> bool {
        let (parts, reads) = scope.siblings().unwrap();
        let bytes = parts.begin(
            position,
            path,
            reads,
            self.usage(rows, hook),
            exact_plan::strings::MAX_STRING - self.0,
            guard_unchanged,
            |outer| hook.as_deref_mut().is_none_or(|h| h.retain(path, outer)),
        );
        if let Some(bytes) = bytes {
            self.0 += bytes;
        }
        bytes.is_some()
    }

    fn finish(
        &self,
        scope: &mut dyn Scope,
        position: usize,
        rows: usize,
        hook: &Option<&mut (dyn template::Sole + '_)>,
        first_else: bool,
    ) {
        let (parts, reads) = scope.siblings().unwrap();
        parts.finish(position, reads, self.usage(rows, hook), first_else);
    }

    fn charge_pc(&mut self, bytes: usize, pc: usize) -> Result<(), Trap> {
        self.0 = self.0.saturating_add(bytes);
        if self.0 > exact_plan::strings::MAX_STRING {
            return Err(Trap::ValueTooLarge { pc });
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize, body: &[Step]) -> Result<(), Trap> {
        self.charge_pc(bytes, body.last().map_or(0, |s| s.pc))
    }
}
impl Region {
    /// The subject as its items and payload are retained (LLP 1190 C10).
    fn subject(&self, p: &Plan, scope: &mut dyn Scope) -> Result<Value, Trap> {
        let subject = self.subject.run(p, scope)?;
        Ok(if self.computed {
            exact_core_eval::one_nan(subject)
        } else {
            subject
        })
    }
    fn visit(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        (region, path): (u32, &str),
        budget: &mut Budget,
        hook: &mut template::Hook<'_>,
        mut emit: impl FnMut(
            usize,
            String,
            &mut Item<'_>,
            &mut Budget,
            &mut template::Hook<'_>,
        ) -> Result<(), Trap>,
    ) -> Result<(), Trap> {
        let subject = self.subject(p, scope)?;
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let Some(key) = self.key.as_ref() else {
            let (branch, value) = match p.regions[region as usize].kind {
                exact_plan::RegionKind::Match => match &subject {
                    Value::Option(some) => (usize::from(some.is_none()), some.as_deref()),
                    _ => return Err(mismatch),
                },
                _ => (usize::from(!subject.as_bool().ok_or(mismatch)?), None),
            };
            return emit(
                branch,
                template::address(path, &branch.to_string()),
                &mut Item::branch(scope, Some(region), value),
                budget,
                hook,
            );
        };
        let Value::List(items) = subject else {
            return Err(mismatch);
        };
        // Every key is validated before any row is initialized, as the kept rows and the
        // current engine validate them: a later row's refused key is the turn's refusal.
        let mut repeats = BTreeMap::new();
        let mut identities = Vec::with_capacity(items.len());
        let split = hook.is_none() && scope.siblings().is_some();
        for (index, value) in items.iter().enumerate() {
            let mut frame = Item::row(scope, Some(region), value, index);
            let (identity, bytes) = self.identity(key, p, &mut frame, &mut repeats, budget)?;
            if let Some(keep) = hook.as_deref_mut() {
                keep.charge_outer(p, bytes)?;
            }
            identities.push(if split {
                template::address(path, &identity)
            } else {
                identity
            });
        }
        if split {
            let (parts, _) = scope.siblings().unwrap();
            parts.occurrences(&identities, &items, exact_core_eval::equivalent);
        }
        for ((index, value), identity) in items.iter().enumerate().zip(identities) {
            let mut frame = Item::row(scope, Some(region), value, index);
            let prefix = if split {
                identity
            } else {
                template::address(path, &identity)
            };
            emit(0, prefix, &mut frame, budget, hook)?;
        }
        Ok(())
    }
    /// An item's identity among the region's keys: its typed key, numbered from its second
    /// occurrence on, with the bytes the key charges.
    fn identity(
        &self,
        key: &template::ExecBody,
        p: &Plan,
        frame: &mut Item<'_>,
        repeats: &mut BTreeMap<String, usize>,
        budget: &mut Budget,
    ) -> Result<(String, usize), Trap> {
        let (raw, bytes) = self.raw(key, p, frame, budget)?;
        Ok((numbered(typed(key.return_pc(), raw)?, repeats), bytes))
    }
    /// An item's key, with the bytes it charges.
    fn raw(
        &self,
        key: &template::ExecBody,
        p: &Plan,
        frame: &mut dyn Scope,
        budget: &mut Budget,
    ) -> Result<(Value, usize), Trap> {
        let raw = key.run(p, frame)?;
        let bytes = raw.text_len().saturating_add(24);
        budget.charge_pc(bytes, key.return_pc())?;
        Ok((raw, bytes))
    }
    /// Evaluate `occurrences` for a keyed region, emitting `runs: Some(...)` for pure
    /// end-only appends, prepends, or end-trims when every kept key is unique and depends
    /// only on its item. Falls back to the full `keys` walk on any duplicate or general edit.
    fn occurrences_with_runs(
        &self,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
    ) -> Result<template::Occurrences, Trap> {
        let subject = self.subject(p, scope)?;
        let mismatch = Trap::TypeMismatch {
            pc: self.subject.return_pc(),
            op: Opcode::Return,
        };
        let (Value::List(items), Some(key)) = (subject, self.key.as_ref()) else {
            return Err(mismatch);
        };
        if let Some(old_len) = kept.unique_len(false) {
            if old_len > 0
                && items.len() != old_len
                && template::delivered::own_item_only(&p.code_at(p.regions[region as usize].key))
            {
                if let Some(fast) =
                    self.try_end_runs(&items, key, p, scope, region, kept, old_len)?
                {
                    return Ok(fast);
                }
            }
        }
        let mut keyed = Vec::new();
        self.keys_from_items(
            &items,
            key,
            p,
            scope,
            Some(region),
            kept,
            |index, identity, raw, value, bytes, own| {
                keyed.push((
                    index,
                    template::Keyed {
                        identity,
                        key: raw,
                        item: value.clone(),
                        bytes,
                        own,
                    },
                ));
                Ok(())
            },
        )?;
        Ok(template::Occurrences {
            len: items.len(),
            keyed,
            runs: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn append_keys(
        &self,
        suffix: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        old_len: usize,
        mut budget: Budget,
    ) -> Result<Option<template::Occurrences>, Trap> {
        let delta = suffix.len();
        let mut keyed = Vec::with_capacity(delta);
        let mut seen: Option<alloc::collections::BTreeSet<String>> =
            (delta > 8).then(Default::default);

        for (offset, value) in suffix.iter().enumerate() {
            let index = old_len + offset;
            let mut frame = Own {
                frame: Item::row(scope, Some(region), value, index),
                beyond: core::cell::Cell::new(false),
            };
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut budget)?;
            let own = !frame.beyond.get();
            let identity = typed(key.return_pc(), raw.clone())?;
            let dup = kept.identity_index(&identity).is_some()
                || match &mut seen {
                    Some(set) => !set.insert(identity.clone()),
                    None => keyed
                        .iter()
                        .any(|(_, k): &(usize, template::Keyed)| k.identity == identity),
                };
            if dup {
                return Ok(None);
            }
            keyed.push((
                index,
                template::Keyed {
                    identity,
                    key: raw,
                    item: value.clone(),
                    bytes,
                    own,
                },
            ));
        }

        Ok(Some(template::Occurrences {
            len: old_len + delta,
            keyed,
            runs: (delta > 0).then(|| vec![(0, 0, old_len)]),
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn try_end_runs(
        &self,
        items: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: u32,
        kept: &dyn template::Kept,
        old_len: usize,
    ) -> Result<Option<template::Occurrences>, Trap> {
        let new_len = items.len();
        if new_len == 0 {
            return Ok(None);
        }
        let key_pc = key.return_pc();
        if new_len > old_len {
            let delta = new_len - old_len;
            // Pure append: `0..old_len` stand unchanged, `old_len..new_len` are fresh.
            if let Some(first) = kept.stands(0, &items[0]) {
                let mut budget = Budget(0);
                budget.charge_pc(first, key_pc)?;
                let mut all_stand = true;
                for (i, item) in items[1..old_len].iter().enumerate() {
                    let Some(bytes) = kept.stands(i + 1, item) else {
                        all_stand = false;
                        break;
                    };
                    budget.charge_pc(bytes, key_pc)?;
                }
                if all_stand {
                    return self.append_keys(
                        &items[old_len..],
                        key,
                        p,
                        scope,
                        region,
                        kept,
                        old_len,
                        budget,
                    );
                }
            }
            // Pure prepend: `delta..new_len` stand unchanged, `0..delta` are fresh.
            if let Some(first) = kept.stands(0, &items[delta]) {
                let mut kept_bytes = first;
                let mut all_stand = true;
                for (i, item) in items[delta + 1..].iter().enumerate() {
                    let Some(bytes) = kept.stands(i + 1, item) else {
                        all_stand = false;
                        break;
                    };
                    kept_bytes = kept_bytes.saturating_add(bytes);
                }
                if all_stand {
                    let mut budget = Budget(0);
                    let mut keyed = Vec::with_capacity(delta);
                    let mut seen: Option<alloc::collections::BTreeSet<String>> =
                        (delta > 8).then(Default::default);
                    let mut collision = false;
                    for (index, value) in items[..delta].iter().enumerate() {
                        let mut frame = Own {
                            frame: Item::row(scope, Some(region), value, index),
                            beyond: core::cell::Cell::new(false),
                        };
                        let (raw, bytes) = self.raw(key, p, &mut frame, &mut budget)?;
                        let own = !frame.beyond.get();
                        let identity = typed(key_pc, raw.clone())?;
                        let dup = kept.identity_index(&identity).is_some()
                            || match &mut seen {
                                Some(set) => !set.insert(identity.clone()),
                                None => keyed.iter().any(|(_, k): &(usize, template::Keyed)| {
                                    k.identity == identity
                                }),
                            };
                        if dup {
                            collision = true;
                            break;
                        }
                        keyed.push((
                            index,
                            template::Keyed {
                                identity,
                                key: raw,
                                item: value.clone(),
                                bytes,
                                own,
                            },
                        ));
                    }
                    if !collision {
                        budget.charge_pc(kept_bytes, key_pc)?;
                        return Ok(Some(template::Occurrences {
                            len: new_len,
                            keyed,
                            runs: Some(vec![(0, delta, old_len)]),
                        }));
                    }
                }
            }
        } else {
            // Pure pop_back: `0..new_len` stand unchanged.
            if let Some(first) = kept.stands(0, &items[0]) {
                let mut budget = Budget(0);
                budget.charge_pc(first, key_pc)?;
                let mut all_stand = true;
                for (i, item) in items[1..].iter().enumerate() {
                    let Some(bytes) = kept.stands(i + 1, item) else {
                        all_stand = false;
                        break;
                    };
                    budget.charge_pc(bytes, key_pc)?;
                }
                if all_stand {
                    return Ok(Some(template::Occurrences {
                        len: new_len,
                        keyed: Vec::new(),
                        runs: Some(vec![(0, 0, new_len)]),
                    }));
                }
            }
            // Pure pop_front: `delta..old_len` stand unchanged at `0..new_len`.
            let delta = old_len - new_len;
            if let Some(first) = kept.stands(delta, &items[0]) {
                let mut budget = Budget(0);
                budget.charge_pc(first, key_pc)?;
                let mut all_stand = true;
                for (i, item) in items[1..].iter().enumerate() {
                    let Some(bytes) = kept.stands(delta + i + 1, item) else {
                        all_stand = false;
                        break;
                    };
                    budget.charge_pc(bytes, key_pc)?;
                }
                if all_stand {
                    return Ok(Some(template::Occurrences {
                        len: new_len,
                        keyed: Vec::new(),
                        runs: Some(vec![(delta, 0, new_len)]),
                    }));
                }
            }
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn keys_from_items(
        &self,
        items: &[Value],
        key: &template::ExecBody,
        p: &Plan,
        scope: &mut dyn Scope,
        region: Option<u32>,
        kept: &dyn template::Kept,
        mut each: impl FnMut(usize, String, Value, &Value, usize, bool) -> Result<(), Trap>,
    ) -> Result<(), Trap> {
        // The typed keys of the items before the first that differs from the kept order,
        // each the identity kept at its index.
        let mut repeats: Option<BTreeMap<String, usize>> = None;
        let mut budget = Budget(0);
        let key_pc = key.return_pc();
        for (index, value) in items.iter().enumerate() {
            if repeats.is_none() {
                if let Some(bytes) = kept.stands(index, value) {
                    budget.charge_pc(bytes, key_pc)?;
                    continue;
                }
            }
            let mut frame = Own {
                frame: Item::row(scope, region, value, index),
                beyond: core::cell::Cell::new(false),
            };
            // A key is charged as it is read, before its type is checked, as a whole
            // render charges it: a key that crosses the budget and is not a key at all
            // refuses for its size.
            let (raw, bytes) = self.raw(key, p, &mut frame, &mut budget)?;
            let own = !frame.beyond.get();
            let identity = match &mut repeats {
                None => match kept.identity(index, &raw) {
                    Some(identity) => identity,
                    None => {
                        let counts = counted((0..index).map(|before| kept.at(before)));
                        numbered(typed(key_pc, raw.clone())?, repeats.insert(counts))
                    }
                },
                Some(repeats) => numbered(typed(key_pc, raw.clone())?, repeats),
            };
            each(index, identity, raw, value, bytes, own)?;
        }
        Ok(())
    }
}

/// A key's evaluation in its item's frame, noting whether it read anything but its own
/// item and index: a key that did not is a function of them alone.
struct Own<'a> {
    frame: Item<'a>,
    beyond: core::cell::Cell<bool>,
}
impl Own<'_> {
    fn outside(&self) {
        self.beyond.set(true);
    }
}
impl Scope for Own<'_> {
    fn component_prop(
        &mut self,
        plan: &Plan,
        derive: u32,
        pc: usize,
        depth: usize,
    ) -> Result<Option<Value>, Trap> {
        self.outside();
        self.frame.component_prop(plan, derive, pc, depth)
    }
    fn routes(&self) -> Option<&exact_core_eval::routes::Routes> {
        self.outside();
        self.frame.routes()
    }
    fn clock(&mut self) -> Option<f64> {
        self.outside();
        self.frame.clock()
    }
    fn slot(&mut self, id: SlotsId, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.slot(id, pc)
    }
    fn derive(&mut self, id: u32, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.derive(id, pc)
    }
    fn resource(
        &mut self,
        index: u32,
        part: exact_core_eval::ResourcePart,
        pc: usize,
    ) -> Result<Value, Trap> {
        self.outside();
        self.frame.resource(index, part, pc)
    }
    fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>> {
        self.frame.executable(id)
    }
    fn cut(&self, region: Option<u32>) -> Option<u16> {
        self.frame.cut(region)
    }
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.param(index, pc)
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.index(depth, pc)
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.bound(depth, pc)
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        if depth != 0 {
            self.outside();
        }
        self.frame.item(depth, pc)
    }
    fn store(&mut self, slot: SlotsId, value: Value, pc: usize) -> Result<(), Trap> {
        self.outside();
        self.frame.store(slot, value, pc)
    }
    fn demand(
        &mut self,
        resource: usize,
        demand: exact_core_eval::Demand,
        pc: usize,
    ) -> Result<(), Trap> {
        self.outside();
        self.frame.demand(resource, demand, pc)
    }
    fn mutation(&mut self, index: usize, failed: bool, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.mutation(index, failed, pc)
    }
    fn resource_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.resource_failure(index, pc)
    }
    fn mutation_failure(&mut self, index: usize, pc: usize) -> Result<Value, Trap> {
        self.outside();
        self.frame.mutation_failure(index, pc)
    }
    fn send(
        &mut self,
        index: usize,
        source: exact_plan::StrId,
        args: Vec<Value>,
        pc: usize,
    ) -> Result<(), Trap> {
        self.outside();
        self.frame.send(index, source, args, pc)
    }
    fn refuse(&mut self, intent: &str, message: &str) {
        self.outside();
        self.frame.refuse(intent, message)
    }
    fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
        self.outside();
        self.frame.reads()
    }
}

/// The same typed identity indexes a row at render time and locates it on reveal.
pub fn key_identity(raw: &Value) -> Option<String> {
    Some(match raw {
        Value::Number(n) if n.is_finite() => {
            format!("n:{}", exact_num::Shortest(if *n == 0. { 0. } else { *n }))
        }
        Value::Bool(b) => format!("b:{b}"),
        v if v.is_str() => format!("s:{}", v.text()),
        _ => return None,
    })
}

fn typed(pc: usize, raw: Value) -> Result<String, Trap> {
    key_identity(&raw).ok_or_else(|| match raw {
        Value::Number(_) => Trap::NonFiniteKey { pc },
        _ => Trap::TypeMismatch {
            pc,
            op: Opcode::Return,
        },
    })
}

/// The occurrences of each typed key among `identities`, which are a render's in order.
/// A key's first occurrence is its typed text and its later ones are that text numbered
/// from one, so a text's count is one more than its largest number. A typed key begins
/// with its kind, which is never `d`. Identities that number nothing, as nearly all do, are
/// one sorted build.
fn counted<'a>(identities: impl Iterator<Item = &'a str>) -> BTreeMap<String, usize> {
    let mut repeated = Vec::new();
    let first = |identity: &'a str| {
        let numbered = identity
            .strip_prefix('d')
            .and_then(|rest| rest.split_once(':'));
        match numbered.and_then(|(number, text)| Some((number.parse::<usize>().ok()?, text))) {
            Some(later) => {
                repeated.push(later);
                None
            }
            None => Some((identity.to_owned(), 1)),
        }
    };
    let mut counts: BTreeMap<String, usize> = identities.filter_map(first).collect();
    for (number, text) in repeated {
        let count = counts.entry(text.to_owned()).or_insert(0);
        *count = (*count).max(number + 1);
    }
    counts
}

/// A typed key's identity: itself at its first occurrence, numbered after.
fn numbered(text: String, repeats: &mut BTreeMap<String, usize>) -> String {
    let occurrence = repeats.entry(text.clone()).or_insert(0);
    let identity = if *occurrence == 0 {
        text
    } else {
        format!("d{occurrence}:{text}")
    };
    *occurrence += 1;
    identity
}
pub mod mounted;
