//! Lazy derive unfolding for `expr::finite()` (`LLP 1243.001` D2).
//!
//! When `derive_cache` is enabled, branch-condition derives inside `expr::finite()`
//! emit `dN(...)` calls without recursively unfolding the derive's entire DAG,
//! while value-position derives unfold on demand to prove finite literal alternatives.

use super::{capture_thunk, entry, known, lower_checked, Checked, Condition, Entry, Scope};
use crate::plan::Plan;
use exact_plan::bytecode::instructions;
use exact_plan::{ArmsId, Code, Opcode, TypeKind, Value};
use std::collections::{BTreeMap, HashMap};

pub(super) fn concat_choices(left: &Entry, right: &Entry) -> Option<Entry> {
    fn join<'a>(
        left: &'a Entry,
        right: &'a Entry,
        path: &mut BTreeMap<&'a str, bool>,
    ) -> Option<Entry> {
        let selected = |mut entry: &'a Entry| {
            while let Some((condition, yes, no)) = entry.choice.as_deref() {
                entry = match path.get(condition.key()) {
                    Some(true) => yes,
                    Some(false) => no,
                    None => break,
                };
            }
            entry
        };
        let (left, right) = (selected(left), selected(right));
        let choice = left.choice.as_deref().or(right.choice.as_deref());
        if let Some((condition, ..)) = choice {
            let mut branch = |taken| {
                if condition.taken.is_some_and(|known| known != taken) {
                    return Some(Entry::default());
                }
                path.insert(condition.key(), taken);
                let joined = join(left, right, path);
                path.remove(condition.key());
                joined
            };
            let (yes, no) = (branch(true)?, branch(false)?);
            let mut result = entry(
                Condition::select(&condition.js, condition.taken, &yes.js, &no.js),
                true,
            );
            result.choice = Some(std::rc::Rc::new((condition.clone(), yes, no)));
            Some(result)
        } else {
            let left = left.value.as_ref()?.as_str()?;
            let right = right.value.as_ref()?.as_str()?;
            known(Value::str(&format!("{left}{right}")))
        }
    }
    join(left, right, &mut BTreeMap::new())
}

/// Preserve the literal parts of interpolations. Only numeric holes may reach CSS.
#[derive(Clone)]
pub(super) struct Template {
    shape: String,
    slots: Vec<String>,
}

impl Template {
    pub(super) fn slot(js: String) -> Entry {
        Entry {
            template: Some(Box::new(Self {
                shape: "#".into(),
                slots: vec![js.clone()],
            })),
            ..super::entry(format!("String({js})"), true)
        }
    }

    pub(super) fn join(left: &Entry, right: &Entry) -> Option<Box<Self>> {
        let part = |e: &Entry| {
            if let Some(template) = &e.template {
                return Some(template.clone());
            }
            let text = e.value.as_ref()?.as_str()?;
            (!text.contains('#')).then(|| {
                Box::new(Self {
                    shape: text.into(),
                    slots: vec![],
                })
            })
        };
        let mut result = part(left)?;
        let next = part(right)?;
        result.shape.push_str(&next.shape);
        result.slots.extend(next.slots);
        Some(result)
    }
}

fn checked_number(js: &str, prop: &str, signed: bool) -> String {
    let domain = if signed { "" } else { "||v<0" };
    format!(
        "((v)=>{{if(!Number.isFinite(v){domain})throw Error('Invalid {prop}');return v}})({js})"
    )
}

