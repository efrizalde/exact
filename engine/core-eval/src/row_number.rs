//! Register allocation for long arithmetic bindings on a projected row (LLP 1190 C9.2).
//! The first step reads a slot. The rest can only observe that value and the row item.
use super::{execute, lower, Frame, Fuel, Opcode, Plan, Scope, Step, Trap, Value};
#[cfg(exact_core_no_std)]
use crate::no_std_prelude::*;
use exact_plan::Stdlib;

pub type RowNumber = Box<dyn Fn(&Plan, &mut dyn Scope, &Value) -> Result<Value, Trap>>;

/// Select only the original handlers. A linked body can replace a step.
pub fn row_number(wire: &[u8], steps: &[Step]) -> Option<RowNumber> {
    if !(16..=512).contains(&steps.len()) || wire.len() > 8192 {
        return None;
    }
    let body = lower(wire).ok()?;
    if body.len() != steps.len()
        || *wire.first()? != Opcode::LoadSlot as u8
        || body.iter().zip(steps).any(|(a, b)| {
            a.pc != b.pc || a.operand != b.operand || !core::ptr::fn_addr_eq(a.run, b.run)
        })
    {
        return None;
    }
    let id = u32::try_from(body[0].operand).ok()?;
    let pc = body[0].pc;
    let mut bank = [0.; 8];
    let code = prepare(wire, &body, &mut bank)?;
    Some(Box::new(move |plan, scope, item| {
        if id as usize >= plan.slots.len() {
            return Err(Trap::Malformed { pc });
        }
        let value = scope.slot(exact_plan::SlotsId(id), pc)?;
        if let Some(n) = value.as_number().and_then(|x| eval(&code, bank, x, item)) {
            return Ok(Value::Number(n));
        }
        // A nonnumeric field may be valid on another branch. Resume with the
        // original slot value so the scope observes exactly one read.
        let mut fuel = Fuel::default();
        let mut frame = Frame::new(&body, plan, scope, &mut fuel);
        frame.stack.push(value);
        frame.next = 1;
        execute(&mut frame)
    }))
}

#[derive(Copy, Clone)]
enum Action {
    Field(u16),
    Constant(f64),
    Copy(u8),
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Max,
    Min,
    Floor,
    Ceil,
    Lt,
    Gt,
    Eq,
    Jump(u16),
    Branch(u16),
    Return,
}

// Locals occupy the bottom registers. At each forward join the two paths
// must agree on the full stack, including which registers hold booleans.
#[derive(Clone, Copy, Default, PartialEq)]
struct Shape {
    depth: u8,
    locals: u8,
    flags: u32,
}
impl Shape {
    fn push(&mut self, boolean: bool) -> Option<()> {
        self.flags |= (boolean as u32).checked_shl(self.depth.into())?;
        self.depth += 1;
        Some(())
    }
    fn pop(&mut self) -> Option<bool> {
        self.depth = self.depth.checked_sub(1).filter(|&i| i >= self.locals)?;
        let boolean = self.flags >> self.depth != 0;
        self.flags &= (1 << self.depth) - 1;
        Some(boolean)
    }
}

