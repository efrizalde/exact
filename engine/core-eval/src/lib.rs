//! Selected Contract instructions. Evaluation only visits function pointers in the body.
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
mod bounds;
pub use bounds::Size as ValueSize;
mod callback;
mod row_number;
pub use row_number::{row_number, RowNumber};
pub mod calls;
mod expressions;
pub mod native_props;
mod record;
pub use record::untyped;
/// The `en-US` and localized formatters, owned by `exact-core-eval`.
#[allow(dead_code)]
pub mod format;
pub use format::formatting;
pub mod lists;
pub use exact_core_route as routes;
pub mod strings;

/// Format a number as JavaScript's `String(n)` (ECMA-262 §6.1.6.1.20).
pub fn format_number(n: f64) -> String {
    let mut s = String::new();
    exact_num::push_js(n, &mut s);
    s
}
use exact_plan::{bytes::Reader, Opcode, Operand, Plan, SlotsId, Stdlib, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionSite {
    Gate,
    Argument(usize),
    List,
    Key,
    PageKey,
    Continuation,
}

/// The plan expression whose evaluation refused settlement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadSite {
    Derive(exact_plan::DerivesId),
    Binding(exact_plan::BindingsId),
    Resource(usize),
    Region(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trap {
    Question {
        site: QuestionSite,
        cause: Box<Trap>,
    },
    Reader {
        site: ReadSite,
        cause: Box<Trap>,
    },
    NonFiniteSourceArgument {
        /// The send instruction, absent for a resource question.
        pc: Option<usize>,
        argument: usize,
    },
    Malformed {
        pc: usize,
    },
    StackUnderflow {
        pc: usize,
    },
    UnwrapNone {
        pc: usize,
    },
    TypeMismatch {
        pc: usize,
        op: Opcode,
    },
    WriteNotDeclared {
        pc: usize,
        slot: u32,
    },
    BadParam {
        pc: usize,
        index: u16,
    },
    BadScope {
        pc: usize,
        depth: u16,
    },
    BadField {
        pc: usize,
        index: u16,
    },
    BadJump {
        pc: usize,
        target: u32,
    },
    StringTooLong {
        pc: usize,
    },
    ValueTooLarge {
        pc: usize,
    },
    ValueTooDeep {
        pc: usize,
    },
    RangeCount {
        pc: usize,
        non_finite: bool,
    },
    PathParameter {
        pc: usize,
    },
    IterationLimit {
        pc: usize,
    },
    Arity {
        pc: usize,
        expected: usize,
    },
    CallDepth {
        pc: usize,
    },
    CallLimit {
        pc: usize,
    },
    /// A row key evaluated to a number that is not finite.
    NonFiniteKey {
        pc: usize,
    },
    NoResult,
    /// A selected region's refusal key, followed by a sentence with the repair.
    Constraint(&'static str),
    /// A row's initializer left its slot a value the slot does not hold: a number that
    /// is not finite when the value is otherwise of the slot's type, else another kind.
    SlotValue {
        slot: usize,
        typed: bool,
    },
    /// A marked action write site refused capture (e.g. draw mismatch, row/set shape, bound).
    MissingCapability {
        pc: usize,
        capability: &'static str,
    },
}

impl Trap {
    /// An enclosing region preserves the inner binding or region that raised the trap.
    pub fn at(self, site: ReadSite) -> Self {
        match self {
            Self::Reader { .. } | Self::SlotValue { .. } => self,
            cause => Self::Reader {
                site,
                cause: Box::new(cause),
            },
        }
    }

    pub fn asking(self, site: QuestionSite) -> Self {
        Self::Question {
            site,
            cause: Box::new(self),
        }
    }

    fn bound(&self) -> &'static str {
        match self {
            Self::StringTooLong { .. } => ": past the 64 MiB a string may hold",
            Self::ValueTooLarge { .. } => ": past the 16,777,216 nodes or 64 MiB a value may hold",
            Self::ValueTooDeep { .. } => ": past 64 levels",
            Self::IterationLimit { .. } => ": past the 65,536 list steps one evaluation may take",
            Self::CallLimit { .. } => ": past the 65,536 derive calls one evaluation may take",
            Self::CallDepth { .. } => ": past 64 derive call levels",
            _ => "",
        }
    }

    /// The evaluation recorded in a failed request's public message.
    pub fn request_message(&self, plan: &Plan) -> String {
        match self {
            Self::Reader {
                site: ReadSite::Derive(id),
                cause,
            } => {
                format!(
                    "Trap({cause:?}) in derive {:?}{}",
                    plan.str(plan.derive(*id).name),
                    cause.bound()
                )
            }
            Self::Reader {
                site: ReadSite::Resource(index),
                cause,
            } => {
                let name = plan.str(plan.resources[*index].name);
                match &**cause {
                    Self::Question { site, cause } => {
                        let place = match site {
                            QuestionSite::Gate => "gate".into(),
                            QuestionSite::Argument(n) => format!("argument {}", n + 1),
                            QuestionSite::List => "each subject".into(),
                            QuestionSite::Key => "each key".into(),
                            QuestionSite::PageKey => "query identity".into(),
                            QuestionSite::Continuation => "next cursor".into(),
                        };
                        format!(
                            "Trap({cause:?}) in resource {name:?} {place}{}",
                            cause.bound()
                        )
                    }
                    Self::NonFiniteKey { .. } => format!("ResourceKey {{ resource: {name:?} }}"),
                    _ => self.message(plan),
                }
            }
            Self::Reader {
                site: ReadSite::Region(region),
                cause,
            } if matches!(**cause, Self::NonFiniteKey { .. }) => {
                format!("Instance(KeyKind {{ region: RegionsId({region}) }})")
            }
            _ => self.message(plan),
        }
    }

    pub fn constraint(&self) -> Option<&'static str> {
        match self {
            Self::Constraint(message) => {
                Some(message.split_once(". ").map_or(*message, |(key, _)| key))
            }
            Self::Reader { cause, .. } | Self::Question { cause, .. } => cause.constraint(),
            _ => None,
        }
    }

    /// Format a trap against the plan that supplied its expression and instruction offset.
    pub fn message(&self, plan: &Plan) -> String {
        match self {
            Self::Question { cause, .. } => cause.message(plan),
            Self::Constraint(message) => (*message).to_owned(),
            Self::Reader { site, cause } => {
                let place = match *site {
                    ReadSite::Derive(id) => format!("derive `{}`", plan.str(plan.derive(id).name)),
                    ReadSite::Resource(i) => {
                        format!("resource `{}`", plan.str(plan.resources[i].name))
                    }
                    ReadSite::Binding(id) => format!("binding {}", id.0),
                    ReadSite::Region(i) => format!("region {i}"),
                };
                format!("{place} refused because {}", cause.message(plan))
            }
            Self::NonFiniteSourceArgument { pc, argument } => {
                let detail = format!(
                    "source argument {} contains a non-finite number",
                    argument + 1
                );
                match pc {
                    Some(pc) => format!("{detail} at byte {pc}"),
                    None => detail,
                }
            }
            Self::RangeCount { pc, .. } => {
                format!("range requires a finite, nonnegative whole count at byte {pc}")
            }
            Self::NonFiniteKey { pc } => {
                format!("the row key contains a non-finite number at byte {pc}")
            }
            Self::PathParameter { pc } => {
                format!("the path parameter is empty or a dot segment at byte {pc}")
            }
            Self::SlotValue { slot, typed } => {
                let name = plan.str(plan.slots[*slot].name);
                let held = if *typed {
                    "a number that is not finite"
                } else {
                    "a value of the wrong type"
                };
                format!("slot `{name}` initialized with {held}")
            }
            Self::MissingCapability { pc, capability } => {
                format!("{capability} at byte {pc}")
            }
            e => format!("{e:?}"),
        }
    }

    /// A refusal under the reference's rules, which a text or test-id binding
    /// turns into an unset value instead of failing its turn.
    pub fn refused(&self) -> bool {
        matches!(
            self,
            Self::PathParameter { .. }
                | Self::StringTooLong { .. }
                | Self::ValueTooLarge { .. }
                | Self::ValueTooDeep { .. }
                | Self::RangeCount { .. }
                | Self::IterationLimit { .. }
        )
    }
}

pub use exact_core::vm::action::{held_bits, ValueError, ONE_NAN};

/// Values crossing a state or authored argument boundary must be finite.
/// A compiler capture keeps the expression's ordinary type.
pub fn check_value(
    p: &Plan,
    ty: exact_plan::TypesId,
    v: &Value,
    capture: bool,
) -> Result<(), ValueError> {
    if capture {
        return v.typed(p, ty).then_some(()).ok_or(ValueError::Type);
    }
    if !v.conforms(p, ty) {
        return Err(if v.typed(p, ty) {
            ValueError::NonFinite
        } else {
            ValueError::Type
        });
    }
    if v.text_len() > exact_plan::strings::MAX_STRING {
        return Err(ValueError::StringTooLong);
    }
    Ok(())
}

/// A body reads its caller's snapshot. Only an action has a write set.
pub trait Scope {
    /// If `derive` is a value-prop placeholder of the active compiled-once component frame,
    /// evaluate the caller's argument expression in the caller's lexical scope (`LLP 1243.002` D2).
    /// Returns `Ok(None)` outside a component frame or for non-prop derives.
    fn component_prop(
        &mut self,
        _plan: &Plan,
        _derive: u32,
        _pc: usize,
        _depth: usize,
    ) -> Result<Option<Value>, Trap> {
        Ok(None)
    }
    fn routes(&self) -> Option<&routes::Routes> {
        None
    }
    fn note_route_reset(&mut self) {}
    fn clock(&mut self) -> Option<f64> {
        None
    }
    fn geometry(
        &mut self,
        _op: exact_plan::Stdlib,
        _args: &[Value],
        pc: usize,
    ) -> Result<Value, Trap> {
        Err(Trap::MissingCapability {
            pc,
            capability: "geometry",
        })
    }
    fn slot(&mut self, slot: SlotsId, pc: usize) -> Result<Value, Trap>;
    fn derive(&mut self, _index: u32, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    fn resource(&mut self, _index: u32, _part: ResourcePart, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    /// A derive's lowered body, which the scope that owns the plan's derives holds.
    fn executable(&self, id: u32) -> Option<alloc::rc::Rc<[Step]>>;
    /// The frame depth a region's owner sits at; `None` region names the root.
    fn cut(&self, region: Option<u32>) -> Option<u16>;
    fn param(&self, index: u16, pc: usize) -> Result<Value, Trap> {
        Err(Trap::BadParam { pc, index })
    }
    fn index(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        Err(Trap::BadScope { pc, depth })
    }
    fn bound(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        Err(Trap::BadScope { pc, depth })
    }
    fn item(&self, depth: u16, pc: usize) -> Result<Value, Trap> {
        Err(Trap::BadScope { pc, depth })
    }
    fn store(&mut self, slot: SlotsId, _: Value, pc: usize) -> Result<(), Trap> {
        Err(Trap::WriteNotDeclared { pc, slot: slot.0 })
    }
    fn demand(&mut self, _resource: usize, _demand: Demand, pc: usize) -> Result<(), Trap> {
        Err(Trap::Malformed { pc })
    }
    fn mutation(&mut self, _index: usize, _failed: bool, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    fn resource_failure(&mut self, _index: usize, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    fn mutation_failure(&mut self, _index: usize, pc: usize) -> Result<Value, Trap> {
        Err(Trap::Malformed { pc })
    }
    fn send(
        &mut self,
        _index: usize,
        _source: exact_plan::StrId,
        _args: Vec<Value>,
        pc: usize,
    ) -> Result<(), Trap> {
        Err(Trap::Malformed { pc })
    }
    fn command(
        &mut self,
        _name: exact_plan::StrId,
        _args: Vec<Value>,
        pc: usize,
    ) -> Result<(), Trap> {
        Err(Trap::Malformed { pc })
    }
    /// Journal a refused intent; the caller keeps it only when its turn commits.
    fn refuse(&mut self, _intent: &str, _message: &str) {}
    /// Whole renders may isolate each static site's reads from its siblings.
    fn siblings(
        &mut self,
    ) -> Option<(
        &mut exact_core::keyed::tree::Siblings<Value>,
        &mut alloc::collections::BTreeSet<usize>,
    )> {
        None
    }
    /// The cells this scope's reads are recorded in, for a scope that records them; a
    /// nested scope answers with its outer scope's.
    fn reads(&mut self) -> Option<&mut alloc::collections::BTreeSet<usize>> {
        None
    }
}

/// Demand is collected for one turn. The resource decides which requests
/// are eligible after its query inputs have settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Demand {
    Observe,
    More,
    Retry,
    MoreOrRetry,
    Refresh,
}

impl Demand {
    pub fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Refresh, _) | (_, Self::Refresh) => Self::Refresh,
            (Self::Observe, d) | (d, Self::Observe) => d,
            (a, b) if a == b => a,
            _ => Self::MoreOrRetry,
        }
    }
}

#[derive(Clone, Copy)]
pub enum ResourcePart {
    Value,
    Pending,
    Failed,
    Current,
    HasMore,
    Capped,
    PendingMore,
    FailedMore,
    FailureMore,
}

#[derive(Clone)]
pub struct Step {
    pub run: fn(&mut Frame<'_>, &Step) -> Result<(), Trap>,
    pub pc: usize,
    pub operand: u64,
}
impl Step {
    fn mismatch(&self, op: Opcode) -> Trap {
        Trap::TypeMismatch { pc: self.pc, op }
    }

    /// Replace the load in a direct page or projected-list length read. Leave the
    /// call in place for branches that reach it with another list.
    pub fn projected_length(&mut self, slot: SlotsId, index: u32) {
        fn read(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
            let slot = SlotsId((s.operand >> 32) as u32);
            let Value::List(lengths) = f.scope.slot(slot, s.pc)? else {
                return Err(Trap::Malformed { pc: s.pc });
            };
            let n = if lengths.is_empty() {
                0.
            } else {
                lengths
                    .get(s.operand as u32 as usize)
                    .and_then(Value::as_number)
                    .ok_or(Trap::Malformed { pc: s.pc })?
            };
            f.stack.push(Value::Number(n));
            f.next += 1;
            Ok(())
        }
        self.operand = (u64::from(slot.0) << 32) | u64::from(index);
        self.run = read;
    }
}

pub struct Frame<'a> {
    steps: &'a [Step],
    pub plan: &'a Plan,
    pub scope: &'a mut dyn Scope,
    stack: Vec<Value>,
    locals: Vec<Value>,
    callbacks: Vec<callback::Callback>,
    fuel: &'a mut Fuel,
    next: usize,
    callback_end: usize,
    stack_base: usize,
    locals_base: usize,
    callback_base: usize,
    depth: usize,
    cut: u16,
    done: bool,
}
impl<'a> Frame<'a> {
    #[inline]
    fn new(
        steps: &'a [Step],
        plan: &'a Plan,
        scope: &'a mut dyn Scope,
        fuel: &'a mut Fuel,
    ) -> Self {
        Self {
            steps,
            plan,
            scope,
            stack: Vec::new(),
            locals: Vec::new(),
            callbacks: Vec::new(),
            fuel,
            next: 0,
            callback_end: usize::MAX,
            stack_base: 0,
            locals_base: 0,
            callback_base: 0,
            depth: 0,
            cut: 0,
            done: false,
        }
    }
    fn wire(&self, index: usize) -> u32 {
        self.steps.get(index).map_or_else(
            || self.steps.last().map_or(0, |s| s.pc as u32 + 1),
            |s| s.pc as u32,
        )
    }
    /// A table operand of a plan that may not be the one the body came from.
    #[inline]
    fn index(&self, s: &Step, len: usize) -> Result<u32, Trap> {
        (s.operand < len as u64)
            .then_some(s.operand as u32)
            .ok_or(Trap::Malformed { pc: s.pc })
    }
    #[inline]
    fn arguments(&self, count: usize) -> Option<usize> {
        self.stack
            .len()
            .checked_sub(count)
            .filter(|&at| at >= self.stack_base)
    }
    #[inline]
    fn pop(&mut self, pc: usize) -> Result<Value, Trap> {
        if self.stack.len() == self.stack_base {
            return Err(Trap::StackUnderflow { pc });
        }
        self.stack.pop().ok_or(Trap::StackUnderflow { pc })
    }
    #[inline]
    fn top_mut(&mut self, pc: usize) -> Result<&mut Value, Trap> {
        self.stack[self.stack_base..]
            .last_mut()
            .ok_or(Trap::StackUnderflow { pc })
    }
    fn active_callback(&self) -> Option<&callback::Callback> {
        self.callbacks[self.callback_base..].last()
    }
}

/// Temporary storage for a group of independent bindings. Share only
/// the space left after a successful return, never values or fuel.
#[derive(Default)]
pub struct Scratch {
    stack: Vec<Value>,
    locals: Vec<Value>,
}

impl Scratch {
    pub fn run(
        &mut self,
        steps: &[Step],
        plan: &Plan,
        scope: &mut dyn Scope,
    ) -> Result<Value, Trap> {
        let mut fuel = Fuel::default();
        let mut frame = Frame {
            stack: core::mem::take(&mut self.stack),
            locals: core::mem::take(&mut self.locals),
            ..Frame::new(steps, plan, scope, &mut fuel)
        };
        let result = execute(&mut frame)?;
        frame.stack.clear();
        frame.locals.clear();
        self.stack = frame.stack;
        self.locals = frame.locals;
        Ok(result)
    }
}

pub fn run(steps: &[Step], plan: &Plan, scope: &mut dyn Scope) -> Result<Value, Trap> {
    run_at_depth(steps, plan, scope, 0)
}

/// Evaluate `steps` at an explicit call depth (used by compiled-once component prop
/// thunks so nested derive/prop chains preserve the 64-level call-depth bound).
pub fn run_at_depth(
    steps: &[Step],
    plan: &Plan,
    scope: &mut dyn Scope,
    depth: usize,
) -> Result<Value, Trap> {
    let mut fuel = Fuel::default();
    let mut f = Frame {
        stack: Vec::with_capacity(steps.len().min(16)),
        depth,
        ..Frame::new(steps, plan, scope, &mut fuel)
    };
    execute(&mut f)
}

/// Evaluate an expression unit with pre-populated outer locals (used for marked write arguments).
pub fn run_with_locals(
    steps: &[Step],
    plan: &Plan,
    scope: &mut dyn Scope,
    locals: &[Value],
) -> Result<Value, Trap> {
    let mut fuel = Fuel::default();
    let mut f = Frame {
        locals: locals.to_vec(),
        ..Frame::new(steps, plan, scope, &mut fuel)
    };
    execute(&mut f)
}

/// Run `steps` while observing marked bytecode offsets (`markers`, ascending) in the outer frame.
/// When a marker binds a local (`code[pc + 1] == BindLocal`), `at` returns the bound key which
/// is pushed in place of the marker's `None` step.
pub fn run_marked<F>(
    steps: &[Step],
    code: &[u8],
    plan: &Plan,
    scope: &mut dyn Scope,
    markers: &[u32],
    mut at: F,
) -> Result<Value, Trap>
where
    F: FnMut(usize, &mut dyn Scope, &[Value], bool) -> Result<Option<Value>, Trap>,
{
    let mut fuel = Fuel::default();
    let mut f = Frame::new(steps, plan, scope, &mut fuel);
    execute_with(&mut f, |f, step| {
        if f.callbacks.is_empty() {
            if let Ok(index) = markers.binary_search(&(step.pc as u32)) {
                let binds_id = code.get(step.pc + 1) == Some(&(Opcode::BindLocal as u8));
                let made = at(index, f.scope, &f.locals, binds_id)?;
                if binds_id {
                    let key = made.ok_or(Trap::Malformed { pc: step.pc })?;
                    f.stack.push(key);
                    return Ok(());
                }
            }
        }
        (step.run)(f, step)
    })
}

#[derive(Default)]
struct Fuel {
    lists: usize,
    calls: usize,
}

#[inline(never)]
fn resume_callback(f: &mut Frame<'_>) -> Result<(), Trap> {
    let c = f.active_callback().ok_or(Trap::NoResult)?;
    (c.resume)(f, f.wire(c.end) as usize)
}

fn execute(f: &mut Frame<'_>) -> Result<Value, Trap> {
    execute_with(f, |f, step| (step.run)(f, step))
}

fn execute_with(
    f: &mut Frame<'_>,
    mut dispatch: impl FnMut(&mut Frame<'_>, &Step) -> Result<(), Trap>,
) -> Result<Value, Trap> {
    let steps = f.steps;
    loop {
        if f.next == f.callback_end {
            resume_callback(f)?;
            continue;
        }
        let Some(step) = steps.get(f.next) else {
            return if f.done {
                Ok(f.pop(0).unwrap_or(Value::Unit))
            } else {
                Err(Trap::NoResult)
            };
        };
        f.next += 1;
        dispatch(f, step)?;
    }
}

pub mod op {
    use super::*;
    pub use crate::callback::{bind, drop_local, filter, local, map};
    pub use crate::expressions::equal;
    pub use crate::expressions::*;
    pub fn number(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        f.stack.push(Value::Number(f64::from_bits(s.operand)));
        Ok(())
    }
    pub fn string(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let text = f.plan.strings.get(s.operand as usize);
        f.stack
            .push(Value::str(text.ok_or(Trap::Malformed { pc: s.pc })?));
        Ok(())
    }
    pub fn load_slot(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let slot = f.index(s, f.plan.slots.len())?;
        if f.depth != 0 {
            if let Some(owner) = f.plan.slot(SlotsId(slot)).owner {
                let region = f.plan.arm(owner).region.0;
                if !f.scope.cut(Some(region)).is_some_and(|cut| cut >= f.cut) {
                    return Err(Trap::BadScope { pc: s.pc, depth: 0 });
                }
            }
        }
        f.stack.push(f.scope.slot(SlotsId(slot), s.pc)?);
        Ok(())
    }
    pub fn load_derive(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let derive = f.index(s, f.plan.derives.len())?;
        let value = if let Some(row) = f.plan.unsettled_body(derive) {
            if let Some(prop_val) = f.scope.component_prop(f.plan, derive, s.pc, f.depth)? {
                f.stack.push(prop_val);
                return Ok(());
            }
            let region = row.owner.map(|id| f.plan.arm(id).region.0);
            let cut = f
                .scope
                .cut(region)
                .filter(|cut| *cut >= f.cut)
                .ok_or(Trap::BadScope { pc: s.pc, depth: 0 })?;
            if f.depth >= 64 {
                return Err(Trap::CallDepth { pc: s.pc });
            }
            f.fuel.calls += 1;
            if f.fuel.calls > 65_536 {
                return Err(Trap::CallLimit { pc: s.pc });
            }
            let body = f
                .scope
                .executable(derive)
                .ok_or(Trap::Malformed { pc: s.pc })?;
            // A derive starts above the caller's values and suspended callbacks.
            // A trap discards the entire evaluation, including the borrowed storage.
            let mut child = Frame {
                stack_base: f.stack.len(),
                locals_base: f.locals.len(),
                callback_base: f.callbacks.len(),
                stack: core::mem::take(&mut f.stack),
                locals: core::mem::take(&mut f.locals),
                callbacks: core::mem::take(&mut f.callbacks),
                depth: f.depth + 1,
                cut,
                ..Frame::new(&body, f.plan, f.scope, f.fuel)
            };
            let result = execute(&mut child)?;
            child.stack.truncate(child.stack_base);
            child.locals.truncate(child.locals_base);
            f.stack = child.stack;
            f.locals = child.locals;
            f.callbacks = child.callbacks;
            result
        } else {
            f.scope.derive(derive, s.pc)?
        };
        f.stack.push(value);
        Ok(())
    }
    fn resource(f: &mut Frame<'_>, s: &Step, part: ResourcePart) -> Result<(), Trap> {
        let index = f.index(s, f.plan.resources.len())?;
        f.stack.push(f.scope.resource(index, part, s.pc)?);
        Ok(())
    }
    pub fn load_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::Value)
    }
    pub fn pending_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::Pending)
    }
    pub fn failure_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let index = f.index(s, f.plan.resources.len())?;
        f.stack
            .push(f.scope.resource_failure(index as usize, s.pc)?);
        Ok(())
    }
    pub fn failed_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::Failed)
    }
    pub fn current_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::Current)
    }
    pub fn has_more_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::HasMore)
    }
    pub fn capped_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::Capped)
    }
    pub fn pending_more_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::PendingMore)
    }
    pub fn failed_more_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::FailedMore)
    }
    pub fn failure_more_resource(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        resource(f, s, ResourcePart::FailureMore)
    }
    pub fn refresh(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        demand(f, s, Demand::Refresh)
    }
    pub fn more(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        demand(f, s, Demand::More)
    }
    pub fn retry(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        demand(f, s, Demand::Retry)
    }
    fn demand(f: &mut Frame<'_>, s: &Step, demand: Demand) -> Result<(), Trap> {
        let index = f.index(s, f.plan.resources.len())?;
        if f.depth != 0 {
            return Err(Trap::Malformed { pc: s.pc });
        }
        f.scope.demand(index as usize, demand, s.pc)
    }
    pub fn pending_mutation(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        mutation(f, s, false)
    }
    pub fn failed_mutation(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        mutation(f, s, true)
    }
    pub fn failure_mutation(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let index = f.index(s, f.plan.mutations.len())?;
        f.stack
            .push(f.scope.mutation_failure(index as usize, s.pc)?);
        Ok(())
    }
    fn mutation(f: &mut Frame<'_>, s: &Step, failed: bool) -> Result<(), Trap> {
        let index = f.index(s, f.plan.mutations.len())?;
        f.stack
            .push(f.scope.mutation(index as usize, failed, s.pc)?);
        Ok(())
    }
    pub fn send(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let index = (s.operand >> 40) as usize;
        let source = exact_plan::StrId(((s.operand >> 16) & 0xff_ffff) as u32);
        let arity = (s.operand as u16) as usize;
        if f.depth != 0
            || index >= f.plan.mutations.len()
            || source.0 as usize >= f.plan.strings.len()
        {
            return Err(Trap::Malformed { pc: s.pc });
        }
        let start = f
            .arguments(arity)
            .ok_or(Trap::StackUnderflow { pc: s.pc })?;
        let args = f.stack.split_off(start);
        f.scope.send(index, source, args, s.pc)
    }
    pub fn command(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let name = exact_plan::StrId((s.operand >> 16) as u32);
        let arity = (s.operand & 0xffff) as usize;
        if f.depth != 0 || name.0 as usize >= f.plan.strings.len() {
            return Err(Trap::Malformed { pc: s.pc });
        }
        let start = f
            .arguments(arity)
            .ok_or(Trap::StackUnderflow { pc: s.pc })?;
        let args = f.stack.split_off(start);
        f.scope.command(name, args, s.pc)
    }
    pub fn store_slot(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let slot = f.index(s, f.plan.slots.len())?;
        if f.depth != 0 {
            return Err(Trap::WriteNotDeclared { pc: s.pc, slot });
        }
        let value = f.pop(s.pc)?;
        f.scope.store(SlotsId(slot), value, s.pc)
    }
    pub fn native_props(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        let count = (s.operand as usize)
            .checked_mul(2)
            .ok_or(Trap::StackUnderflow { pc: s.pc })?;
        let start = f
            .arguments(count)
            .ok_or(Trap::StackUnderflow { pc: s.pc })?;
        let json = native_props::serialize(&f.stack[start..]).ok_or(Trap::TypeMismatch {
            pc: s.pc,
            op: Opcode::NativeProps,
        })?;
        if json.len() > exact_plan::strings::MAX_STRING {
            return Err(Trap::StringTooLong { pc: s.pc });
        }
        f.stack.truncate(start);
        f.stack.push(Value::str(&json));
        Ok(())
    }
    pub fn finish(f: &mut Frame<'_>, s: &Step) -> Result<(), Trap> {
        if f.callbacks.len() != f.callback_base {
            return Err(Trap::Malformed { pc: s.pc });
        }
        f.done = true;
        f.next = f.steps.len();
        Ok(())
    }
}

