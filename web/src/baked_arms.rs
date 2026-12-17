//! A boolean field known at publication can select a view arm.
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{asm::Asm, builder::PlanBuilder, Code, Opcode, Plan, RegionKind, Value};

const GUARDS: [&str; 2] = ["#app-data-guard-false", "#app-data-guard-true"];

// Component properties compile to chains of derive reads. Follow just those
// aliases, then require one field of a resource whose lifetime was proved fixed.
fn resource_field(plan: &Plan, mut code: Code) -> Option<(usize, usize)> {
    for _ in 0..=plan.derives.len() {
        let mut ops = instructions(plan.code(code)).map_while(Result::ok);
        let first = ops.next()?;
        let second = ops.next()?;
        match (first.op, second.op) {
            (Opcode::LoadDerive, Opcode::Return) if ops.next().is_none() => {
                code = plan.derives[first.args[0] as usize].body;
            }
            (Opcode::LoadResource, Opcode::Field) if returned(ops.next(), ops.next()) => {
                return Some((first.args[0] as usize, second.args[0] as usize));
            }
            _ => return None,
        }
    }
    None
}

fn answer(plan: &Plan, code: Code, selected: &[bool]) -> Option<bool> {
    let (resource, field) = resource_field(plan, code)?;
    if !selected[resource] {
        return None;
    }
    let row = &plan.resources[resource];
    let Value::Record(fields) = Value::from_bytes(plan.bytes(row.initial)).ok()? else {
        return None;
    };
    match fields.get(field)? {
        Value::Bool(test) => Some(*test),
        _ => None,
    }
}

// This fact is constant only for a browser document. The shared snapshot
// also feeds native hosts, where the same field is live.
pub(crate) fn browser_branch(plan: &Plan, subject: Code) -> Option<usize> {
    branch(plan, subject).or_else(|| {
        let (resource, index) = resource_field(plan, subject)?;
        let row = &plan.resources[resource];
        if plan.str(row.source) != exact_plan_analysis::viewport::SOURCE {
            return None;
        }
        let field = plan.field(plan.type_(row.ty).fields.iter().nth(index)?);
        (plan.str(field.name) == "arrangementAvailable"
            && plan.type_(field.ty).kind == exact_plan::TypeKind::Bool)
            .then_some(1)
    })
}

fn returned(last: Option<Instruction>, rest: Option<Instruction>) -> bool {
    last.is_some_and(|op| op.op == Opcode::Return) && rest.is_none()
}

// Keep the compiler's arm and site identities for cold settlement, scoped
// bindings and diagnostics. The reserved derive carries the decision with the
// specialized plan through the evaluator and the separate document projections.
pub(crate) fn mark(b: &mut PlanBuilder, selected: &[bool]) -> Vec<(usize, Code)> {
    let guards: Vec<_> = b
        .plan()
        .regions
        .iter()
        .enumerate()
        .filter(|(_, row)| row.kind == RegionKind::When)
        .filter_map(|(id, row)| answer(b.plan(), row.subject, selected).map(|test| (id, test)))
        .collect();
    let mut codes = [None, None];
    guards
        .into_iter()
        .map(|(id, test)| {
            let index = usize::from(test);
            let code = codes[index].get_or_insert_with(|| {
                let ty = b.primitive(exact_plan::TypeKind::Bool);
                let body = b.constant(&Value::Bool(test));
                let guard = b.derive(GUARDS[index], ty, body);
                let mut asm = Asm::new();
                asm.load_derive(guard);
                b.code(asm)
            });
            (id, *code)
        })
        .collect()
}

pub(crate) fn branch(plan: &Plan, subject: Code) -> Option<usize> {
    let mut ops = instructions(plan.code(subject)).map_while(Result::ok);
    let op = ops.next()?;
    if op.op != Opcode::LoadDerive || !returned(ops.next(), ops.next()) {
        return None;
    }
    let derive = &plan.derives[op.args[0] as usize];
    if !GUARDS.contains(&plan.str(derive.name)) {
        return None;
    }
    let mut ops = instructions(plan.code(derive.body)).map_while(Result::ok);
    let op = ops.next()?;
    (op.op == Opcode::Bool && returned(ops.next(), ops.next()))
        .then_some(usize::from(op.args[0] == 0))
}
