//! Read one authored assertion against the running plan and its own committed values.
use crate::api::TestValue;
use contract_syntax::{Expr, StateComparison};
use exact_core_engine::CoreEngine;
use exact_plan::{TypeKind, Value};

pub(super) fn read(engine: &CoreEngine, path: &str) -> Result<TestValue, String> {
    let plan = engine.plan();
    let mut parts = path.split('.');
    let root = parts.next().unwrap_or_default();
    let (mut ty, value) = if let Some(row) = plan
        .slots
        .iter()
        .find(|s| s.owner.is_none() && plan.str(s.name) == root)
    {
        (row.ty, engine.slot_by_name(root))
    } else if let Some(row) = plan
        .derives
        .iter()
        .find(|d| d.owner.is_none() && !d.unsettled && plan.str(d.name) == root)
    {
        (row.ty, engine.derive_by_name(root))
    } else if let Some(row) = plan.resources.iter().find(|r| plan.str(r.name) == root) {
        (row.ty, engine.resource_by_name(root))
    } else {
        return Err(format!("no root observation named {root:?}"));
    };
    let mut value = value.ok_or("no committed value")?;
    for _ in 0..=exact_plan::bytecode::MAX_VALUE_DEPTH {
        let row = plan.type_(ty);
        if let Value::Option(Some(inner)) = value {
            ty = row.elem.ok_or("missing option type")?;
            value = inner;
            continue;
        }
        let Some(part) = parts.next() else {
            return match value {
                Value::Number(n) if n.is_finite() => Ok(TestValue::Number(*n)),
                Value::Bool(b) => Ok(TestValue::Bool(*b)),
                Value::Option(None) => Ok(TestValue::None),
                Value::List(items) if items.is_empty() => Ok(TestValue::EmptyList),
                Value::List(_) => Ok(TestValue::NonemptyList),
                _ => value
                    .as_str()
                    .map(|s| TestValue::Text(s.to_owned()))
                    .ok_or_else(|| "expected a scalar or list".into()),
            };
        };
        match value {
            Value::Record(fields) if row.kind == TypeKind::Record => {
                let (index, field) = row
                    .fields
                    .iter()
                    .map(|id| plan.field(id))
                    .enumerate()
                    .find(|(_, f)| plan.str(f.name) == part)
                    .ok_or_else(|| format!("unknown field {part:?}"))?;
                ty = field.ty;
                value = fields.get(index).ok_or("missing field value")?;
            }
            // Contract's `list.length`. A record's own `length` field is read above.
            Value::List(items) if part == "length" => {
                return match parts.next() {
                    None => Ok(TestValue::Number(items.len() as f64)),
                    Some(next) => Err(format!("cannot read {next:?} through a list's length")),
                };
            }
            Value::List(items) => {
                let index = part
                    .parse::<usize>()
                    .ok()
                    .filter(|_| part == "0" || matches!(part.as_bytes().first(), Some(b'1'..=b'9')))
                    .ok_or_else(|| {
                        format!("invalid list index {part:?}: use a position or `length`")
                    })?;
                ty = row.elem.ok_or("missing list element type")?;
                value = items.get(index).ok_or_else(|| {
                    format!("index {index} outside list of length {}", items.len())
                })?;
            }
            _ => return Err(format!("cannot read {part:?} through a scalar or none")),
        }
    }
    Err("state path exceeds the value depth limit".into())
}

fn literal(expr: &Expr) -> Result<TestValue, String> {
    Ok(match expr {
        Expr::Number(n, _) => TestValue::Number(*n),
        Expr::Str(s, _) => TestValue::Text(s.clone()),
        Expr::Bool(b, _) => TestValue::Bool(*b),
        Expr::None(_) => TestValue::None,
        Expr::List(items, _) if items.is_empty() => TestValue::EmptyList,
        _ => return Err("expected a state literal".into()),
    })
}

fn describe(value: &TestValue) -> String {
    match value {
        TestValue::Number(n) => n.to_string(),
        TestValue::Text(s) => format!("{s:?}"),
        TestValue::Bool(b) => b.to_string(),
        TestValue::None => "none".into(),
        TestValue::EmptyList => "[]".into(),
        TestValue::NonemptyList => "a nonempty list".into(),
    }
}

pub(super) fn check(
    result: Result<TestValue, String>,
    comparison: StateComparison,
    expr: &Expr,
) -> Result<(), String> {
    let actual = result?;
    if comparison == StateComparison::In {
        let Expr::List(items, _) = expr else {
            return Err("expected a list of alternatives".into());
        };
        let values = items.iter().map(literal).collect::<Result<Vec<_>, _>>()?;
        return if values.contains(&actual) {
            Ok(())
        } else {
            let choices = values.iter().map(describe).collect::<Vec<_>>().join(", ");
            Err(format!(
                "expected one of {choices}, got {}",
                describe(&actual)
            ))
        };
    }
    let expected = literal(expr)?;
    let (holds, op) = match (&actual, comparison, &expected) {
        (_, StateComparison::Equal, _) => (actual == expected, "=="),
        (TestValue::Number(x), StateComparison::AtLeast, TestValue::Number(y)) => (x >= y, ">="),
        (TestValue::Number(x), StateComparison::AtMost, TestValue::Number(y)) => (x <= y, "<="),
        _ => return Err(format!("expected a number, got {}", describe(&actual))),
    };
    if holds {
        Ok(())
    } else {
        Err(format!(
            "expected {op} {}, got {}",
            describe(&expected),
            describe(&actual)
        ))
    }
}
