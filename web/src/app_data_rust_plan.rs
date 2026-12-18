//! Entry selection and folding used by the optional evaluator.
use super::{app_source, fixed_lifetime, fold, resource_steps};
use crate::{active, plan as web_plan};
use exact_data_seam::{request::Answer, DataError, DataSource, Store, Target};
use exact_plan::{builder::PlanBuilder, Opcode, Plan, Stdlib, TypeKind, TypesId, Value};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Refusal {
    pub id: String,
    pub detail: String,
    pub source: Option<String>,
}

impl Refusal {
    pub fn new(id: &str, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            detail: detail.into(),
            source: None,
        }
    }

    pub fn at(mut self, source: &str) -> Self {
        self.source = Some(source.into());
        self
    }
}

/// The app calls whose arguments the publication entry has.
pub struct Entry<'a> {
    pub(super) plan: &'a Plan,
    known: Vec<bool>,
    name: &'a str,
    names: BTreeSet<&'a str>,
    reads: Vec<exact_plan::bytecode::Instruction>,
}

impl<'a> Entry<'a> {
    pub fn new(plan: &'a Plan) -> Result<Self, Refusal> {
        let view = web_plan::Plan::new(plan);
        let name = plan
            .sources
            .iter()
            .map(|row| plan.str(row.name))
            .find(|name| app_source(plan, name))
            .ok_or_else(|| {
                Refusal::new("web.rust-bake-plan", "The plan selects no Rust data source")
            })?;
        let known: Vec<_> = plan
            .resources
            .iter()
            .enumerate()
            .map(|(i, row)| {
                app_source(plan, plan.str(row.source))
                    && plan.pagination(exact_plan::ResourcesId(i as u32)).is_none()
                    && known_at_entry(&view, row)
            })
            .collect();
        let names: BTreeSet<_> = plan
            .resources
            .iter()
            .zip(&known)
            .filter(|&(_, &known)| known)
            .map(|(row, _)| plan.str(row.source))
            .collect();
        if names.is_empty() {
            let reason = "Arguments are not known at publication";
            let message = plan
                .resources
                .iter()
                .find(|row| plan.str(row.source) == name)
                .map_or_else(
                    || reason.into(),
                    |row| {
                        crate::list_maximum::without_carrier(
                            plan,
                            row.ty,
                            plan.str(row.name),
                            reason,
                        )
                    },
                );
            return Err(Refusal::new("web.rust-bake-carrier", message).at(name));
        }
        let reads = resource_steps(plan)
            .map_err(|reason| Refusal::new("web.rust-bake-plan", reason).at(name))?;
        let entry = Self {
            plan,
            known,
            name,
            names,
            reads,
        };
        entry.check_carrier(&view)?;
        Ok(entry)
    }

