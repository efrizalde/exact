//! Inline list callbacks retain the caller's operand stack. The instruction
//! loop resumes at the innermost callback boundary.
use super::{bounds, Frame, Step, Trap};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::{Opcode, Value};

pub(crate) struct Callback {
    pub start: usize,
    pub end: usize,
    pub locals: usize,
    pub resume: fn(&mut Frame<'_>, usize) -> Result<(), Trap>,
    caller_stack_base: usize,
    pc: usize,
    items: Value,
    out: Vec<Value>,
    size: bounds::Size,
    index: usize,
}
pub fn bind(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let value = f.pop(s.pc)?;
    f.locals.push(value);
    Ok(())
}
pub fn local(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let i = s.operand as u16;
    let value = f
        .locals
        .get(f.locals_base + i as usize)
        .ok_or_else(|| Trap::BadScope { pc: s.pc, depth: i })?;
    f.stack.push(value.clone());
    Ok(())
}
pub fn drop_local(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    if f.active_callback()
        .is_some_and(|c| f.locals.len() <= c.locals + 2)
    {
        return Err(Trap::Malformed { pc: s.pc });
    }
    if f.locals.len() <= f.locals_base {
        return Err(Trap::StackUnderflow { pc: s.pc });
    }
    f.locals.pop();
    Ok(())
}
pub fn map(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    enter::<false>(f, s)
}

pub fn filter(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    enter::<true>(f, s)
}

fn enter<const FILTER: bool>(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
    let end = s.operand as usize;
    if end < f.next || f.active_callback().is_some_and(|c| end > c.end) {
        return Err(Trap::BadJump {
            pc: s.pc,
            target: f.wire(end),
        });
    }
    let value = f.pop(s.pc)?;
    let Value::List(items) = &value else {
        return Err(Trap::TypeMismatch {
            pc: s.pc,
            op: if FILTER { Opcode::Filter } else { Opcode::Map },
        });
    };
    if items.is_empty() {
        f.next = end;
        f.stack.push(value);
        return Ok(());
    }
    f.fuel.lists += 1;
    if f.fuel.lists > 65536 {
        return Err(Trap::IterationLimit { pc: s.pc });
    }
    let locals_base = f.locals.len();
    f.locals.push(items[0].clone());
    f.locals.push(Value::Number(0.0));
    let callback = Callback {
        start: f.next,
        end,
        locals: locals_base,
        resume: resume::<FILTER>,
        caller_stack_base: f.stack_base,
        pc: s.pc,
        out: if FILTER {
            Vec::new()
        } else {
            Vec::with_capacity(items.len().min(65536))
        },
        items: value,
        size: bounds::Size::container(),
        index: 0,
    };
    f.stack_base = f.stack.len();
    f.callback_end = end;
    f.callbacks.push(callback);
    Ok(())
}
fn resume<const FILTER: bool>(f: &mut Frame<'_>, pc: usize) -> Result<(), Trap> {
    let c = f.callbacks.last_mut().unwrap();
    if f.stack.len() != f.stack_base + 1 || f.locals.len() != c.locals + 2 {
        return Err(Trap::Malformed { pc });
    }
    let value = f.stack.pop().unwrap();
    let Value::List(items) = &c.items else {
        unreachable!()
    };
    let kept = if FILTER {
        match value {
            Value::Bool(true) => Some(items[c.index].clone()),
            Value::Bool(false) => None,
            _ => {
                return Err(Trap::TypeMismatch {
                    pc: c.pc,
                    op: Opcode::Filter,
                });
            }
        }
    } else {
        Some(value)
    };
    if let Some(kept) = kept {
        c.size.add(bounds::size(&kept, c.pc)?, c.pc)?;
        c.out.push(kept);
    }
    c.index += 1;
    if c.index < items.len() {
        f.fuel.lists += 1;
        if f.fuel.lists > 65536 {
            return Err(Trap::IterationLimit { pc: c.pc });
        }
        let i = c.index;
        f.locals[c.locals] = items[i].clone();
        f.locals[c.locals + 1] = Value::Number(i as f64);
        f.next = c.start;
        return Ok(());
    }
    f.locals.truncate(c.locals);
    let kept_all = FILTER && c.out.len() == items.len();
    let c = f.callbacks.pop().unwrap();
    f.stack_base = c.caller_stack_base;
    f.callback_end = f.active_callback().map_or(usize::MAX, |c| c.end);
    // A filter that kept every item is that list, shared, as it is on the runner's VM.
    f.stack.push(if kept_all {
        c.items
    } else {
        Value::list(c.out)
    });
    Ok(())
}