fn numeric_css(
    id: exact_kernel_style::StyleId,
    value: &Entry,
    length: bool,
    map: &mut impl FnMut(&Value) -> Checked<String>,
) -> Checked<String> {
    use exact_kernel_style::StyleId::*;
    let prop = crate::projection::styles::css_name(id);
    let checked = |js: &str, signed: bool| checked_number(js, prop, signed);
    let mut css = format!("'{prop}:'");
    let comparison = length
        && value.template.as_ref().is_some_and(|t| {
            ["min(", "max(", "clamp("]
                .iter()
                .any(|prefix| t.shape.starts_with(prefix))
        });
    if comparison || matches!(id, Translate | GridTemplateColumns | GridTemplateRows) {
        let error = || format!("{prop} needs numeric slots in a fixed template");
        let template = value.template.as_ref().ok_or_else(error)?;
        let signed = id == Translate;
        let valid = |number: &str| {
            number == "#"
                || number
                    .parse::<f64>()
                    .is_ok_and(|v| v.is_finite() && (signed || v >= 0.0))
        };
        let px = |part: &str| part.strip_suffix("px").is_some_and(valid);
        let shape = template.shape.as_str();
        let parts = shape.split_ascii_whitespace().collect::<Vec<_>>();
        let accepted = match id {
            Translate => (1..=2).contains(&parts.len()) && parts.iter().all(|s| px(s)),
            _ => {
                (1..=16).contains(&parts.len())
                    && parts
                        .iter()
                        .all(|s| px(s) || s.strip_suffix("fr").is_some_and(valid))
            }
        };
        if !accepted {
            // The style parser checks named tracks and comparisons. Only
            // finite pixel counts may replace the probe in the same grammar.
            if signed
                || template.slots.is_empty()
                || !shape
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" #,%.[]()+-".contains(&b))
                || !shape
                    .split('#')
                    .skip(1)
                    .all(|suffix| suffix.starts_with("px"))
            {
                return Err(error());
            }
            map(&Value::str(&shape.replace('#', "100")))?;
        }
        let mut parts = shape.split('#');
        css.push_str(&format!(
            "+{}",
            crate::resource::quote(parts.next().unwrap())
        ));
        for (slot, suffix) in template.slots.iter().zip(parts) {
            css.push_str(&format!(
                "+{}+{}",
                checked(slot, signed),
                crate::resource::quote(suffix)
            ));
        }
        Ok(format!("({css}+';')"))
    } else {
        let signed = matches!(id, Left | Right | Top | Bottom | Scale | Order | Rotate)
            || crate::bindings::styles::margin(id);
        let (number, unit) = match value.template.as_deref() {
            Some(template) if length => {
                if let Some(n) = template
                    .shape
                    .strip_prefix("calc(")
                    .and_then(|s| s.strip_suffix("% / #)"))
                    .and_then(|s| s.parse::<u32>().ok())
                {
                    map(&Value::str("1%"))?;
                    let divisor = checked(&template.slots[0], false);
                    let percent = checked(&format!("{n}/({divisor})"), false);
                    return Ok(format!("({css}+{percent}+'%;')"));
                }
                let unit = match template.shape.as_str() {
                    "#%" => {
                        // A percent alternative on the document root selects its viewport basis.
                        map(&Value::str("1%"))?;
                        "%"
                    }
                    "#px" => "px",
                    _ => {
                        return Err(format!(
                            "{prop} needs a number or a numeric slot followed by px or %"
                        ))
                    }
                };
                (template.slots[0].as_str(), unit)
            }
            _ if matches!(id, FlexGrow | FlexShrink | Scale | Order) => (value.js.as_str(), ""),
            _ if id == Rotate => (value.js.as_str(), "deg"),
            _ => (value.js.as_str(), "px"),
        };
        Ok(format!("({css}+{}+'{unit};')", checked(number, signed)))
    }
}

/// Precomputed per-plan derive facts used by `expr::finite()` lazy unfolding.
#[derive(Default)]
pub(crate) struct DeriveFacts {
    pub(crate) const_derives: Vec<bool>,
}

impl DeriveFacts {
    pub(crate) fn compute(plan: &Plan) -> Self {
        let n = plan.derives.len();
        let mut const_derives = vec![false; n];
        let mut visiting = vec![0u8; n]; // 0 = unvisited, 1 = visiting, 2 = done
        for i in 0..n {
            is_const_derive(plan, i, &mut const_derives, &mut visiting);
        }
        Self { const_derives }
    }
}

fn is_const_derive(plan: &Plan, id: usize, memo: &mut [bool], state: &mut [u8]) -> bool {
    if state[id] == 2 {
        return memo[id];
    }
    if state[id] == 1 {
        return false;
    }
    state[id] = 1;
    let d = &plan.derives[id];
    if d.owner.is_some() {
        memo[id] = false;
        state[id] = 2;
        return false;
    }
    let mut is_const = true;
    for op in instructions(plan.code(d.body)) {
        let Ok(inst) = op else {
            is_const = false;
            break;
        };
        match inst.op {
            Opcode::LoadSlot
            | Opcode::LoadResource
            | Opcode::PendingResource
            | Opcode::FailedResource
            | Opcode::FailureResource
            | Opcode::CurrentResource
            | Opcode::HasMoreResource
            | Opcode::CappedResource
            | Opcode::PendingMoreResource
            | Opcode::FailedMoreResource
            | Opcode::FailureMoreResource
            | Opcode::PendingMutation
            | Opcode::FailedMutation
            | Opcode::FailureMutation
            | Opcode::LoadItem
            | Opcode::LoadIndex
            | Opcode::LoadBound
            | Opcode::LoadParam
            | Opcode::Command
            | Opcode::NativeProps => {
                is_const = false;
                break;
            }
            Opcode::Call if inst.args[0] as u32 == exact_plan::Stdlib::PerformanceNow as u32 => {
                is_const = false;
                break;
            }
            Opcode::LoadDerive => {
                let child = inst.args[0] as usize;
                if child >= memo.len() || !is_const_derive(plan, child, memo, state) {
                    is_const = false;
                    break;
                }
            }
            _ => {}
        }
    }
    memo[id] = is_const;
    state[id] = 2;
    is_const
}