fn prepare(wire: &[u8], body: &[Step], bank: &mut [f64]) -> Option<Vec<(u8, [u8; 2], Action)>> {
    use Action::*;
    let instruction = |i: usize| {
        let bytes = wire.get(body.get(i)?.pc..)?;
        super::instruction(&mut exact_plan::bytes::Reader::new(bytes)).ok()
    };
    let mut literals = (32..40).zip(bank);
    let mut shape = Shape::default();
    shape.push(false)?;
    let mut labels = vec![None; body.len()];
    let mut positions = vec![0u16; body.len()];
    let mut code = Vec::with_capacity(body.len());
    let mut next = Some(shape);
    let mut i = 1;
    while i < body.len() {
        positions[i] = code.len() as u16;
        let mut stack = next.or(labels[i])?;
        if labels[i].is_some_and(|k| k != stack) {
            return None;
        }
        let (op, args) = instruction(i)?;
        let operand = body[i].operand;
        let mut dest = stack.depth;
        let mut inputs = [0; 2];
        let action = match op {
            Opcode::Number => {
                stack.push(false)?;
                let value = f64::from_bits(operand);
                literals.next().map_or(Constant(value), |(slot, literal)| {
                    *literal = value;
                    Copy(slot)
                })
            }
            Opcode::LoadItem if operand == 0 && instruction(i + 1)?.0 == Opcode::Field => {
                i += 1;
                labels[i].is_none().then_some(())?;
                stack.push(false)?;
                Field(body[i].operand as u16)
            }
            Opcode::LoadLocal if operand < u64::from(stack.locals) => {
                stack.push(stack.flags & (1u32 << operand) != 0)?;
                Copy(operand as u8)
            }
            Opcode::BindLocal if stack.depth == stack.locals + 1 => {
                stack.locals += 1;
                i += 1;
                next = Some(stack);
                continue;
            }
            Opcode::DropLocal if stack.locals > 0 && stack.depth == stack.locals + 1 => {
                stack.locals -= 1;
                let ty = stack.pop()?;
                stack.pop()?;
                dest = stack.depth;
                stack.push(ty)?;
                Copy(dest + 1)
            }
            Opcode::Jump | Opcode::JumpIfFalse => {
                // Lowering resolved and checked the forward target.
                let target = operand as usize;
                if op == Opcode::JumpIfFalse && !stack.pop()? {
                    return None;
                }
                dest = stack.depth;
                let label = labels.get_mut(target)?;
                if label.replace(stack).is_some_and(|v| v != stack) {
                    return None;
                }
                let branch = if op == Opcode::Jump { Jump } else { Branch };
                branch(target as u16)
            }
            Opcode::Return if i + 1 == body.len() && !stack.pop()? => {
                dest = stack.depth;
                Return
            }
            _ => {
                let math = match op {
                    Opcode::Neg => Neg,
                    Opcode::Add => Add,
                    Opcode::Sub => Sub,
                    Opcode::Mul => Mul,
                    Opcode::Div => Div,
                    Opcode::Rem => Rem,
                    Opcode::Lt => Lt,
                    Opcode::Gt => Gt,
                    Opcode::Eq => Eq,
                    Opcode::Call => match Stdlib::from_wire(args[0] as u8)? {
                        Stdlib::Floor => Floor,
                        Stdlib::Ceil => Ceil,
                        Stdlib::Max => Max,
                        Stdlib::Min => Min,
                        _ => return None,
                    },
                    _ => return None,
                };
                let boolean = stack.pop()?;
                let arity = 1 + usize::from(!matches!(math, Neg | Floor | Ceil));
                if (boolean && !matches!(math, Eq)) || (arity == 2 && stack.pop()? != boolean) {
                    return None;
                }
                dest = stack.depth;
                stack.push(matches!(math, Eq | Lt | Gt))?;
                inputs = [dest, dest + 1];
                // Fold only adjacent copies on the same side of a branch target.
                for (offset, k) in (0..arity).rev().enumerate() {
                    let (None, Some((_, _, Copy(local)))) = (labels[i - offset], code.last())
                    else {
                        break;
                    };
                    inputs[k] = *local;
                    code.pop();
                }
                math
            }
        };
        // After a local goes out of scope, its register holds the result.
        // Redirect the preceding writer only if no other path needs this move.
        if op == Opcode::DropLocal && labels[i].is_none() && code.last()?.0 == dest + 1 {
            code.last_mut()?.0 = dest;
        } else {
            code.push((dest, inputs, action));
        }
        i += 1;
        next = (op != Opcode::Jump).then_some(stack);
    }
    for (_, _, op) in &mut code {
        if let Jump(target) | Branch(target) = op {
            *target = positions[*target as usize];
        }
    }
    matches!(code.last()?.2, Return).then_some(code)
}

fn eval(code: &[(u8, [u8; 2], Action)], bank: [f64; 8], input: f64, item: &Value) -> Option<f64> {
    use Action::*;
    let mut r = [0.; 40];
    r[32..].copy_from_slice(&bank);
    r[0] = input;
    let mut pc = 0;
    loop {
        let (dst, [lhs, rhs], op) = *code.get(pc)?;
        pc += 1;
        let value = match op {
            Field(index) => {
                let Value::Record(fields) = item else {
                    return None;
                };
                fields.get(index as usize)?.as_number()?
            }
            Constant(c) => c,
            Copy(i) => r[i as usize],
            Add => r[lhs as usize] + r[rhs as usize],
            Sub => r[lhs as usize] - r[rhs as usize],
            Mul => r[lhs as usize] * r[rhs as usize],
            Div => r[lhs as usize] / r[rhs as usize],
            Rem => super::expressions::rem_f64(r[lhs as usize], r[rhs as usize]),
            Neg => -r[lhs as usize],
            Max => exact_stdlib::number::js_max(r[lhs as usize], r[rhs as usize]),
            Min => exact_stdlib::number::js_min(r[lhs as usize], r[rhs as usize]),
            #[cfg(not(exact_core_no_std))]
            Floor => r[lhs as usize].floor(),
            #[cfg(exact_core_no_std)]
            Floor => libm::floor(r[lhs as usize]),
            #[cfg(not(exact_core_no_std))]
            Ceil => r[lhs as usize].ceil(),
            #[cfg(exact_core_no_std)]
            Ceil => libm::ceil(r[lhs as usize]),
            Eq => f64::from(r[lhs as usize] == r[rhs as usize]),
            Gt => f64::from(r[lhs as usize] > r[rhs as usize]),
            Lt => f64::from(r[lhs as usize] < r[rhs as usize]),
            Branch(_) if r[dst as usize] != 0. => continue,
            Jump(next) | Branch(next) => {
                pc = next as usize;
                continue;
            }
            Return => return Some(r[dst as usize]),
        };
        r[dst as usize] = value;
    }
}
