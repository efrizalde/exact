//! Pure `#![no_std]` plan bytecode instruction decoding, extent limits,
//! and shared JS-target lowering tables (LLP 1230 D2).

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::bytes::Reader;
pub use crate::is_literal;
pub use crate::strings::MAX_STRING;
use crate::{Opcode, Operand, Plan, ResourcesId, Stdlib, TypeKind, TypesId};

/// The most values a list, record or option the VM builds may hold, a shared
/// one counted once per place it appears: that expanded tree is what
/// equality, shape checks and conversions walk.
pub const MAX_VALUE_NODES: u64 = 1 << 24;

/// The most string bytes such a value may hold, counted the same way.
pub const MAX_VALUE_BYTES: u64 = MAX_STRING as u64;

/// The deepest such a value may nest: [`crate::Value::decode`]'s bound.
pub const MAX_VALUE_DEPTH: u32 = 64;

/// The most list steps one evaluation takes (LLP 1017.003 D3).
pub const MAX_LIST_STEPS: u32 = 1 << 16;

/// One decoded bytecode instruction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instruction {
    /// Its byte offset in the body.
    pub pc: usize,
    /// The opcode.
    pub op: Opcode,
    /// Integer operands in declared order.
    pub args: [u64; 3],
    /// The `f64` operand, if the opcode has one.
    pub number: f64,
}

/// Malformed bytecode encountered while decoding at `pc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodeError {
    /// Byte offset where decoding failed.
    pub pc: usize,
}

/// Decode the instruction at `r`.
#[inline]
pub fn decode(r: &mut Reader<'_>) -> Result<Instruction, DecodeError> {
    let pc = r.position();
    let malformed = |_| DecodeError { pc };
    let op = Opcode::from_wire(r.u8().map_err(malformed)?).ok_or(DecodeError { pc })?;
    let mut args = [0; 3];
    let mut number = 0.0;
    for (i, operand) in op.operands().iter().enumerate() {
        match operand {
            Operand::U8 | Operand::Enum(_) => args[i] = r.u8().map_err(malformed)? as u64,
            Operand::U16 => args[i] = r.u16().map_err(malformed)? as u64,
            Operand::U32 | Operand::Str | Operand::Idx(_) => {
                args[i] = r.u32().map_err(malformed)? as u64
            }
            Operand::F64 => number = r.f64().map_err(malformed)?,
        }
    }
    Ok(Instruction {
        pc,
        op,
        args,
        number,
    })
}

/// Every instruction of `code` in order, without following jumps; stops
/// after the first malformed one.
pub fn instructions(code: &[u8]) -> impl Iterator<Item = Result<Instruction, DecodeError>> + '_ {
    instructions_of(crate::CodeSlice::borrowed(code))
}

/// Every instruction of an owned [`crate::CodeSlice`] in order without
/// materializing a paged bytecode pool.
pub fn instructions_of<'a>(
    code: crate::CodeSlice<'a>,
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    let mut pos = 0usize;
    let mut failed = false;
    core::iter::from_fn(move || {
        if failed || pos >= code.len() {
            return None;
        }
        let mut r = Reader::at(&code, pos);
        let next = decode(&mut r);
        pos = r.position();
        failed = next.is_err();
        Some(next)
    })
}

/// The field concatenated by a complete `resource.map(page => page.items).flat()` expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageProjection {
    /// Source of the page chain, indexed in the resource table.
    pub resource: usize,
    /// List field in each page record.
    pub field: usize,
    /// Element type of the flattened list.
    pub item: TypesId,
    /// Byte offset to report when the projection exceeds a limit.
    pub pc: usize,
}

