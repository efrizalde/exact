//! Lazy, deduplicated lowering storage for [`super::Forest`].
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use exact_core::keyed::tree::{FieldEntry, FieldRun};
use exact_core_eval::{run, Scope, Step, Trap};
use exact_plan::{BindingsId, Code, NodesId, Opcode, Plan, RegionKind, SlotsId, Value};

use super::components::ComponentScope;
use super::Lower;

pub(super) const LITERAL_BODY: u32 = u32::MAX;

#[inline]
pub(super) fn mark_bit(bits: &mut Vec<u64>, len: usize, idx: usize) -> bool {
    if bits.is_empty() {
        bits.resize(len.div_ceil(64), 0u64);
    }
    let word = &mut bits[idx >> 6];
    let bit = 1u64 << (idx & 63);
    let fresh = (*word & bit) == 0;
    *word |= bit;
    fresh
}

/// Admission and lowering must reach the same nodes, including unmounted fills.
pub(super) fn check_bindings<E: From<&'static str>>(
    p: &Plan,
    tree: &super::Topology,
    scopes: &[ComponentScope],
    check_node: impl Fn(&exact_plan::NodesRow) -> Result<(), E>,
    mut check_field: impl FnMut(&exact_plan::BindingsRow) -> Result<(), E>,
) -> Result<(), E> {
    let (fact_count, fact_slot) = p.bindings.fact_slots();
    let use_facts = fact_count < p.bindings.len();
    let mut checked_facts: Vec<u64> = Vec::new();
    tree.visit_nodes_with_uses(
        |i| {
            let a = p.regions[i as usize].arms;
            a.start..a.start + a.len
        },
        |use_idx| {
            let u = &p.component_uses[use_idx as usize];
            (
                Some(p.component_def(u.def).arm.0),
                scopes[use_idx as usize].slot_arm.map(|a| a.0),
            )
        },
        || E::from("regions.depth"),
        |id| {
            let node = p.node(NodesId(id));
            check_node(&node)?;
            for b in node.bindings.iter() {
                if !use_facts || mark_bit(&mut checked_facts, fact_count, fact_slot(b)) {
                    check_field(&p.binding(b))?;
                }
            }
            Ok(())
        },
    )
}

/// Validate every distinct bytecode body reachable in the forest, including closed arms,
/// without retaining any lowered step vectors or maps after lowering completes.
pub(super) fn validate_bodies(
    template: &super::Template,
    p: &Plan,
    lower: Lower,
) -> Result<(), String> {
    let mut checked_strings: Vec<u64> = Vec::new();
    let mut seen_bodies = exact_plan::code_pool::CodeInterner::new(p);
    let mut validate = |code: Code| -> Result<(), String> {
        if code.len == 6 {
            let bytes = p.code_at(code);
            if let Some((Opcode::Str, id)) = literal(&bytes) {
                let index = id as usize;
                if index < p.strings.len() {
                    if mark_bit(&mut checked_strings, p.strings.len(), index)
                        && lower(&bytes)?.len() != 2
                    {
                        return Err("regions.arm-bindings".into());
                    }
                    return Ok(());
                }
            }
        }
        seen_bodies.get_or_try_insert(code, |bytes| lower(bytes).map(drop))
    };
    check_bindings(
        p,
        &template.tree,
        &template.scopes,
        |_| Ok(()),
        |binding| {
            // Admission checks the literal shape of rows with no runtime reader.
            if !template.unread.is_some_and(|unread| unread(binding)) {
                validate(binding.expr)?;
            }
            Ok::<_, String>(())
        },
    )?;
    for r in &p.regions {
        validate(r.subject)?;
        if r.kind == RegionKind::Each {
            validate(r.key)?;
        }
    }
    for s in &p.slots {
        if s.owner.is_some() {
            validate(s.init)?;
        }
    }
    for caller in &p.component_uses {
        for arg in caller.args.iter() {
            validate(p.arg(arg).expr)?;
        }
    }
    Ok(())
}

