use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::strings::MAX_STRING;

pub fn unit(f: &mut Frame<'_>, _: &Step) -> Result<(), Trap> {
    f.stack.push(Value::Unit);
    Ok(())
}
pub fn boolean(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    f.stack.push(Value::Bool(s.operand != 0));
    Ok(())
}
pub fn param(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    if f.depth != 0 {
        return Err(Trap::BadParam {
            pc: s.pc,
            index: s.operand as u16,
        });
    }
    f.stack.push(f.scope.param(s.operand as u16, s.pc)?);
    Ok(())
}
#[inline]
fn scope_depth(f: &Frame<'_>, s: &Step) -> Result<u16, Trap> {
    f.cut
        .checked_add(s.operand as u16)
        .ok_or_else(|| Trap::BadScope {
            pc: s.pc,
            depth: u16::MAX,
        })
}

pub fn index(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let depth = scope_depth(f, s)?;
    f.stack.push(f.scope.index(depth, s.pc)?);
    Ok(())
}
pub fn item(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let depth = scope_depth(f, s)?;
    f.stack.push(f.scope.item(depth, s.pc)?);
    Ok(())
}
pub fn bound(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let depth = scope_depth(f, s)?;
    f.stack.push(f.scope.bound(depth, s.pc)?);
    Ok(())
}

pub fn field(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let top = f.top_mut(s.pc)?;
    let Value::Record(fields) = top else {
        return Err(s.mismatch(Opcode::Field));
    };
    let index = s.operand as u16;
    let value = fields
        .get(index as usize)
        .cloned()
        .ok_or_else(|| Trap::BadField { pc: s.pc, index })?;
    *top = value;
    Ok(())
}
pub fn concat(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let b = f.pop(s.pc)?;
    let top = f.top_mut(s.pc)?;
    if !top.is_str() || !b.is_str() {
        return Err(s.mismatch(Opcode::Concat));
    }
    let a_len = top.text_len();
    let b_len = b.text_len();
    let total = a_len.saturating_add(b_len);
    if total > MAX_STRING {
        return Err(Trap::StringTooLong { pc: s.pc });
    }
    if b_len == 0 {
        return Ok(());
    }
    if a_len == 0 {
        *top = b;
        return Ok(());
    }
    let (a, b) = (top.text(), b.text());
    if total <= 256 {
        let mut buf = [0u8; 256];
        buf[..a_len].copy_from_slice(a.as_bytes());
        buf[a_len..total].copy_from_slice(b.as_bytes());
        // `a` and `b` are valid UTF-8 strings.
        let joined = core::str::from_utf8(&buf[..total]).unwrap();
        *top = Value::str(joined);
    } else {
        let mut s = alloc::string::String::with_capacity(total);
        s.push_str(a);
        s.push_str(b);
        *top = Value::str(&s);
    }
    Ok(())
}
fn arithmetic(
    f: &mut Frame<'_>,
    s: &Step,
    op: Opcode,
    binary: fn(f64, f64) -> f64,
) -> Result<(), Trap> {
    let b = f.pop(s.pc)?;
    let a = f.top_mut(s.pc)?;
    let (Value::Number(a), Value::Number(b)) = (a, b) else {
        return Err(s.mismatch(op));
    };
    *a = binary(*a, b);
    Ok(())
}
pub fn add(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    arithmetic(f, s, Opcode::Add, |a, b| a + b)
}
pub fn mul(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    arithmetic(f, s, Opcode::Mul, |a, b| a * b)
}
/// IEEE division, as the current engine divides: a zero divisor gives an infinity or
/// NaN, which the state and argument boundaries refuse as non-finite.
pub fn div(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    arithmetic(f, s, Opcode::Div, |a, b| a / b)
}
pub fn neg(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let Value::Number(n) = f.top_mut(s.pc)? else {
        return Err(s.mismatch(Opcode::Neg));
    };
    *n = -*n;
    Ok(())
}
pub fn equal(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let same_requested = s.operand == 0;
    let b = f.pop(s.pc)?;
    let top = f.top_mut(s.pc)?;
    let op = if same_requested {
        Opcode::Eq
    } else {
        Opcode::Ne
    };
    let same = compare(top, &b, false).ok_or_else(|| s.mismatch(op))?;
    *top = Value::Bool(same == same_requested);
    Ok(())
}
pub(crate) fn compare(a: &Value, b: &Value, bits: bool) -> Option<bool> {
    Some(match (a, b) {
        (Value::Number(a), Value::Number(b)) if bits => a.to_bits() == b.to_bits(),
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (exact_plan::str_value!(), exact_plan::str_value!()) => {
            a.text_len() == b.text_len() && (Value::same_str(a, b) || a == b)
        }
        (Value::Unit, Value::Unit) => true,
        (Value::Option(Some(a)), Value::Option(Some(b))) => {
            bits && alloc::rc::Rc::ptr_eq(a, b) || compare(a, b, bits)?
        }
        (Value::Option(a), Value::Option(b)) => a.is_none() && b.is_none(),
        // One allocation holds the same bits; equality must still read a NaN.
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b))
            if bits && exact_plan::Items::ptr_eq(a, b) =>
        {
            true
        }
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => {
            if a.len() != b.len() {
                return Some(false);
            }
            for (a, b) in a.iter().zip(b.iter()) {
                if !compare(a, b, bits)? {
                    return Some(false);
                }
            }
            true
        }
        _ => return None,
    })
}
pub fn jump(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let next = s.operand as usize;
    if next < f.next || f.active_callback().is_some_and(|c| next > c.end) {
        return Err(Trap::BadJump {
            pc: s.pc,
            target: f.wire(next),
        });
    }
    f.next = next;
    Ok(())
}
pub fn conditional(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    match f.pop(s.pc)? {
        Value::Bool(true) => Ok(()),
        Value::Bool(false) => jump(f, s),
        _ => Err(s.mismatch(Opcode::JumpIfFalse)),
    }
}
pub fn none(f: &mut Frame<'_>, _: &Step) -> Result<(), Trap> {
    f.stack.push(Value::NONE);
    Ok(())
}
pub fn some(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let top = f.top_mut(s.pc)?;
    let v = Value::some(core::mem::take(top));
    bounds::check(&v, s.pc)?;
    *top = v;
    Ok(())
}
fn collect(
    f: &mut Frame<'_>,
    pc: usize,
    count: usize,
    build: fn(exact_plan::Items) -> Value,
) -> Result<(), Trap> {
    let at = f.arguments(count).ok_or(Trap::StackUnderflow { pc })?;
    let value = build(f.stack.drain(at..).into());
    bounds::check(&value, pc)?;
    f.stack.push(value);
    Ok(())
}
pub fn record(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let ty = f.plan.types.get(s.operand as usize);
    let n = ty.ok_or_else(|| Trap::Malformed { pc: s.pc })?.fields.len as usize;
    collect(f, s.pc, n, Value::Record)
}
pub fn list(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    collect(f, s.pc, s.operand as usize, Value::List)
}