type Handler = fn(&mut Frame<'_>, &Step) -> Result<(), Trap>;
/// The compiler's selection table. The runtime receives only the selected steps.
macro_rules! handlers {
    ($($op:ident => $run:ident),+ $(,)?) => {
        fn select(op: Opcode) -> Option<(Handler, &'static str)> {
            match op { $(Opcode::$op => Some((op::$run, concat!("op::", stringify!($run)))),)+ _ => None }
        }
        pub fn supported_opcode(op:Opcode)->bool{matches!(op,Opcode::Call|$(Opcode::$op)|+)}
        pub fn handler(op: Opcode) -> Option<Handler> {
            select(op).map(|(run, _)| run)
        }
        #[inline(never)]
        pub fn supports(name: &str) -> bool {
            matches!(name, "Call" | $(stringify!($op))|+)
        }
    };
}
handlers! {
    Number => number, Str => string, LoadSlot => load_slot,
    LoadDerive => load_derive, StoreSlot => store_slot, Return => finish,
    LoadResource => load_resource, PendingResource => pending_resource, FailedResource => failed_resource, FailureResource => failure_resource, CurrentResource => current_resource,
    HasMoreResource => has_more_resource,
    CappedResource => capped_resource,
    PendingMoreResource => pending_more_resource,
    FailedMoreResource => failed_more_resource,
    FailureMoreResource => failure_more_resource,
    Refresh => refresh, MoreResource => more, RetryResource => retry,
    Command => command,
    Send => send, PendingMutation => pending_mutation, FailedMutation => failed_mutation, FailureMutation => failure_mutation,
    Unit => unit, Bool => boolean, Add => add, Sub => sub, Mul => mul, Div => div, Rem => rem, Neg => neg, Field => field, Concat => concat, Eq => equal, Ne => equal,
    Lt => less, Le => at_most, Gt => greater, Ge => at_least, Not => not, JumpIfNone => if_none, Pop => pop, Unwrap => unwrap,
    Jump => jump, JumpIfFalse => conditional, LoadItem => item, LoadBound => bound, LoadIndex => index, LoadParam => param,
    BindLocal => bind, LoadLocal => local, DropLocal => drop_local, Map => map, Filter => filter,
    Record => record, List => list, NativeProps => native_props, Some => some, None => none,
}

/// Decode one validated wire instruction using the format's operand table.
pub fn instruction(r: &mut Reader<'_>) -> Result<(Opcode, [u64; 3]), Trap> {
    let pc = r.position();
    let malformed = |_| Trap::Malformed { pc };
    let op = Opcode::from_wire(r.u8().map_err(malformed)?).ok_or_else(|| Trap::Malformed { pc })?;
    let mut args = [0; 3];
    for (arg, operand) in args.iter_mut().zip(op.operands()) {
        *arg = match operand {
            Operand::U8 | Operand::Enum(_) => u64::from(r.u8().map_err(malformed)?),
            Operand::U16 => u64::from(r.u16().map_err(malformed)?),
            Operand::U32 | Operand::Idx(_) | Operand::Str => u64::from(r.u32().map_err(malformed)?),
            Operand::F64 => r.f64().map_err(malformed)?.to_bits(),
        };
    }
    Ok((op, args))
}

fn resolve(
    bytes: &[u8],
    mut handler: impl FnMut(Opcode, Option<Stdlib>) -> Result<Handler, String>,
) -> Result<Vec<Step>, String> {
    let mut r = Reader::new(bytes);
    let mut steps = Vec::with_capacity(exact_plan::bytecode::instructions(bytes).count());
    let mut jumps = Vec::new();
    while !r.is_empty() {
        let pc = r.position();
        let (op, args) = instruction(&mut r).map_err(|e| format!("{e:?}"))?;
        let call = if op == Opcode::Call {
            Some(Stdlib::from_wire(args[0] as u8).ok_or("invalid roster operand")?)
        } else {
            None
        };
        let run = handler(op, call)?;
        if matches!(
            op,
            Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone | Opcode::Map | Opcode::Filter
        ) {
            jumps.push(steps.len());
        }
        let operand = match op {
            Opcode::Ne => 1,
            Opcode::Send if args[0] < 1 << 24 && args[1] < 1 << 24 => {
                (args[0] << 40) | (args[1] << 16) | args[2]
            }
            Opcode::Send => return Err("send.operand-range".into()),
            Opcode::Command => (args[0] << 16) | (args[1] & 0xffff),
            _ => call.map_or(args[0], |f| f.arity() as u64),
        };
        steps.push(Step { run, pc, operand });
    }
    for index in jumps {
        let target = steps[index].operand as usize;
        if target <= steps[index].pc {
            return Err(format!("backward jump at {}", steps[index].pc));
        }
        let next = if target == bytes.len() {
            steps.len()
        } else {
            steps
                .binary_search_by_key(&target, |s| s.pc)
                .map_err(|_| format!("invalid jump target {target}"))?
        };
        steps[index].operand = next as u64;
    }
    Ok(steps)
}

/// Resolve with the compiler's full tables, reporting the symbol for each step.
pub fn resolve_symbols(
    bytes: &[u8],
    mut symbol: impl FnMut(Opcode, Option<Stdlib>, &'static str),
) -> Result<Vec<Step>, String> {
    resolve(bytes, |op, call| {
        let (run, name) = match call {
            Some(f) => calls::resolve_call(f).ok_or_else(|| format!("stdlib.{}", f.name()))?,
            None => select(op).ok_or_else(|| format!("opcode.{op:?}"))?,
        };
        symbol(op, call, name);
        Ok(run)
    })
}

/// Dynamic loading for the hostless plan adapter.
pub fn lower(bytes: &[u8]) -> Result<Vec<Step>, String> {
    resolve_symbols(bytes, |_, _, _| {})
}

/// Lower a matched product body with only its plan's opcode and standard call handlers.
pub fn lower_linked(
    bytes: &[u8],
    lookup: impl Fn(Opcode, Option<Stdlib>) -> Option<Handler>,
) -> Result<Vec<Step>, String> {
    resolve(bytes, |op, call| {
        lookup(op, call)
            .ok_or_else(|| "unlinked instruction; regenerate the evaluator links".into())
    })
}

/// Append the selected steps to the product source without linking the resolver.
pub fn write_linked_body(bytes: &[u8], source: &mut String) -> Result<(), String> {
    use core::fmt::Write;
    let mut names = Vec::new();
    let steps = resolve_symbols(bytes, |_, _, name| names.push(name))?;
    source.push_str("&[\n");
    for (step, name) in steps.iter().zip(names) {
        writeln!(
            source,
            "    exact_core_eval::Step {{ run: exact_core_eval::{name}, pc: {}, operand: {} }},",
            step.pc, step.operand
        )
        .unwrap();
    }
    source.push(']');
    Ok(())
}

/// Canonical `Opcode::Eq` value equality (`LLP 1223.002` D1): IEEE-754 numbers
/// (`NaN === NaN` is `false`, `-0.0 === 0.0` is `true`), structural lists/records/options,
/// and exact UTF-16/UTF-8 strings. Returns `None` on mismatched value kinds.
pub fn equal(a: &Value, b: &Value) -> Option<bool> {
    expressions::compare(a, b, false)
}

/// Whether `a` and `b` are the same object: equal scalars (numbers by bits),
/// or one shared allocation (O(1)).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Unit, Value::Unit) | (Value::Option(None), Value::Option(None)) => true,
        (exact_plan::str_value!(), _) => Value::same_str(a, b),
        (Value::List(a), Value::List(b)) | (Value::Record(a), Value::Record(b)) => {
            exact_plan::Items::ptr_eq(a, b)
        }
        (Value::Option(Some(a)), Value::Option(Some(b))) => alloc::rc::Rc::ptr_eq(a, b),
        _ => false,
    }
}

