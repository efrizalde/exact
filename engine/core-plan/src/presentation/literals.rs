//! Presentation changes that leave the running program intact (LLP 1231.000 D30).
use crate::{translate, Links, PlanRef};
use exact_plan::{bytecode::instructions, BindingKind, Opcode, Operand, Plan};
use exact_schema::PropId;
use std::collections::BTreeSet;

/// Keep table rows and string ids fixed. Only literal text and
/// style operands private to presentation may change. A query or action can
/// share either a string or a bytecode range with a label.
pub fn interface(plan: &Plan) -> Result<Plan, String> {
    let mut fixed = plan.clone();
    for b in fixed.bindings.to_mut().iter_mut() {
        if b.kind != BindingKind::Style
            && !(b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        {
            continue;
        }
        let mut body = exact_plan::bytecode::instructions_of(plan.code_at(b.expr));
        if let Some(Ok(i)) = body.next() {
            if matches!(i.op, Opcode::Str | Opcode::Number)
                && body
                    .next()
                    .is_some_and(|v| v.is_ok_and(|v| v.op == Opcode::Return))
                && body.next().is_none()
            {
                b.expr = Default::default();
            }
        }
    }
    let mut keep = vec![false; plan.strings.len()];
    fixed.each_table_string(&mut |s| keep[s.0 as usize] = true);
    // The compiler interns identical expressions. A label may stop sharing
    // a literal with a query, shifting the offsets of all later programs.
    let mut moved = std::collections::HashMap::new();
    let mut code = Vec::new();
    let mut valid = true;
    fixed.each_code_mut(&mut |c| {
        if !valid || c.len == 0 {
            return;
        }
        if let Some(offset) = moved.get(c) {
            c.offset = *offset;
            return;
        }
        let body = plan.code_at(*c);
        if code.len() + body.len() > plan.code_len() {
            valid = false;
            return;
        }
        let offset = code.len() as u32;
        moved.insert(*c, offset);
        c.offset = offset;
        code.extend_from_slice(&body);
        for instruction in instructions(&body) {
            let Ok(i) = instruction else {
                valid = false;
                return;
            };
            for (kind, arg) in i.op.operands().iter().zip(i.args) {
                if matches!(kind, Operand::Str) {
                    let Some(used) = keep.get_mut(arg as usize) else {
                        valid = false;
                        return;
                    };
                    *used = true;
                }
            }
        }
    });
    if !valid {
        return Err("Invalid code in a drawing plan.".into());
    }
    fixed.replace_code(code);
    for (index, used) in keep.into_iter().enumerate() {
        if !used {
            fixed.strings.set(index, "");
        }
    }
    Ok(fixed)
}

/// A change is valid only for the exact program from which it was prepared.
pub struct Edit {
    pub(crate) before: PlanRef,
    pub(crate) after: PlanRef,
    pub(crate) sites: BTreeSet<u32>,
}

fn addresses(plan: &Plan) -> Vec<exact_plan::Code> {
    let mut refs = Vec::new();
    plan.clone().each_code_mut(&mut |code| refs.push(*code));
    refs
}

fn supported<const SELECT: u32>(
    plan: &Plan,
    binding: &exact_plan::BindingsRow,
    links: Links,
) -> bool {
    use translate::Binding::*;
    let Some(rule) = crate::rule_of(binding, links.selected_columns::<SELECT>()) else {
        return false;
    };
    let Ok(value) = crate::code::Scan::default().literal(&plan.code_at(binding.expr)) else {
        return false;
    };
    matches!(
        translate::binding::<SELECT>(plan, binding, rule, value, links),
        Some(Text(_) | Style(..) | Linked(..) | Clear(_))
    )
}

impl Edit {
    /// The release digest permits relocating code. Retained callbacks still
    /// address the old byte ranges, so a live edit must also keep those ranges.
    pub fn prepare<const SELECT: u32>(
        before: PlanRef,
        after: PlanRef,
        links: Links,
    ) -> Result<Self, String> {
        if interface(&before)?.encode() != interface(&after)?.encode()
            || addresses(&before) != addresses(&after)
        {
            return Err(
                "Open this release on the next launch. Its program or addresses changed.".into(),
            );
        }
        let mut sites = BTreeSet::new();
        for (i, (a, b)) in before
            .bindings
            .iter()
            .zip(after.bindings.iter())
            .enumerate()
        {
            if crate::literal_value(&before, &a) == crate::literal_value(&after, &b) {
                continue;
            }
            if !supported::<SELECT>(&before, &a, links) || !supported::<SELECT>(&after, &b, links) {
                return Err(format!(
                    "Open this release on the next launch. Binding {i} requires a new mount."
                ));
            }
            sites.insert(i as u32);
        }
        Ok(Self {
            before,
            after,
            sites,
        })
    }
}