/// Inspect the literal without allocating a value or a step vector.
#[inline]
pub(super) fn literal(bytes: &[u8]) -> Option<(Opcode, u64)> {
    const RET: u8 = Opcode::Return as u8;
    match *bytes {
        [op, a, b, c, d, RET] if op == Opcode::Str as u8 => {
            Some((Opcode::Str, u32::from_le_bytes([a, b, c, d]).into()))
        }
        [op, a, b, c, d, e, f, g, h, RET] if op == Opcode::Number as u8 => {
            Some((Opcode::Number, u64::from_le_bytes([a, b, c, d, e, f, g, h])))
        }
        [op, v, RET] if op == Opcode::Bool as u8 => Some((Opcode::Bool, v.into())),
        [op, RET] if op == Opcode::Unit as u8 => Some((Opcode::Unit, 0)),
        [op, RET] if op == Opcode::None as u8 => Some((Opcode::None, 0)),
        _ => None,
    }
}

#[inline]
pub(crate) fn eval_literal(p: &Plan, code: Code) -> Result<Value, Trap> {
    let bad = Trap::Malformed { pc: 0 };
    match literal(&p.code_at(code)) {
        Some((Opcode::Str, id)) => Ok(Value::str(p.strings.get(id as usize).ok_or(bad)?)),
        Some((Opcode::Number, bits)) => Ok(Value::Number(f64::from_bits(bits))),
        Some((Opcode::Bool, v)) => Ok(Value::Bool(v != 0)),
        Some((Opcode::Unit, _)) => Ok(Value::Unit),
        Some((Opcode::None, _)) => Ok(Value::Option(None)),
        _ => Err(bad),
    }
}

/// An executable bytecode unit: either a zero-allocation direct literal or shared lowered steps.
#[derive(Clone)]
pub(crate) enum ExecBody {
    Literal(Code),
    Steps(Rc<[Step]>),
}

impl ExecBody {
    #[inline]
    pub(crate) fn return_pc(&self) -> usize {
        match self {
            Self::Literal(code) => code.len as usize - 1,
            Self::Steps(s) => s.last().map_or(0, |st| st.pc),
        }
    }

    #[inline]
    pub(crate) fn run(&self, p: &Plan, scope: &mut dyn Scope) -> Result<Value, Trap> {
        match self {
            Self::Literal(code) => eval_literal(p, *code),
            Self::Steps(s) => run(s, p, scope),
        }
    }

    #[inline]
    pub(crate) fn run_with(
        &self,
        scratch: &mut exact_core_eval::Scratch,
        p: &Plan,
        scope: &mut dyn Scope,
    ) -> Result<Value, Trap> {
        match self {
            Self::Literal(code) => eval_literal(p, *code),
            Self::Steps(s) => scratch.run(s, p, scope),
        }
    }
}

/// Deduplicated on-demand bytecode lowering table.
pub(super) struct StepArena {
    lower: Lower,
    bodies: Vec<(Code, Rc<[Step]>)>,
    by_span: BTreeMap<(u32, u32), u32>,
    by_hash: BTreeMap<u64, u32>,
}

impl StepArena {
    pub(super) fn new(lower: Lower) -> Self {
        Self {
            lower,
            bodies: Vec::new(),
            by_span: BTreeMap::new(),
            by_hash: BTreeMap::new(),
        }
    }

    pub(super) fn intern(&mut self, p: &Plan, code: Code) -> Result<u32, Trap> {
        let bytes = p.code_at(code);
        if literal(&bytes).is_some() {
            return Ok(LITERAL_BODY);
        }
        let key = (code.offset, code.len);
        if let Some(&id) = self.by_span.get(&key) {
            return Ok(id);
        }
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        if let Some(&id) = self.by_hash.get(&hash) {
            if p.code_at(self.bodies[id as usize].0) == bytes {
                self.by_span.insert(key, id);
                return Ok(id);
            }
        }
        let steps: Rc<[Step]> =
            Rc::from((self.lower)(&bytes).map_err(|_| Trap::Malformed { pc: 0 })?);
        let id = self.bodies.len() as u32;
        self.bodies.push((code, steps));
        self.by_span.insert(key, id);
        self.by_hash.entry(hash).or_insert(id);
        Ok(id)
    }

