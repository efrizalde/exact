//! The lowerer emits sorted, unconditional names and one NativeProps
//! instruction. Only the gesture declaration may own input (LLP 1231.000 D27).
use super::*;
use exact_plan::{bytecode::instructions, Opcode as Op};
use std::collections::BTreeMap;

// Keep a literal's instruction address. Two branches spelling the same
// string still cannot manufacture an unconditional key.
type Stack = Vec<Option<(usize, exact_plan::StrId)>>;

fn join(stack: &mut Stack, other: &Stack) -> Option<()> {
    if stack.len() != other.len() {
        return None;
    }
    for (left, right) in stack.iter_mut().zip(other) {
        if left != right {
            *left = None
        }
    }
    Some(())
}

fn reserved(key: &str) -> bool {
    matches!(key.split('-').next(), Some("exact" | "bitmap" | "symbol"))
}

pub(super) fn passive(plan: &Plan, expr: exact_plan::Code) -> Option<()> {
    let mut branches = BTreeMap::<usize, Stack>::new();
    let mut current = Some(Stack::new());
    let mut ops = instructions(plan.code(expr));
    // Bound the total stack entries copied at conditional splits.
    let mut budget = 65_536usize;
    while let Some(step) = ops.next() {
        let step = step.ok()?;
        if let Some(incoming) = branches.remove(&step.pc) {
            if let Some(stack) = current.as_mut() {
                join(stack, &incoming)?;
            } else {
                current = Some(incoming);
            }
        }
        let stack = current.as_mut()?;
        let arg = step.args[0] as usize;
        match step.op {
            Op::NativeProps => {
                if !branches.is_empty()
                    || arg == 0
                    || stack.len() != arg.checked_mul(2)?
                    || ops.next()?.ok()?.op != Op::Return
                    || ops.next().is_some()
                {
                    return None;
                }
                let mut last = "";
                for key in stack.iter().step_by(2) {
                    let name = plan.str((*key)?.1);
                    if name <= last || reserved(name) {
                        return None;
                    }
                    last = name;
                }
                return Some(());
            }
            Op::Jump | Op::JumpIfFalse => {
                if arg <= step.pc {
                    return None;
                }
                if step.op == Op::JumpIfFalse {
                    stack.pop()?;
                }
                budget = budget.checked_sub(stack.len() + 1)?;
                if let Some(other) = branches.get_mut(&arg) {
                    join(other, stack)?
                } else {
                    branches.insert(arg, stack.clone());
                }
                if step.op == Op::Jump {
                    current = None
                }
            }
            Op::Str => stack.push(Some((step.pc, exact_plan::StrId(arg as u32)))),
            Op::Pop | Op::BindLocal => {
                stack.pop()?;
            }
            Op::DropLocal => {}
            op => {
                let consumed = match op {
                    Op::Number
                    | Op::Bool
                    | Op::None
                    | Op::Unit
                    | Op::LoadItem
                    | Op::LoadIndex
                    | Op::LoadSlot
                    | Op::LoadDerive
                    | Op::LoadBound
                    | Op::LoadLocal
                    | Op::LoadResource
                    | Op::LoadParam => 0,
                    Op::Field | Op::Some | Op::Unwrap | Op::Not | Op::Neg => 1,
                    Op::Add
                    | Op::Sub
                    | Op::Mul
                    | Op::Div
                    | Op::Rem
                    | Op::Eq
                    | Op::Ne
                    | Op::Lt
                    | Op::Le
                    | Op::Gt
                    | Op::Ge
                    | Op::Concat => 2,
                    Op::Call => exact_plan::Stdlib::from_wire(arg as u8)?.arity(),
                    _ => return None,
                };
                stack.truncate(stack.len().checked_sub(consumed)?);
                stack.push(None);
            }
        }
    }
    None
}

pub fn check_dataset(data: &str, gesture: bool) -> Result<(), String> {
    check_dataset_for::<true>(data, gesture)
}

pub fn check_dataset_for<const MOTION: bool>(data: &str, gesture: bool) -> Result<(), String> {
    if MOTION && gesture && gesture_spec(data).is_some() {
        return Ok(());
    }
    if !gesture
        && serde_json::from_str::<BTreeMap<String, String>>(data)
            .is_ok_and(|entries| !entries.keys().any(|key| reserved(key)))
    {
        return Ok(());
    }
    Err("Linux dataset does not match the declared gesture".into())
}

#[test]
fn seeded_key_position_survives_both_paths_or_neither() {
    use exact_plan::{asm::Asm, builder::PlanBuilder};
    let mut builder = PlanBuilder::new(0, 0);
    let name = builder.str("note");
    let gesture = builder.str("exact-gesture");
    for key in [false, true] {
        let mut asm = Asm::new();
        let other = asm.label();
        let end = asm.label();
        if !key {
            asm.str(name);
        }
        asm.bool(true).jump_if_false(other).str(name).jump(end);
        asm.place(other).str(gesture).place(end);
        if key {
            asm.str(name);
        }
        asm.native_props(1);
        let expr = builder.code(asm);
        assert_eq!(passive(builder.plan(), expr).is_some(), !key);
    }
}

pub(super) fn has_page(_payload: Option<&Payload>) -> bool {
    #[cfg(feature = "page-activities")]
    if let Some(Payload::ActivityQueries(_, receipt)) = _payload {
        return receipt.page.is_some();
    }
    false
}

// The page policy validates these two bindings on every iframe.
// Other properties and styles still need normal desktop admission.
pub(super) fn page_bindings(
    p: &Plan,
    node: exact_plan::NodesRow,
) -> impl Iterator<Item = u32> + '_ {
    node.bindings.iter().filter_map(|id| {
        let b = p.binding(id);
        (b.kind == BindingKind::Prop
            && matches!(PropId::from_wire(b.id), Some(PropId::Src | PropId::Sandbox)))
        .then_some(id.0)
    })
}
