//! Length admission for the browser's list and positional record values.
use crate::plan::Plan;
use exact_plan::{TypeKind, TypesId};

pub(crate) enum Carrier {
    Transaction,
    Resource,
    Route,
    ScalarRegion,
}

pub(crate) fn runtime(plan: &Plan, development: bool, carrier: Carrier) -> String {
    if !plan.facts.list_maximum.get() {
        return String::new();
    }
    let narrow = match carrier {
        Carrier::Resource => !crate::resource::sources::extended(plan),
        Carrier::Transaction | Carrier::Route | Carrier::ScalarRegion => false,
    };
    // Reply decoders already admit arrays. Visit state arrives without that check.
    let array = if plan.slots.iter().any(|slot| contains(plan, slot.ty)) {
        "if(!Array.isArray(v))throw Error('expected list');"
    } else {
        ""
    };
    let count = if development {
        "$work.maxima=($work.maxima||0)+1;"
    } else {
        ""
    };
    let (parameter, refusal) = if narrow {
        ("", "0")
    } else {
        (
            ",p",
            "Error(p+': '+'list length '+v.length+' exceeds the declared maximum '+n)",
        )
    };
    format!(
        "function $max(v,n{parameter}){{{array}{count}if(v.length>n)throw {refusal};return v;}}"
    )
}

pub(crate) fn route_helpers(plan: &Plan, script: &mut String) {
    script.push_str(crate::expr::finite_helper(plan));
    script.push_str(&runtime(plan, false, Carrier::Route));
}

pub(crate) fn limit(plan: &Plan, ty: TypesId, value: &str, path: Option<&str>) -> String {
    let Some(maximum) = plan.list_maximum(ty) else {
        return value.into();
    };
    plan.facts.list_maximum.set(true);
    match path {
        Some(path) => format!("$max({value},{maximum},{})", crate::resource::quote(path)),
        None => format!("$max({value},{maximum})"),
    }
}

pub(crate) fn contains(plan: &Plan, ty: TypesId) -> bool {
    if plan.list_maxima.is_empty() {
        return false;
    }
    let row = plan.type_(ty);
    plan.list_maximum(ty).is_some()
        || row.elem.is_some_and(|elem| contains(plan, elem))
        || (row.kind == TypeKind::Record
            && row
                .fields
                .iter()
                .any(|id| contains(plan, plan.field(id).ty)))
}

/// Keep the original value and check only the branches that carry a limit.
pub(crate) fn admit(plan: &Plan, ty: TypesId, value: String, path: &str) -> String {
    if plan.list_maxima.is_empty() {
        return value;
    }
    let Some(check) = check(plan, ty, "v", path) else {
        return value;
    };
    if plan.list_maximum(ty).is_some()
        && !plan.type_(ty).elem.is_some_and(|elem| contains(plan, elem))
    {
        limit(plan, ty, &value, Some(path))
    } else {
        format!("(v=>({check},v))({value})")
    }
}

/// The compiler proves the bounds beneath list elements in typed writes.
pub(crate) fn write(plan: &Plan, ty: TypesId, value: String, path: &str) -> String {
    if plan.list_maxima.is_empty() {
        return value;
    }
    let mut list = ty;
    while let (TypeKind::Option, Some(element)) = (plan.type_(list).kind, plan.type_(list).elem) {
        list = element;
    }
    match plan.list_maximum(list) {
        None => value,
        Some(_) if list == ty => limit(plan, list, &value, Some(path)),
        Some(_) => {
            let admitted = limit(plan, list, "v", Some(path));
            format!("(v=>v==null?v:{admitted})({value})")
        }
    }
}

fn check(plan: &Plan, ty: TypesId, value: &str, path: &str) -> Option<String> {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::List => {
            let array = limit(plan, ty, value, Some(path));
            match check(plan, row.elem?, "item", &format!("{path}[]")) {
                Some(element) => Some(format!("{array}.forEach(item=>{element})")),
                None => plan.list_maximum(ty).map(|_| array),
            }
        }
        TypeKind::Option => {
            let inner = check(plan, row.elem?, value, path)?;
            Some(format!("({value}==null||({inner}))"))
        }
        TypeKind::Record => {
            let checks = row
                .fields
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let field = plan.field(id);
                    check(
                        plan,
                        field.ty,
                        &format!("{value}[{i}]"),
                        &format!("{path}.{}", plan.str(field.name)),
                    )
                })
                .collect::<Vec<_>>();
            (!checks.is_empty()).then(|| format!("({})", checks.join(",")))
        }
        _ => None,
    }
}

pub(crate) fn without_carrier(
    plan: &exact_plan::Plan,
    ty: TypesId,
    name: &str,
    reason: &str,
) -> String {
    if plan.list_maxima.is_empty() {
        return reason.into();
    }
    fn first(
        plan: &exact_plan::Plan,
        ty: TypesId,
        path: &str,
    ) -> Option<(String, std::num::NonZeroU32)> {
        if let Some(maximum) = plan.list_maximum(ty) {
            return Some((path.into(), maximum));
        }
        let row = plan.type_(ty);
        match row.kind {
            TypeKind::Option => first(plan, row.elem?, path),
            TypeKind::List => first(plan, row.elem?, &format!("{path}[]")),
            TypeKind::Record => row.fields.iter().find_map(|field| {
                let field = plan.field(field);
                first(plan, field.ty, &format!("{path}.{}", plan.str(field.name)))
            }),
            _ => None,
        }
    }
    first(plan, ty, name).map_or_else(
        || reason.into(),
        |(path, maximum)| format!(
            "{reason}. The list `{path}` declares a maximum of {maximum} and this entry has no enforcing carrier"
        ),
    )
}