/// Unfold a lazy derive entry on demand when it is consumed in a value position
/// (`Concat` under `string_choices`, `Field`, `Unwrap`, or a leaf of `finite::visit`).
pub(super) fn unfold_lazy_entry(
    plan: &Plan,
    entry: &Entry,
    scope: &Scope,
    traps: &mut bool,
) -> Checked<Option<Entry>> {
    let Some((id, owner)) = entry.lazy_derive else {
        return Ok(None);
    };
    let d = &plan.derives[id as usize];
    let owner_scope = scope.owner(plan, owner)?;
    let mut unfolded = lower_checked(plan, d.body, &owner_scope, None, traps, None)?;
    unfolded.js = entry.js.clone();
    if scope.string_choices && unfolded.condition_key.is_none() {
        unfolded.condition_key = Some(entry.js.clone());
    }
    unfolded.option = entry.option;
    Ok(Some(unfolded))
}

/// Evaluate `expr::finite()` with on-demand lazy derive unfolding for value leaves
/// while keeping branch conditions as short `dN(...)` calls.
pub(super) fn finite_lower(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    map: &mut impl FnMut(&Value) -> Checked<String>,
) -> Checked<(String, bool)> {
    if scope.string_choices {
        if let Some(value) = crate::bindings::fixed_value(plan, code) {
            return Ok((map(&value)?, false));
        }
    }
    struct VisitCx<'a, 'p> {
        plan: &'a Plan<'p>,
        scope: &'a Scope,
        traps: &'a mut bool,
        unfolded_cache: HashMap<(u32, u32), Entry>,
    }

    fn visit<'a>(
        value: &Entry,
        dimension: bool,
        path: &mut BTreeMap<String, bool>,
        cx: &mut VisitCx<'_, '_>,
        map: &mut impl FnMut(&Value) -> Checked<String>,
    ) -> Checked<String> {
        if let Some((condition, yes, no)) = value.choice.as_deref() {
            let cond_key = condition.key().to_owned();
            if let Some(taken) = condition.taken {
                let chosen = visit(if taken { yes } else { no }, dimension, path, cx, map)?;
                return Ok(format!("({},{chosen})", condition.js));
            }
            if dimension {
                if let Some(&test) = path.get(&cond_key) {
                    return visit(if test { yes } else { no }, dimension, path, cx, map);
                }
                path.insert(cond_key.clone(), true);
            }
            let yes = visit(yes, dimension, path, cx, map)?;
            if dimension {
                path.insert(cond_key.clone(), false);
            }
            let no = visit(no, dimension, path, cx, map)?;
            if dimension {
                path.remove(&cond_key);
            }
            Ok(format!("({}?{yes}:{no})", condition.js))
        } else if let Some(value) = &value.value {
            map(value)
        } else if let Some((id, owner)) = value.lazy_derive {
            let owner_scope = cx.scope.owner(cx.plan, owner)?;
            let cache_key = (id, owner_scope.shift());
            let unfolded = if let Some(cached) = cx.unfolded_cache.get(&cache_key) {
                cached.clone()
            } else {
                let d = &cx.plan.derives[id as usize];
                let mut u = lower_checked(cx.plan, d.body, &owner_scope, None, cx.traps, None)?;
                u.option = value.option;
                cx.unfolded_cache.insert(cache_key, u.clone());
                u
            };
            visit(&unfolded, dimension, path, cx, map)
        } else if let Some(id) = cx.scope.svg_length {
            use exact_kernel_style::StyleId::{X, Y};
            *cx.traps = true;
            Ok(checked_number(
                &value.js,
                crate::projection::styles::css_name(id),
                matches!(id, X | Y),
            ))
        } else if let Some(id) = cx.scope.numeric_style {
            *cx.traps = true;
            numeric_css(id, value, dimension, map)
        } else if let Some(id) = cx.scope.swatch {
            *cx.traps = true;
            let name = crate::projection::styles::css_name(id);
            let mut tokens = String::new();
            if let Some(slot) = value.slot.filter(|_| !cx.plan.theme.is_empty()) {
                for token in crate::option_color::tokens(cx.plan, slot) {
                    let css = map(&Value::str(token))?;
                    let key = crate::resource::quote(token);
                    tokens.push_str(&format!("if(v==={key})return {css};"));
                }
            }
            Ok(format!(
                "((v)=>{{{tokens}if(typeof v!=='string'||!/^#[0-9a-fA-F]{{6}}$/.test(v))throw Error('Expected #RRGGBB');return '{name}:'+v+';'}})({})",
                value.js
            ))
        } else {
            Err("value needs finite constant alternatives; replace the unbounded result with literal arms".into())
        }
    }

    let mut scope = scope.clone();
    scope.alternatives = true;
    #[cfg(test)]
    let use_lazy = !plan.facts.inline_finite_conditions_seed.get();
    #[cfg(not(test))]
    let use_lazy = true;
    scope.lazy_conditions = use_lazy;
    let mut traps = false;
    let value = lower_checked(plan, code, &scope, None, &mut traps, None)?;
    let mut cx = VisitCx {
        plan,
        scope: &scope,
        traps: &mut traps,
        unfolded_cache: HashMap::new(),
    };
    if scope.string_choices {
        let mut checked = BTreeMap::<String, String>::new();
        let js = visit(&value, true, &mut BTreeMap::new(), &mut cx, &mut |value| {
            let Some(text) = value.as_str() else {
                return map(value);
            };
            if let Some(css) = checked.get(text) {
                return Ok(css.clone());
            }
            let css = map(value)?;
            checked.insert(text.into(), css.clone());
            Ok(css)
        })?;
        Ok((js, traps))
    } else {
        let js = visit(&value, false, &mut BTreeMap::new(), &mut cx, map)?;
        Ok((js, traps))
    }
}