    pub(super) fn steps(&self, id: u32) -> Option<&Rc<[Step]>> {
        self.bodies.get(id as usize).map(|(_, steps)| steps)
    }

    fn exec(&self, id: u32, code: Code) -> ExecBody {
        match self.steps(id) {
            Some(steps) => ExecBody::Steps(steps.clone()),
            None => ExecBody::Literal(code),
        }
    }

    pub(super) fn program(&mut self, p: &Plan, code: Code) -> Result<ExecBody, Trap> {
        let id = self.intern(p, code)?;
        Ok(self.exec(id, code))
    }
}

impl super::Forest {
    pub(super) fn arm_slots(&self, arm: u32) -> &[(u32, SlotsId)] {
        let start = self.initializers.partition_point(|&(a, _)| a < arm);
        let end = self.initializers.partition_point(|&(a, _)| a <= arm);
        &self.initializers[start..end]
    }

    pub(super) fn initial_slot(
        &self,
        slot: SlotsId,
        p: &Plan,
        scope: &mut dyn Scope,
    ) -> Result<Value, Trap> {
        let body = self.bodies.borrow_mut().program(p, p.slot(slot).init)?;
        let value = body.run(p, scope)?;
        let ty = p.slot(slot).ty;
        if !value.conforms(p, ty) {
            return Err(Trap::SlotValue {
                slot: slot.0 as usize,
                typed: value.typed(p, ty),
            });
        }
        Ok(value)
    }

    pub(super) fn ensure_node(&self, p: &Plan, id: u32) -> Result<FieldRun, Trap> {
        let mut bodies = self.bodies.borrow_mut();
        self.nodes.borrow_mut().resolve(
            id,
            |fields| (self.resolver)(p, id, fields).map_err(|_| Trap::Malformed { pc: 0 }),
            |b| bodies.intern(p, p.binding(b).expr),
        )
    }

    pub(super) fn evaluate_node(
        &self,
        p: &Plan,
        id: u32,
        key: String,
        mut evaluate: impl FnMut(
            FieldEntry<BindingsId>,
            Option<&Rc<[Step]>>,
        ) -> Result<Option<Value>, Trap>,
    ) -> Result<exact_core::keyed::tree::Node<Value>, Trap> {
        let entry = self.ensure_node(p, id)?;
        let bodies = self.bodies.borrow();
        self.nodes
            .borrow()
            .evaluate(entry, id, key, |fe| evaluate(fe, bodies.steps(fe.body)))
    }

    pub(super) fn region_exec(&self, p: &Plan, region: u32) -> Result<crate::Region, Trap> {
        let r = &p.regions[region as usize];
        let mut regions = self.regions.borrow_mut();
        let mut bodies = self.bodies.borrow_mut();
        let entry = regions.get_or_try_insert(region, || {
            let held = match *p.code_at(r.subject) {
                [load, a, b, c, d, end] if end == Opcode::Return as u8 => {
                    let id = u32::from_le_bytes([a, b, c, d]);
                    load == Opcode::LoadSlot as u8
                        || (load == Opcode::LoadDerive as u8
                            && p.derives.get(id as usize).is_some_and(|d| !d.unsettled))
                }
                _ => false,
            };
            let subject = bodies.intern(p, r.subject)?;
            let key = (r.kind == RegionKind::Each)
                .then(|| bodies.intern(p, r.key))
                .transpose()?;
            Ok::<_, Trap>(crate::Region {
                subject,
                key,
                computed: !held,
            })
        })?;
        Ok(crate::Region {
            subject: bodies.exec(entry.subject, r.subject),
            key: entry.key.map(|id| bodies.exec(id, r.key)),
            computed: entry.computed,
        })
    }
}

#[cfg(test)]
mod tests;