/// Accept only the complete expression. A callback that uses the index,
/// captures another cell or applies any other operation runs in the VM.
pub fn page_projection(p: &Plan, body: &[u8]) -> Option<PageProjection> {
    let mut code = instructions(body);
    let mut take = |op| {
        let ins = code.next()?.ok()?;
        (ins.op == op).then_some(ins)
    };
    let resource = ResourcesId(take(Opcode::LoadResource)?.args[0] as u32);
    p.pagination(resource)?;
    let end = take(Opcode::Map)?.args[0] as usize;
    if take(Opcode::LoadLocal)?.args[0] != 0 {
        return None;
    }
    let field = take(Opcode::Field)?.args[0] as usize;
    let call = take(Opcode::Call)?;
    take(Opcode::Return)?;
    if call.pc != end || call.args[0] != Stdlib::Flat as u64 || code.next().is_some() {
        return None;
    }
    let page = p.type_(p.type_(p.resource(resource).ty).elem?);
    let list = p.type_(p.field(page.fields.iter().nth(field)?).ty);
    if page.kind != TypeKind::Record || list.kind != TypeKind::List {
        return None;
    }
    Some(PageProjection {
        resource: resource.0 as usize,
        field,
        item: list.elem?,
        pc: call.pc,
    })
}

/// The projection of a settled root derive with a matching list element type.
pub fn page_derive(p: &Plan, index: usize) -> Option<PageProjection> {
    let row = p.derives.get(index)?;
    if row.unsettled || row.owner.is_some() {
        return None;
    }
    let view = page_projection(p, &p.code_at(row.body))?;
    let result = p.type_(row.ty);
    (result.kind == TypeKind::List && result.elem == Some(view.item)).then_some(view)
}

/// Instructions reachable through at-read derive rows, each row scanned once.
/// This is a dependency walk; nested offsets remain local to their bodies.
pub fn transitive_instructions<'a>(
    plan: &'a Plan,
    code: &'a [u8],
) -> impl Iterator<Item = Result<Instruction, DecodeError>> + 'a {
    let mut bodies = Vec::new();
    let mut current = Some(crate::CodeSlice::borrowed(code));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    while let Some(body) = current
        .take()
        .or_else(|| bodies.pop().map(|c| plan.code_at(c)))
    {
        for i in instructions(&body) {
            if let Ok(i) = &i {
                if i.op == Opcode::LoadDerive {
                    if let Some(row) = plan.unsettled_body(i.args[0] as u32) {
                        if seen.insert(i.args[0]) {
                            bodies.push(row.body);
                        }
                    }
                }
            }
            out.push(i);
        }
    }
    out.into_iter()
}

/// Assemble the canonical page identity or name the invalid input field (LLP 1262).
/// Lowered bodies resolve shadowing and inline calls. Each reactive read contributes
/// its value once, in first-use order, including a derive read as a single value.
pub fn page_query_key(
    plan: &Plan,
    resource: crate::ResourcesId,
    next: crate::Code,
) -> Result<crate::asm::Asm, &'static str> {
    page_query_key_in(plan, &mut plan.code.reader(), resource, next)
}

pub(crate) fn page_query_key_in(
    plan: &Plan,
    reader: &mut crate::code_pool::CodeReader<'_>,
    resource: crate::ResourcesId,
    next: crate::Code,
) -> Result<crate::asm::Asm, &'static str> {
    use crate::asm::{Arg, Asm};
    use Opcode::*;

    let row = plan.resource(resource);
    let args = row.args.iter().map(|id| ("args", plan.arg(id).expr, 1));
    let gate = row.gate.iter().map(|id| ("gate", plan.arg(id).expr, 0));
    let mut key = Asm::new();
    let mut seen = BTreeSet::new();
    let mut checked = BTreeSet::new();
    for (field, code, params) in args.chain(gate).chain([("next_expr", next, 2)]) {
        // Derives have no page parameters. Only their values enter the key.
        let mut bodies = vec![(code, true)];
        while let Option::Some((body, direct)) = bodies.pop() {
            for step in instructions(&reader.get(body).ok_or(field)?) {
                let step = step.map_err(|_| field)?;
                let index = step.args[0] as u32;
                match step.op {
                    LoadParam if !direct || index >= params => return Err(field),
                    Call => {
                        let call = Stdlib::from_wire(index as u8).ok_or(field)?;
                        if !page_call_allowed(call, direct) {
                            return Err(field);
                        }
                        continue;
                    }
                    LoadItem | LoadIndex | LoadBound | NativeProps | StoreSlot | Send | Command
                    | Refresh | MoreResource | RetryResource => return Err(field),
                    LoadSlot => {
                        if plan.slots.get(index as usize).ok_or(field)?.owner.is_some() {
                            return Err(field);
                        }
                    }
                    LoadDerive => {
                        if checked.insert(index) {
                            let derive = plan.derives.get(index as usize).ok_or(field)?;
                            if derive.owner.is_some() {
                                return Err(field);
                            }
                            bodies.push((derive.body, false));
                        }
                    }
                    LoadResource | CurrentResource | PendingResource | FailedResource
                    | FailureResource | PendingMutation | FailedMutation | FailureMutation
                    | HasMoreResource | CappedResource | PendingMoreResource
                    | FailedMoreResource | FailureMoreResource => {}
                    _ => continue,
                }
                if direct && seen.insert((step.op as u8, index)) {
                    key.op(step.op, &[Arg::Idx(index)]);
                }
            }
        }
    }
    key.list(seen.len() as u32);
    Ok(key)
}