    pub fn names(&self) -> &BTreeSet<&'a str> {
        &self.names
    }

    /// Ask the entry's initial resources at the runner seam. An answer whose type
    /// contains records wraps the value in `[orders, value]`, a `Value::Record`.
    /// `orders` is a list of field-name lists in depth-first type order, with
    /// each record before its children and each list or option type followed once.
    pub fn evaluate(
        &self,
        call: impl FnMut(&[u8]) -> Result<Value, Refusal>,
    ) -> Result<Plan, Refusal> {
        let types = self
            .plan
            .sources
            .iter()
            .filter_map(|row| {
                let source = self.plan.str(row.name);
                self.names.contains(source).then_some((source, row.ty))
            })
            .collect();
        let failure = RefCell::new(None);
        let source = Evaluation {
            plan: self.plan,
            known: &self.known,
            types,
            call,
            answers: BTreeMap::new(),
            refusal: &failure,
        };
        let baked = contract::bake(self.plan.clone(), source);
        if let Some(error) = failure.into_inner() {
            return Err(error);
        }
        baked.map_err(|cause| {
            Refusal::new(
                "web.rust-bake-plan",
                format!("The publication entry cannot settle ({cause})"),
            )
            .at(self.name)
        })
    }

    /// Fold the publication answers into the plan after checking its runtime calls.
    pub fn fold(&self, baked: Plan) -> Result<Plan, Refusal> {
        fold(PlanBuilder::from_plan(baked), &self.reads, &self.known)
            .map_err(|reason| Refusal::new("web.rust-bake-plan", reason).at(self.name))
    }

    fn check_carrier(&self, plan: &web_plan::Plan) -> Result<(), Refusal> {
        let refreshing: BTreeSet<_> = self
            .reads
            .iter()
            .filter(|step| step.op == Opcode::Refresh)
            .map(|step| step.args[0] as usize)
            .chain(
                plan.mutation_refreshes
                    .iter()
                    .map(|row| row.resource.0 as usize),
            )
            .chain(
                plan.resources
                    .iter()
                    .filter_map(|row| row.placeholder.map(|id| id.0 as usize)),
            )
            .collect();
        let bytes = self.plan.code_bytes();
        let writes: BTreeSet<_> = exact_plan::bytecode::instructions(&bytes)
            .filter_map(Result::ok)
            .filter(|step| step.op == Opcode::StoreSlot)
            .map(|step| step.args[0] as u32)
            .chain(plan.mutations.iter().map(|row| row.slot.0))
            .collect();
        for (index, (row, &known)) in plan.resources.iter().zip(&self.known).enumerate() {
            let source = plan.str(row.source);
            if app_source(plan, source)
                && (!known
                    || refreshing.contains(&index)
                    || active::resource_inputs(plan, row).any(|body| {
                        !active::access(plan, body, Opcode::LoadSlot).is_disjoint(&writes)
                    }))
            {
                return Err(Refusal::new(
                    "web.rust-bake-carrier",
                    crate::list_maximum::without_carrier(
                        plan,
                        row.ty,
                        plan.str(row.name),
                        "The source still needs a carrier for runtime arguments or refresh",
                    ),
                )
                .at(source));
            }
        }
        if let Some((source, row)) = exact_plan::bytecode::instructions(&bytes)
            .filter_map(Result::ok)
            .filter(|step| step.op == Opcode::Send)
            .find_map(|step| {
                let source = plan.str(exact_plan::StrId(step.args[1] as u32));
                app_source(plan, source).then(|| (source, &plan.mutations[step.args[0] as usize]))
            })
        {
            return Err(Refusal::new(
                "web.rust-bake-carrier",
                crate::list_maximum::without_carrier(
                    plan,
                    row.ty,
                    plan.str(row.name),
                    "An app mutation needs a runtime carrier",
                ),
            )
            .at(source));
        }
        Ok(())
    }
}

fn known_at_entry(plan: &web_plan::Plan, row: &exact_plan::ResourcesRow) -> bool {
    if !fixed_lifetime(row) {
        return false;
    }
    let mut pending: Vec<_> = active::resource_inputs(plan, row).collect();
    let mut slots = BTreeSet::new();
    while !pending.is_empty() {
        for op in active::walk(plan, std::mem::take(&mut pending)) {
            if super::reads_page(plan, &op) {
                return false;
            }
            let index = op.args[0] as usize;
            match op.op {
                Opcode::LoadSlot => {
                    let slot = &plan.slots[index];
                    if slot.persist
                        || slot.owner.is_some()
                        || slot.late
                        || plan.router == Some(exact_plan::SlotsId(index as u32))
                    {
                        return false;
                    }
                    if slots.insert(index) {
                        pending.push(slot.init);
                    }
                }
                Opcode::LoadResource
                | Opcode::CurrentResource
                | Opcode::PendingResource
                | Opcode::FailedResource
                | Opcode::FailureResource => {
                    let input = &plan.resources[index];
                    if !fixed_lifetime(input) || !app_source(plan, plan.str(input.source)) {
                        return false;
                    }
                }
                Opcode::LoadDerive if plan.derives[index].owner.is_some() => return false,
                Opcode::LoadParam
                | Opcode::LoadBound
                | Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::NativeProps
                | Opcode::PendingMutation
                | Opcode::FailedMutation
                | Opcode::FailureMutation => return false,
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(index as u8),
                        Some(
                            Stdlib::PerformanceNow
                                | Stdlib::SharedFiles
                                | Stdlib::T
                                | Stdlib::Frame
                                | Stdlib::Measure
                                | Stdlib::RangeFrame
                                | Stdlib::ElementFromPoint
                                | Stdlib::ElementsFromPoint
                                | Stdlib::QuerySelectorAll
                        )
                    ) =>
                {
                    return false
                }
                _ => {}
            }
        }
    }
    true
}