pub fn greater(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    ordered(f, s, Opcode::Gt, f64::gt, core::cmp::Ordering::is_gt)
}
pub fn not(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let Value::Bool(value) = f.top_mut(s.pc)? else {
        return Err(s.mismatch(Opcode::Not));
    };
    *value = !*value;
    Ok(())
}
pub fn if_none(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    match f.top_mut(s.pc)? {
        Value::Option(None) => jump(f, s),
        Value::Option(Some(_)) => Ok(()),
        _ => Err(s.mismatch(Opcode::JumpIfNone)),
    }
}
pub fn pop(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    f.pop(s.pc).map(drop)
}
pub fn unwrap(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let top = f.top_mut(s.pc)?;
    match core::mem::take(top) {
        Value::Option(Some(value)) => {
            *top = alloc::rc::Rc::unwrap_or_clone(value);
            Ok(())
        }
        Value::Option(None) => Err(Trap::UnwrapNone { pc: s.pc }),
        _ => Err(s.mismatch(Opcode::Unwrap)),
    }
}
/// IEEE subtraction, as the current engine and the reference subtract.
pub fn sub(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    arithmetic(f, s, Opcode::Sub, |a, b| a - b)
}
/// The remainder of C's `fmod`, exact and with the dividend's sign: a zero divisor or an
/// infinite dividend gives NaN, which the state and argument boundaries refuse as
/// non-finite.
pub fn rem(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    arithmetic(f, s, Opcode::Rem, rem_f64)
}

pub(crate) fn rem_f64(a: f64, b: f64) -> f64 {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if a.abs() < EXACT && b.abs() < EXACT && b != 0.0 {
        let (ai, bi) = (a as i64, b as i64);
        if ai as f64 == a && bi as f64 == b {
            let r = (ai % bi) as f64;
            return if r == 0.0 && a.is_sign_negative() {
                -0.0
            } else {
                r
            };
        }
    }
    a % b
}
/// Two numbers by IEEE order, where every test of a NaN is false, or two strings by
/// UTF-16 code units, as `greater` orders them; any other pair is a type mismatch.
fn ordered(
    f: &mut Frame<'_>,
    s: &Step,
    op: Opcode,
    numbers: fn(&f64, &f64) -> bool,
    texts: fn(core::cmp::Ordering) -> bool,
) -> Result<(), Trap> {
    let right = f.pop(s.pc)?;
    let left = f.top_mut(s.pc)?;
    let holds = match (&*left, &right) {
        (Value::Number(a), Value::Number(b)) => numbers(a, b),
        _ => texts(strings::order(
            left.as_str().ok_or_else(|| s.mismatch(op))?,
            right.as_str().ok_or_else(|| s.mismatch(op))?,
        )),
    };
    *left = Value::Bool(holds);
    Ok(())
}
pub fn less(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    ordered(f, s, Opcode::Lt, f64::lt, core::cmp::Ordering::is_lt)
}
pub fn at_most(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    ordered(f, s, Opcode::Le, f64::le, core::cmp::Ordering::is_le)
}
pub fn at_least(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    ordered(f, s, Opcode::Ge, f64::ge, core::cmp::Ordering::is_ge)
}

#[cfg(test)]
#[path = "expressions_tests.rs"]
mod tests;
