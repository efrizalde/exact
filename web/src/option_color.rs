//! Collect the literal strings that can reach a background through state.
use crate::plan::Plan;
use exact_kernel_style::style::theme::Kind;
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{Opcode, StrId, TypeKind};
use std::{collections::BTreeSet, rc::Rc};

pub(crate) type Literals = Option<Rc<BTreeSet<StrId>>>;

fn restored(plan: &Plan, id: u32) -> bool {
    plan.facts
        .visit_restored_slots
        .borrow()
        .binary_search(&id)
        .is_ok()
}

// A root background needs one proven payload. A swatch can instead select
// among checked declarations at runtime, including after visit restoration.
pub(crate) fn payload<'a>(plan: &'a Plan, id: u32) -> Result<Option<&'a str>, String> {
    if plan.type_(plan.slots[id as usize].ty).kind != TypeKind::Option {
        return Ok(None);
    }
    let Some(names) = literals(plan, id).filter(|names| names.len() == 1) else {
        return Ok(None);
    };
    if restored(plan, id) {
        return Err("root background option can be restored by a browser visit; use explicit literal color alternatives".into());
    }
    Ok(names.first().map(|&name| plan.str(name)))
}

pub(crate) fn tokens<'a>(plan: &'a Plan, id: u32) -> impl Iterator<Item = &'a str> {
    let names = if restored(plan, id) {
        None
    } else {
        literals(plan, id)
    };
    plan.theme.iter().filter_map(move |row| {
        (Kind::of(row.kind) == Some(Kind::Color)
            && names.as_ref().is_none_or(|set| set.contains(&row.name)))
        .then(|| plan.str(row.name))
    })
}

fn literals(plan: &Plan, id: u32) -> Literals {
    plan.facts
        .color_literals
        .borrow_mut()
        .entry(id)
        .or_insert_with(|| collect(plan, id).map(Rc::new))
        .clone()
}

fn collect(plan: &Plan, id: u32) -> Option<BTreeSet<StrId>> {
    let slot = plan.slots.get(id as usize)?;
    let ty = plan.type_(slot.ty);
    let optional = ty.kind == TypeKind::Option;
    let payload = if optional { plan.type_(ty.elem?) } else { ty };
    if payload.kind != TypeKind::String
        || slot.owner.is_some()
        || slot.late
        || slot.persist
        || plan.mutations.iter().any(|row| row.slot.0 == id)
    {
        return None;
    }
    let mut names = BTreeSet::new();
    let init = instructions(plan.code(slot.init))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    prove(&init, |op| op.op == Opcode::Return, optional, &mut names)?;
    for action in &plan.actions {
        let ops = instructions(plan.code(action.body))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        prove(
            &ops,
            |op| op.op == Opcode::StoreSlot && op.args[0] == u64::from(id),
            optional,
            &mut names,
        )?;
    }
    Some(names)
}

fn prove(
    ops: &[Instruction],
    end: impl Fn(&Instruction) -> bool,
    optional: bool,
    names: &mut BTreeSet<StrId>,
) -> Option<()> {
    let mut pending: Vec<_> = ops
        .iter()
        .enumerate()
        .filter(|(_, op)| end(op))
        .map(|(index, _)| (index, !optional))
        .collect();
    if pending.is_empty() {
        return Some(());
    }
    let mut before = vec![Vec::new(); ops.len()];
    for (index, op) in ops.iter().enumerate() {
        use Opcode as O;
        if matches!(
            op.op,
            O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter
        ) {
            let target = ops
                .binary_search_by_key(&(op.args[0] as usize), |op| op.pc)
                .ok()?;
            if target <= index {
                return None;
            }
            before[target].push(index);
        }
        if !matches!(op.op, O::Jump | O::Return) && index + 1 < ops.len() {
            before[index + 1].push(index);
        }
    }
    // Work backwards through instructions that leave the stack alone.
    // Every incoming path must produce a literal or an absent option.
    let mut seen = BTreeSet::new();
    while let Some((next, need_payload)) = pending.pop() {
        if !seen.insert((next, need_payload)) {
            continue;
        }
        if before[next].is_empty() {
            return None;
        }
        for &index in &before[next] {
            let op = ops[index];
            match (op.op, need_payload) {
                (Opcode::Jump | Opcode::DropLocal, _) => pending.push((index, need_payload)),
                (Opcode::None, false) => {}
                (Opcode::Some, false) => pending.push((index, true)),
                (Opcode::Str, true) => {
                    names.insert(StrId(op.args[0] as u32));
                }
                _ => return None,
            }
        }
    }
    Some(())
}
