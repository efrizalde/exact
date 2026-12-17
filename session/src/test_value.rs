//! Read one authored assertion against the running plan and its own committed values.
use crate::api::{TestFailure, TestValue};
use contract_syntax::{Expr, StateComparison};
use exact_core_engine::CoreEngine;
use exact_plan::{TypeKind, Value};

pub(super) fn read(engine: &CoreEngine, path: &str) -> Result<TestValue, String> {
    let plan = engine.plan();
    let mut parts = path.split('.').peekable();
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
    // Follow the declared types even after the first missing value. A later
    // invalid segment must still refuse the wait before the clock moves.
    let mut value = value.ok_or_else(|| "no committed value".to_string());
    for _ in 0..=exact_plan::bytecode::MAX_VALUE_DEPTH {
        let row = plan.type_(ty);
        if row.kind == TypeKind::Option {
            ty = row.elem.ok_or("missing option type")?;
            value = match value {
                Ok(Value::Option(Some(inner))) => Ok(inner),
                Ok(Value::Option(None)) => match parts.peek() {
                    None => return Ok(TestValue::None),
                    Some(part) => Err(format!("cannot read {part:?} through none")),
                },
                Err(why) => Err(why),
                _ => return Err("missing option value".into()),
            };
            continue;
        }
        let Some(part) = parts.next() else {
            return Ok(value.and_then(leaf).unwrap_or_else(TestValue::Unavailable));
        };
        match row.kind {
            TypeKind::Record => {
                let (index, field) = row
                    .fields
                    .iter()
                    .map(|id| plan.field(id))
                    .enumerate()
                    .find(|(_, f)| plan.str(f.name) == part)
                    .ok_or_else(|| format!("unknown field {part:?}"))?;
                ty = field.ty;
                if let Ok(current) = value {
                    let Value::Record(fields) = current else {
                        return Err("missing record value".into());
                    };
                    value = Ok(fields.get(index).ok_or("missing field value")?);
                }
            }
            // Contract's `list.length`. A record's own `length` field is read above.
            TypeKind::List if part == "length" => {
                if let Some(next) = parts.next() {
                    return Err(format!("cannot read {next:?} through a list's length"));
                }
                return Ok(value
                    .and_then(|v| match v {
                        Value::List(items) => Ok(TestValue::Number(items.len() as f64)),
                        _ => Err("missing list value".into()),
                    })
                    .unwrap_or_else(TestValue::Unavailable));
            }
            TypeKind::List => {
                let index = part
                    .parse::<usize>()
                    .ok()
                    .filter(|_| part == "0" || matches!(part.as_bytes().first(), Some(b'1'..=b'9')))
                    .ok_or_else(|| {
                        format!("invalid list index {part:?}: use a position or `length`")
                    })?;
                ty = row.elem.ok_or("missing list element type")?;
                if let Ok(current) = value {
                    let Value::List(items) = current else {
                        return Err("missing list value".into());
                    };
                    value = items.get(index).ok_or_else(|| {
                        format!("index {index} outside list of length {}", items.len())
                    });
                }
            }
            _ => return Err(format!("cannot read {part:?} through a scalar")),
        }
    }
    Err("state path exceeds the value depth limit".into())
}

fn leaf(value: &Value) -> Result<TestValue, String> {
    match value {
        Value::Number(n) if n.is_finite() => Ok(TestValue::Number(*n)),
        Value::Bool(b) => Ok(TestValue::Bool(*b)),
        Value::List(items) if items.is_empty() => Ok(TestValue::EmptyList),
        Value::List(_) => Ok(TestValue::NonemptyList),
        Value::Record(_) => Err("the current value is a record".into()),
        _ => value
            .as_str()
            .map(|s| TestValue::Text(s.to_owned()))
            .ok_or_else(|| "expected a scalar or list".into()),
    }
}

pub(super) fn failure(engine: &CoreEngine, work: &crate::state::Seen) -> Option<TestFailure> {
    let target = &work.target;
    let (send, message) = if let Some(message) = engine.failed_send(target) {
        (true, message)
    } else {
        let (_, message) = engine
            .failed_resources()
            .into_iter()
            .find(|(name, _)| name == target)?;
        (false, message)
    };
    Some(TestFailure {
        ticket: work.capability.ticket,
        target: target.clone(),
        send,
        message,
    })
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

pub(super) fn describe(value: &TestValue) -> String {
    match value {
        TestValue::Number(n) => n.to_string(),
        TestValue::Text(s) => format!("{s:?}"),
        TestValue::Bool(b) => b.to_string(),
        TestValue::None => "none".into(),
        TestValue::EmptyList => "[]".into(),
        TestValue::NonemptyList => "a nonempty list".into(),
        TestValue::Unavailable(why) => why.clone(),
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