fn page_call_allowed(function: Stdlib, direct: bool) -> bool {
    use Stdlib::*;
    match function {
        // A derive exposes the current shared files as a reactive value.
        SharedFiles => !direct,
        PerformanceNow | Frame | RangeFrame | Measure | ElementFromPoint | ElementsFromPoint
        | QuerySelectorAll => false,
        // These callbacks have their own opcodes with inline bodies.
        Map | Filter => false,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | First | At | FormatDate | StartsWith | EndsWith | ParseNumber | Ceil | Round
        | CalendarDiff | Open | Push | Replace | Back | Select | Go | Reset | FormatDay | Sin
        | Cos | Fragment => true,
    }
}

/// Whether `function` charges list steps on the evaluation's iteration budget
/// (`MAX_LIST_STEPS`, LLP 1088 §9.1). Exhaustive over [`Stdlib`] so new
/// entries must declare their budget behaviour.
pub const fn stdlib_list_stepped(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat => true,
        SortBy | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml
        | ToLowerCase | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | Map | Filter
        | Frame | RangeFrame | Measure | ElementFromPoint | ElementsFromPoint
        | QuerySelectorAll | Open | Push | Replace | Back | Select | Go | Reset | SharedFiles
        | PerformanceNow | FormatTime | Length | IsEmpty | ToString | Floor | Max | Min | Stack
        | Top | Depth | Params | SearchParam | Trim | First | At | FormatDate | StartsWith
        | EndsWith | ParseNumber | Ceil | Round | CalendarDiff | FormatDay | Sin | Cos
        | Fragment => false,
    }
}

/// Whether `function` builds a string whose UTF-8 byte length must be bounded
/// by [`MAX_STRING`] (beyond stepped list calls like `join` and `sortBy`).
/// Exhaustive over [`Stdlib`].
pub const fn stdlib_checks_string_extent(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T => true,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | ToFixed | FormatNumber | FormatDecimal | Map | Filter | Frame | RangeFrame | Measure
        | ElementFromPoint | ElementsFromPoint | QuerySelectorAll | Open | Push | Replace
        | Back | Select | Go | Reset | SharedFiles | PerformanceNow | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | First | At | FormatDate | StartsWith | EndsWith | ParseNumber | Ceil | Round
        | CalendarDiff | FormatDay | Sin | Cos | Fragment => false,
    }
}