/// Substitution preserves the sign of zero, including within records and lists.
pub fn equivalent(a: &Value, b: &Value) -> bool {
    expressions::compare(a, b, true) == Some(true)
}

/// A value as the core retains it: every NaN in it is the one NaN (LLP 1190 C10). A
/// value that holds no other NaN is returned as it is, without a copy, after one scan.
/// One that does is made again along the way to each such NaN alone: the number, and
/// each list, record and option that holds it. Every value beside that way is the
/// allocation it was, so an item of a list is the kept item still when another item of
/// the list holds a NaN.
pub fn one_nan(value: Value) -> Value {
    fn other(value: &Value) -> bool {
        match value {
            Value::Number(n) => n.is_nan() && n.to_bits() != ONE_NAN,
            Value::List(items) | Value::Record(items) => items.iter().any(other),
            Value::Option(Some(inner)) => other(inner),
            _ => false,
        }
    }
    /// `value`, which holds another NaN, with each made the one NaN.
    fn held(value: &Value) -> Value {
        let beside = |item: &Value| match other(item) {
            true => held(item),
            false => item.clone(),
        };
        match value {
            Value::Number(n) => Value::Number(f64::from_bits(held_bits(*n))),
            Value::List(items) => Value::list(items.iter().map(beside).collect()),
            Value::Record(items) => Value::record(items.iter().map(beside).collect()),
            Value::Option(Some(inner)) => Value::some(held(inner)),
            other => other.clone(),
        }
    }
    if other(&value) {
        held(&value)
    } else {
        value
    }
}
