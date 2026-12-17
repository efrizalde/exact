//! Host-owned synchronous fact answers and clock-reading dataflow for build-time baking.
use super::BakeRunError;
use exact_data_seam::DataError;
use exact_plan::{Code, Opcode, Plan, TypeKind, Value};
use exact_plan_analysis::{
    canvas_performance, delivery, midi, page, surface_record, transport, viewport,
};
use std::collections::BTreeMap;

pub(crate) fn page_answer(plan: &Plan, shape: exact_plan::TypesId) -> Result<Value, String> {
    let ty = plan.type_(shape);
    if ty.kind != TypeKind::Record {
        return Err("exactPage() answers a record".into());
    }
    let page = page::Page::default();
    let mut values = Vec::with_capacity(ty.fields.len as usize);
    for f in ty.fields.iter() {
        let field = plan.field(f);
        let name = plan.str(field.name);
        let value = match name {
            "name" => Value::str(""),
            _ => page.field(name).ok_or_else(|| {
                format!(
                    "exactPage() has no field `{name}`. Choose from {}.",
                    page::FIELDS.join(", ")
                )
            })?,
        };
        if !value.conforms(plan, field.ty) {
            let expected = match value {
                Value::Bool(_) => "bool",
                Value::Number(_) => "number",
                _ => "string",
            };
            return Err(format!("exactPage() expects `{name}: {expected}`"));
        }
        values.push(value);
    }
    Ok(Value::record(values))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn host_fact_answer(
    plan: &Plan,
    index: usize,
    source: &str,
    args: &[Value],
    vp: viewport::Viewport,
    epoch_at_zero: f64,
    utc_offset: f64,
    root_font_size: f32,
    resolved_locale: &str,
    grants: &str,
) -> Result<Option<Value>, BakeRunError> {
    let row = &plan.resources[index];
    let err = |error| BakeRunError::Data {
        resource: plan.str(row.name).to_string(),
        error,
    };
    let unavailable = |message| err(DataError::Unavailable(message));
    let missing = |name: &str| unavailable(format!("{source} has no field `{name}`"));
    let ty = plan.type_(row.ty);
    let require_record = || {
        if !args.is_empty() {
            return Err(err(DataError::BadArguments(format!(
                "{source} takes no arguments"
            ))));
        }
        if ty.kind != TypeKind::Record {
            return Err(unavailable(format!(
                "{source} answers a record; this one is declared `{}`",
                plan.str(ty.name)
            )));
        }
        Ok(())
    };
    match source {
        "exactTime" => {
            require_record()?;
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let name = plan.str(plan.field(f).name);
                let v = match name {
                    "epochAtZero" => Value::Number(epoch_at_zero),
                    "utcOffset" => Value::Number(utc_offset),
                    "locale" | "formatLocale" => Value::str("en-US"),
                    "resolvedLocale" => Value::str(resolved_locale),
                    "timeZone" => Value::str("UTC"),
                    "seed" => Value::Number(0.0),
                    _ => return Err(missing(name)),
                };
                fields.push(v);
            }
            Ok(Some(Value::record(fields)))
        }
        "exactGeometry" | "exactNativeChain" => exact_core_plan::unmounted_geometry(plan, row)
            .map(Some)
            .ok_or_else(|| {
                unavailable(format!(
                    "{source} needs a literal target and a valid reading shape"
                ))
            }),
        s if s == viewport::SOURCE => {
            require_record()?;
            let default_page = page::Page::default();
            let a11y = root_font_size >= 21.0;
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let field = plan.field(f);
                let name = plan.str(field.name);
                let v = match name {
                    "safeAreaTop" | "safeAreaRight" | "safeAreaBottom" | "safeAreaLeft" => {
                        Some(Value::Number(0.0))
                    }
                    "segments" => Some(Value::list(Vec::new())),
                    "gpuTier" => Some(Value::str(default_page.gpu_tier())),
                    "accessibilityTextSize" => {
                        if plan.type_(field.ty).kind == TypeKind::Number {
                            Some(Value::Number(f64::from(root_font_size) / 16.0))
                        } else {
                            Some(Value::Bool(a11y))
                        }
                    }
                    other => vp.field(other),
                };
                fields.push(v.ok_or_else(|| missing(name))?);
            }
            Ok(Some(Value::record(fields)))
        }
        s if s == delivery::SOURCE => {
            require_record()?;
            let d = delivery::Delivery::default();
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let name = plan.str(plan.field(f).name);
                fields.push(d.field(name).ok_or_else(|| missing(name))?);
            }
            Ok(Some(Value::record(fields)))
        }
        s if s == page::SOURCE => {
            require_record()?;
            page_answer(plan, row.ty).map(Some).map_err(unavailable)
        }
        "exactActivities" => {
            require_record()?;
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let name = plan.str(plan.field(f).name);
                let v = match name {
                    "activities" => Value::list(Vec::new()),
                    "frequentPushesEnabled" | "linked" => Value::Bool(false),
                    _ => return Err(missing(name)),
                };
                fields.push(v);
            }
            Ok(Some(Value::record(fields)))
        }
        s if s == transport::SOURCE => {
            require_record()?;
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let name = plan.str(plan.field(f).name);
                let v = match name {
                    "state" => Value::str("stopped"),
                    "reason" | "clock" => Value::str(""),
                    "bpm" | "anchorAt" | "anchorBeat" => Value::Number(0.0),
                    _ => return Err(missing(name)),
                };
                fields.push(v);
            }
            Ok(Some(Value::record(fields)))
        }
        s if s == midi::SOURCE => {
            require_record()?;
            let access = if grants.lines().any(|l| l.trim() == "device.midi") {
                "granted"
            } else {
                "denied"
            };
            let mut fields = Vec::with_capacity(ty.fields.len as usize);
            for f in ty.fields.iter() {
                let name = plan.str(plan.field(f).name);
                let v = match name {
                    "state" => Value::str(access),
                    "inputs" | "outputs" | "sent" => Value::list(Vec::new()),
                    _ => return Err(missing(name)),
                };
                fields.push(v);
            }
            Ok(Some(Value::record(fields)))
        }
        s if s == surface_record::SOURCE => {
            let empty = BTreeMap::new();
            let v = surface_record::answer(plan, &empty, index).map_err(err)?;
            Ok(Some(v))
        }
        s if s == canvas_performance::SOURCE => {
            canvas_performance::validate(plan, row.ty).map_err(unavailable)?;
            let empty = BTreeMap::new();
            let v = surface_record::answer(plan, &empty, index).map_err(err)?;
            Ok(Some(v))
        }
        _ => Ok(None),
    }
}