/// Whether `function` returns an optional value (`Option<T>`). Exhaustive over [`Stdlib`].
pub const fn stdlib_returns_option(function: Stdlib) -> bool {
    use Stdlib::*;
    match function {
        First | At | ParseNumber | CalendarDiff | ElementFromPoint => true,
        Join | Concat | Slice | Includes | IndexOf | Split | Sum | Range | Flat | SortBy
        | EncodeRouteSegment | EncodeURIComponent | ReplaceAll | EscapeHtml | ToLowerCase
        | ToUpperCase | T | ToFixed | FormatNumber | FormatDecimal | Map | Filter | Frame
        | RangeFrame | Measure | ElementsFromPoint | QuerySelectorAll | Open | Push | Replace
        | Back | Select | Go | Reset | SharedFiles | PerformanceNow | FormatTime | Length
        | IsEmpty | ToString | Floor | Max | Min | Stack | Top | Depth | Params | SearchParam
        | Trim | FormatDate | StartsWith | EndsWith | Ceil | Round | FormatDay | Sin | Cos
        | Fragment => false,
    }
}

/// JavaScript infix operator for arithmetic, string concatenation, and
/// ordered comparison opcodes.
pub const fn js_binary_operator(op: Opcode) -> Option<&'static str> {
    match op {
        Opcode::Add | Opcode::Concat => Some("+"),
        Opcode::Sub => Some("-"),
        Opcode::Mul => Some("*"),
        Opcode::Div => Some("/"),
        Opcode::Rem => Some("%"),
        Opcode::Lt => Some("<"),
        Opcode::Le => Some("<="),
        Opcode::Gt => Some(">"),
        Opcode::Ge => Some(">="),
        _ => None,
    }
}

/// Finite `f64` as a parenthesized-when-negative JavaScript number literal,
/// keeping a leading `-` apart from any preceding unary or binary operator.
pub fn js_number_literal(n: f64) -> Option<String> {
    if !n.is_finite() {
        return None;
    }
    if n.is_sign_negative() {
        Some(format!("({n})"))
    } else {
        Some(format!("{n}"))
    }
}

/// Any `f64` (including `NaN`, `Infinity`, and `-Infinity`) as a JavaScript
/// expression.
pub fn js_number_expr(n: f64) -> String {
    if let Some(literal) = js_number_literal(n) {
        return literal;
    }
    if n.is_nan() {
        String::from("NaN")
    } else if n > 0.0 {
        String::from("Infinity")
    } else {
        String::from("(-Infinity)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asm::Asm;
    use crate::builder::PlanBuilder;

    #[test]
    fn js_number_formatting_handles_signed_zero_and_non_finite() {
        assert_eq!(js_number_literal(0.0).as_deref(), Some("0"));
        assert_eq!(js_number_literal(-0.0).as_deref(), Some("(-0)"));
        assert_eq!(js_number_literal(-3.5).as_deref(), Some("(-3.5)"));
        assert_eq!(js_number_literal(42.0).as_deref(), Some("42"));
        assert_eq!(js_number_literal(f64::NAN), None);
        assert_eq!(js_number_expr(f64::NAN), "NaN");
        assert_eq!(js_number_expr(f64::INFINITY), "Infinity");
        assert_eq!(js_number_expr(f64::NEG_INFINITY), "(-Infinity)");
    }

    #[test]
    fn stdlib_tables_and_transitive_walk_agree() {
        assert!(stdlib_list_stepped(Stdlib::Join));
        assert!(stdlib_list_stepped(Stdlib::Slice));
        assert!(!stdlib_list_stepped(Stdlib::Length));
        assert!(stdlib_checks_string_extent(Stdlib::EncodeRouteSegment));
        assert!(!stdlib_checks_string_extent(Stdlib::Trim));
        assert!(stdlib_returns_option(Stdlib::ParseNumber));
        assert!(!stdlib_returns_option(Stdlib::Sum));
        assert_eq!(js_binary_operator(Opcode::Add), Some("+"));
        assert_eq!(js_binary_operator(Opcode::Ge), Some(">="));
        assert_eq!(js_binary_operator(Opcode::Not), None);

        let mut builder = PlanBuilder::new(0, 1);
        let mut a = Asm::new();
        a.number(1.0);
        let body = builder.code(a);
        let plan = builder.finish().unwrap();
        let ops: Vec<_> = transitive_instructions(&plan, plan.code(body))
            .map(Result::unwrap)
            .collect();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0].op, Opcode::Number);
        assert_eq!(ops[1].op, Opcode::Return);
    }
}
