//! Read one authored assertion against the running plan and its own committed values.
use crate::api::{Op, TestComparison, TestFailure, TestValue};
use contract_syntax::{Expr, StateComparison};
use exact_core_engine::CoreEngine;
use exact_plan::{TypeKind, Value};
use std::borrow::Cow;

enum Observed<'a> {
    Found(Cow<'a, Value>),
    Missing(String),
}

fn unwrapped(mut value: &Value) -> &Value {
    while let Value::Option(Some(inner)) = value {
        value = inner;
    }
    value
}

pub(super) fn read(engine: &CoreEngine, path: &str) -> Result<TestValue, String> {
    Ok(match resolve(engine, path)? {
        Observed::Found(v) => leaf(unwrapped(&v)).unwrap_or_else(TestValue::Unavailable),
        Observed::Missing(why) => TestValue::Unavailable(why),
    })
}

fn resolve<'a>(engine: &'a CoreEngine, path: &str) -> Result<Observed<'a>, String> {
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
        let Some(part) = parts.peek().copied() else {
            return Ok(match value {
                Ok(v) => Observed::Found(Cow::Borrowed(v)),
                Err(why) => Observed::Missing(why),
            });
        };
        let row = plan.type_(ty);
        if row.kind == TypeKind::Option {
            ty = row.elem.ok_or("missing option type")?;
            value = match value {
                Ok(Value::Option(Some(inner))) => Ok(inner),
                Ok(Value::Option(None)) => Err(format!("cannot read {part:?} through none")),
                Err(why) => Err(why),
                _ => return Err("missing option value".into()),
            };
            continue;
        }
        parts.next();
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
                return Ok(match value {
                    Ok(Value::List(items)) => {
                        Observed::Found(Cow::Owned(Value::Number(items.len() as f64)))
                    }
                    Ok(_) => return Err("missing list value".into()),
                    Err(why) => Observed::Missing(why),
                });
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
        Value::Option(None) => Ok(TestValue::None),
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
        Expr::Some(v, _) => TestValue::Some(Box::new(literal(v)?)),
        Expr::List(items, _) => {
            TestValue::List(items.iter().map(literal).collect::<Result<_, _>>()?)
        }
        _ => return Err("expected a state literal".into()),
    })
}

pub(super) fn describe(value: &TestValue) -> String {
    match value {
        TestValue::Number(n) => n.to_string(),
        TestValue::Text(s) => format!("{s:?}"),
        TestValue::Bool(b) => b.to_string(),
        TestValue::None => "none".into(),
        TestValue::Some(inner) => format!("some({})", describe(inner)),
        TestValue::List(items) => format!(
            "[{}]",
            items.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        TestValue::EmptyList => "[]".into(),
        TestValue::NonemptyList => "a nonempty list".into(),
        TestValue::Unavailable(why) => why.clone(),
    }
}

fn describe_actual(value: &Value) -> Result<String, String> {
    Ok(match value {
        Value::Option(Some(inner)) => format!("some({})", describe_actual(inner)?),
        Value::List(items) => format!("a list of length {}", items.len()),
        _ => describe(&leaf(value)?),
    })
}

fn differing_index(items: &[Value], expected: &[TestValue]) -> Option<usize> {
    items
        .iter()
        .zip(expected)
        .position(|(a, b)| !matches_literal(a, b))
}

fn matches_literal(actual: &Value, expected: &TestValue) -> bool {
    match (actual, expected) {
        (Value::Option(Some(a)), TestValue::Some(b)) => matches_literal(a, b),
        (Value::List(a), TestValue::List(b)) => {
            a.len() == b.len() && differing_index(a, b).is_none()
        }
        (Value::Option(None), TestValue::None) => true,
        (Value::Bool(a), TestValue::Bool(b)) => a == b,
        (Value::Number(a), TestValue::Number(b)) => a == b,
        (value, TestValue::Text(text)) => value.as_str() == Some(text.as_str()),
        _ => false,
    }
}

pub(super) fn request(path: &str, comparison: StateComparison, value: &Expr) -> Result<Op, String> {
    let comparison = match (comparison, value) {
        (StateComparison::Equal, _) => TestComparison::Equal(literal(value)?),
        (StateComparison::In, Expr::List(items, _)) => {
            TestComparison::In(items.iter().map(literal).collect::<Result<_, _>>()?)
        }
        (StateComparison::AtLeast, Expr::Number(n, _)) => TestComparison::AtLeast(*n),
        (StateComparison::AtMost, Expr::Number(n, _)) => TestComparison::AtMost(*n),
        _ => return Err("invalid state comparison".into()),
    };
    Ok(Op::TestMatches {
        path: path.into(),
        comparison,
    })
}

pub(super) fn compare(
    engine: &CoreEngine,
    path: &str,
    comparison: &TestComparison,
) -> Result<(), String> {
    let observed = match resolve(engine, path)? {
        Observed::Found(v) => v,
        Observed::Missing(why) => return Err(why),
    };
    let value = unwrapped(&observed);
    // Bare literals can read through a present option. An explicit wrapper
    // and every element inside a list must match the committed shape.
    let equal = |expected: &TestValue| match expected {
        TestValue::Some(_) => matches_literal(&observed, expected),
        _ => matches_literal(value, expected),
    };
    if let (Value::List(items), TestComparison::Equal(TestValue::List(want))) = (value, comparison)
    {
        if items.len() != want.len() {
            let length = want.len();
            return Err(format!(
                "expected a list of length {length}, got {}",
                describe_actual(value)?
            ));
        }
        if let Some(i) = differing_index(items, want) {
            let expected = describe(&want[i]);
            let got = describe_actual(&items[i])?;
            return Err(format!("index {i}: expected {expected}, got {got}"));
        }
        return Ok(());
    }
    let expected = match comparison {
        TestComparison::Equal(v) if equal(v) => return Ok(()),
        TestComparison::In(items) if items.iter().any(equal) => return Ok(()),
        TestComparison::Equal(v) => format!("== {}", describe(v)),
        TestComparison::In(items) => format!(
            "one of {}",
            items.iter().map(describe).collect::<Vec<_>>().join(", ")
        ),
        TestComparison::AtLeast(y) | TestComparison::AtMost(y) => {
            let actual = leaf(value)?;
            let TestValue::Number(x) = &actual else {
                return Err(format!("expected a number, got {}", describe(&actual)));
            };
            let (holds, sign) = if matches!(comparison, TestComparison::AtLeast(_)) {
                (x >= y, ">=")
            } else {
                (x <= y, "<=")
            };
            if holds {
                return Ok(());
            }
            format!("{sign} {y}")
        }
    };
    let got = describe_actual(&observed)?;
    Err(format!("expected {expected}, got {got}"))
}