/// Helper for `LoadDerive` under `scope.lazy_conditions`: returns a lazy `Entry` that calls
/// `dN(...)` without recursing into `d.body` when the derive is not required to be eagerly
/// unfolded as a compile-time constant.
pub(super) fn lazy_derive_entry(
    plan: &Plan,
    id: u32,
    scope: &Scope,
    traps: &mut bool,
    option: bool,
) -> Checked<Option<Entry>> {
    if !scope.lazy_conditions
        || !plan.facts.derive_cache.get()
        || scope.component_def.is_some()
        || capture_thunk(plan, &plan.derives[id as usize])
    {
        return Ok(None);
    }
    let facts = plan
        .facts
        .derive_facts
        .get_or_init(|| DeriveFacts::compute(plan));
    if (scope.string_choices || scope.finite_items)
        && facts
            .const_derives
            .get(id as usize)
            .copied()
            .unwrap_or(false)
    {
        return Ok(None);
    }
    let d = &plan.derives[id as usize];
    // A direct Boolean alias retains the condition identity of its source.
    // Expanding an alias follows one edge, even when the source is a cached derive.
    if scope.string_choices
        && plan.type_(d.ty).kind == TypeKind::Bool
        && matches!(
            crate::bindings::stops::direct_read(plan, d.body),
            Some((Opcode::LoadSlot | Opcode::LoadDerive, _))
        )
    {
        return Ok(None);
    }
    let js = crate::derive::call(plan, id, scope)?;
    let t = plan.type_(d.ty);
    let payload = t
        .elem
        .filter(|_| t.kind == TypeKind::Option)
        .unwrap_or(d.ty);
    *traps |= crate::derive::read_may_refuse(plan, id)
        || (plan.type_(payload).kind == TypeKind::Number && crate::resource::guarded(plan, None));
    Ok(Some(Entry {
        condition_key: scope.string_choices.then(|| js.clone()),
        option,
        lazy_derive: Some((id, d.owner)),
        ..super::entry(js, false)
    }))
}

#[allow(dead_code)]
pub(super) fn _keep_arms_import(_: Option<ArmsId>, _: &Condition) {}