struct Evaluation<'a, F> {
    plan: &'a exact_plan::Plan,
    known: &'a [bool],
    types: BTreeMap<&'a str, TypesId>,
    call: F,
    answers: BTreeMap<Vec<u8>, Value>,
    refusal: &'a RefCell<Option<Refusal>>,
}

fn record_type(plan: &Plan, ty: TypesId) -> Option<&exact_plan::TypesRow> {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Record => Some(row),
        TypeKind::List | TypeKind::Option => record_type(plan, row.elem?),
        _ => None,
    }
}

fn check_orders<'a>(
    plan: &Plan,
    row: &exact_plan::TypesRow,
    orders: &mut impl Iterator<Item = &'a Value>,
) -> Result<(), Refusal> {
    let expected: Vec<_> = row
        .fields
        .iter()
        .map(|id| plan.str(plan.field(id).name))
        .collect();
    let actual = match orders.next() {
        Some(Value::List(names)) => names.iter().map(Value::as_str).collect::<Option<Vec<_>>>(),
        _ => None,
    };
    if actual.as_deref() != Some(&expected) {
        let actual = actual.map_or_else(|| "no field names".into(), |names| format!("{names:?}"));
        return Err(Refusal::new(
            "web.rust-bake-type",
            format!("Shape {} declares {expected:?}. Rust answers with {actual}. Match the Rust field order to the shape", plan.str(row.name)),
        ));
    }
    for field in row.fields.iter() {
        if let Some(child) = record_type(plan, plan.field(field).ty) {
            check_orders(plan, child, orders)?;
        }
    }
    Ok(())
}

fn checked_answer(plan: &Plan, ty: TypesId, answer: Value) -> Result<Value, Refusal> {
    let value = if let Some(row) = record_type(plan, ty) {
        let (orders, value) = match &answer {
            Value::Record(parts) => match parts.as_ref() {
                [Value::List(orders), value] => (orders.as_ref(), value),
                _ => (&[][..], &answer),
            },
            _ => (&[][..], &answer),
        };
        let mut orders = orders.iter();
        check_orders(plan, row, &mut orders)?;
        if orders.next().is_some() {
            return Err(Refusal::new(
                "web.rust-bake-type",
                format!("Shape {} has extra Rust field orders. Supply one order per record in the shape", plan.str(row.name)),
            ));
        }
        value.clone()
    } else {
        answer
    };
    if !value.conforms(plan, ty) {
        return Err(Refusal::new(
            "web.rust-bake-type",
            exact_plan::mismatch(plan, &value, ty),
        ));
    }
    Ok(value)
}

impl<F> DataSource for Evaluation<'_, F>
where
    F: FnMut(&[u8]) -> Result<Value, Refusal>,
{
    fn answer_for(
        &mut self,
        target: Target,
        _: &mut Store,
        name: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if !matches!(target, Target::Resource(index)
            if self.known.get(index) == Some(&true))
        {
            return Err(DataError::Unavailable(format!(
                "{name} has no fixed entry arguments"
            )));
        }
        self.query(name, args).map(Answer::Now)
    }

    fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, DataError> {
        let Some(&ty) = self.types.get(name) else {
            return Err(DataError::Unavailable(format!(
                "{name} has no publication answer"
            )));
        };
        if let Some(error) = &*self.refusal.borrow() {
            return Err(DataError::Unavailable(error.detail.clone()));
        }
        let request = Value::record(vec![Value::str(name), Value::list(args.to_vec())]).to_bytes();
        if let Some(value) = self.answers.get(&request) {
            return Ok(value.clone());
        }
        match (self.call)(&request).and_then(|value| checked_answer(self.plan, ty, value)) {
            Ok(value) => {
                self.answers.insert(request, value.clone());
                Ok(value)
            }
            Err(mut error) => {
                if error.source.is_none() {
                    error.source = Some(name.into());
                }
                let detail = error.detail.clone();
                self.refusal.replace(Some(error));
                Err(DataError::Unavailable(detail))
            }
        }
    }
}