/// Static dataflow analysis matching `runner/src/runner/dated.rs`.
pub(super) fn resources_reading_clock(plan: &Plan, is_placeholder: &[bool]) -> Vec<bool> {
    #[derive(Clone, Copy)]
    enum Ref {
        Slot(usize),
        Derive(usize),
        Resource(usize),
    }
    fn code_refs(plan: &Plan, code: Code) -> Vec<Ref> {
        let mut out = Vec::new();
        for inst in exact_plan::bytecode::instructions(plan.code(code)).flatten() {
            let x = inst.args[0] as usize;
            match inst.op {
                Opcode::LoadSlot => out.push(Ref::Slot(x)),
                Opcode::LoadDerive => out.push(Ref::Derive(x)),
                Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::PendingMoreResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource
                | Opcode::FailureResource => out.push(Ref::Resource(x)),
                _ => {}
            }
        }
        out
    }
    struct Dated {
        slots: Vec<bool>,
        derives: Vec<bool>,
        resources: Vec<bool>,
    }
    impl Dated {
        fn reads(&self, refs: &[Ref]) -> bool {
            refs.iter().any(|r| match *r {
                Ref::Slot(s) => self.slots.get(s).copied().unwrap_or(false),
                Ref::Derive(d) => self.derives.get(d).copied().unwrap_or(false),
                Ref::Resource(r) => self.resources.get(r).copied().unwrap_or(false),
            })
        }
        fn load(&self, i: &exact_plan::bytecode::Instruction) -> bool {
            let x = i.args[0] as usize;
            match i.op {
                Opcode::LoadSlot => self.slots.get(x).copied().unwrap_or(false),
                Opcode::LoadDerive => self.derives.get(x).copied().unwrap_or(false),
                Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::CurrentResource
                | Opcode::HasMoreResource
                | Opcode::CappedResource
                | Opcode::PendingMoreResource
                | Opcode::FailedMoreResource
                | Opcode::FailureMoreResource
                | Opcode::FailureResource => self.resources.get(x).copied().unwrap_or(false),
                _ => false,
            }
        }
        fn mark(row: &mut [bool], i: usize) -> bool {
            match row.get_mut(i) {
                Some(held) if !*held => {
                    *held = true;
                    true
                }
                _ => false,
            }
        }
    }
    fn join(body: &[exact_plan::bytecode::Instruction], at: usize, target: usize) -> usize {
        let first_else = body[at..]
            .iter()
            .position(|i| i.pc >= target)
            .map(|k| at + k);
        match first_else.and_then(|k| k.checked_sub(1)).map(|k| &body[k]) {
            Some(jump) if jump.op == Opcode::Jump && jump.args[0] as usize > target => {
                jump.args[0] as usize
            }
            _ => target,
        }
    }
    fn writes_dated(dated: &mut Dated, body: &[exact_plan::bytecode::Instruction]) -> bool {
        let mut changed = false;
        let (mut statement, mut local) = (false, false);
        let mut branches: Vec<usize> = Vec::new();
        for (n, i) in body.iter().enumerate() {
            branches.retain(|&end| i.pc < end);
            let decided = !branches.is_empty();
            match i.op {
                Opcode::LoadLocal => statement |= local,
                Opcode::JumpIfFalse | Opcode::JumpIfNone if statement => {
                    branches.push(join(body, n, i.args[0] as usize));
                }
                Opcode::BindLocal => {
                    local |= statement || decided;
                    statement = false;
                }
                Opcode::StoreSlot => {
                    if statement || decided {
                        changed |= Dated::mark(&mut dated.slots, i.args[0] as usize);
                    }
                    statement = false;
                }
                Opcode::Send
                | Opcode::Command
                | Opcode::Refresh
                | Opcode::MoreResource
                | Opcode::RetryResource
                | Opcode::Pop => statement = false,
                _ => statement |= dated.load(i),
            }
        }
        changed
    }

    let derives: Vec<Vec<Ref>> = plan
        .derives
        .iter()
        .map(|d| code_refs(plan, d.body))
        .collect();
    let resources: Vec<Vec<Ref>> = plan
        .resources
        .iter()
        .enumerate()
        .map(|(index, row)| {
            if let Some(page) = plan.pagination(exact_plan::ResourcesId(index as u32)) {
                return code_refs(plan, page.query_key_expr);
            }
            row.args
                .iter()
                .flat_map(|arg| code_refs(plan, plan.arg(arg).expr))
                .collect()
        })
        .collect();
    let slots: Vec<Vec<Ref>> = plan
        .slots
        .iter()
        .map(|row| code_refs(plan, row.init))
        .collect();
    let actions: Vec<Vec<exact_plan::bytecode::Instruction>> = plan
        .actions
        .iter()
        .map(|a| {
            exact_plan::bytecode::instructions(plan.code(a.body))
                .map_while(Result::ok)
                .collect()
        })
        .collect();
    let mut dated = Dated {
        slots: vec![false; plan.slots.len()],
        derives: vec![false; plan.derives.len()],
        resources: plan
            .resources
            .iter()
            .map(|r| plan.str(r.source) == "exactTime")
            .collect(),
    };
    loop {
        let mut changed = false;
        for (d, refs) in derives.iter().enumerate() {
            if !dated.derives[d] && dated.reads(refs) {
                changed |= Dated::mark(&mut dated.derives, d);
            }
        }
        for (r, refs) in resources.iter().enumerate() {
            if !dated.resources[r] && dated.reads(refs) {
                changed |= Dated::mark(&mut dated.resources, r);
            }
        }
        for (s, refs) in slots.iter().enumerate() {
            if !dated.slots[s] && dated.reads(refs) {
                changed |= Dated::mark(&mut dated.slots, s);
            }
        }
        for body in &actions {
            changed |= writes_dated(&mut dated, body);
        }
        if !changed {
            break;
        }
    }
    (0..plan.resources.len())
        .map(|r| !is_placeholder.get(r).copied().unwrap_or(false) && dated.reads(&resources[r]))
        .collect()
}
