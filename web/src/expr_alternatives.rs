//! Finite field alternatives and partially known credential-field text.
use super::{
    constant, entry, fold_function, known, lower_checked, Code, Condition, Entry, Plan, Scope,
    Stdlib, Value,
};
use std::{collections::BTreeMap, rc::Rc};

const LIMIT: u8 = 64;

// A nested choice can double the text at each join. Charge intermediate
// expressions so a probe can stop before printing the next copy.
const BUDGET: usize = 16 << 20;
const EXHAUSTED: &str = "expression probe exceeded its work budget";

impl Scope {
    pub(super) fn spend(&self, bytes: usize) -> super::Checked<()> {
        let Some(spent) = &self.budget else {
            return Ok(());
        };
        spent.set(spent.get().saturating_add(bytes));
        (spent.get() <= BUDGET)
            .then_some(())
            .ok_or_else(|| EXHAUSTED.into())
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Evidence {
    leaves: u8,
    pub(super) literal: bool,
}

impl Evidence {
    fn count(self) -> u8 {
        self.leaves.max(1)
    }

    fn exceeded(self) -> bool {
        self.leaves > LIMIT
    }
}

pub(super) fn choice(
    mut printed: Entry,
    choice: (Condition, Entry, Entry),
    bounded: bool,
) -> Entry {
    if bounded {
        let (condition, yes, no) = &choice;
        printed.credential = match condition.taken {
            Some(true) => yes.credential,
            Some(false) => no.credential,
            None => Evidence {
                leaves: (yes.credential.count() + no.credential.count()).min(LIMIT + 1),
                literal: yes.credential.literal || no.credential.literal,
            },
        };
    }
    if !printed.credential.exceeded() {
        printed.choice = Some(Rc::new(choice));
    }
    printed
}

pub(crate) fn matches(plan: &Plan, code: Code, scope: &Scope, test: fn(&str) -> bool) -> bool {
    fn visit(value: &Entry, test: &impl Fn(&str) -> bool) -> bool {
        match value.choice.as_deref() {
            Some((test_branch, yes, no)) => match test_branch.taken {
                Some(true) => visit(yes, test),
                Some(false) => visit(no, test),
                None => visit(yes, test) || visit(no, test),
            },
            None => {
                value
                    .value
                    .as_ref()
                    .and_then(Value::as_str)
                    .is_some_and(test)
                    || value
                        .fragments
                        .as_ref()
                        .is_some_and(|parts| parts.iter().any(|part| test(part)))
            }
        }
    }
    let mut scope = scope.clone();
    scope.alternatives = true;
    scope.credential_alternatives = Some(test);
    scope.budget = Some(Default::default());
    match lower_checked(plan, code, &scope, None, &mut false, None) {
        Ok(value) if value.credential.exceeded() => value.credential.literal,
        Ok(value) => visit(&value, &test),
        Err(_) => scope.budget.is_some_and(|spent| spent.get() > BUDGET),
    }
}

fn beyond_limit(literal: bool) -> Entry {
    Entry {
        credential: Evidence {
            leaves: LIMIT + 1,
            literal,
        },
        ..Entry::default()
    }
}

fn known_value(value: Value) -> Option<Entry> {
    match &value {
        Value::Record(fields) | Value::List(fields) => {
            let fields = fields
                .iter()
                .cloned()
                .map(|field| known_value(field).map(|field| field.js))
                .collect::<Option<Vec<_>>>()?;
            let mut result = entry(format!("[{}]", fields.join(",")), false);
            result.value = Some(value);
            Some(result)
        }
        _ => known(value),
    }
}

// Expanding an operation preserves repeated choices over the same condition.
fn lift(args: &[&Entry], literal: bool, leaf: impl Fn(&[&Entry]) -> Option<Entry>) -> Entry {
    fn visit<'a>(
        args: &[&'a Entry],
        path: &mut BTreeMap<&'a str, bool>,
        remaining: &mut u8,
        leaf: &impl Fn(&[&Entry]) -> Option<Entry>,
    ) -> Result<Entry, ()> {
        let args = args
            .iter()
            .copied()
            .map(|mut value| {
                while let Some((condition, yes, no)) = value.choice.as_deref() {
                    match condition
                        .taken
                        .or_else(|| path.get(condition.key()).copied())
                    {
                        Some(true) => value = yes,
                        Some(false) => value = no,
                        None => break,
                    }
                }
                value
            })
            .collect::<Vec<_>>();
        let Some((condition, ..)) = args.iter().find_map(|value| value.choice.as_deref()) else {
            *remaining = remaining.checked_sub(1).ok_or(())?;
            return Ok(leaf(&args).unwrap_or_default());
        };
        let mut branch = |taken| {
            path.insert(condition.key(), taken);
            let result = visit(&args, path, remaining, leaf);
            path.remove(condition.key());
            result
        };
        let yes = branch(true)?;
        let no = branch(false)?;
        Ok(choice(Entry::default(), (condition.clone(), yes, no), true))
    }
    if args.iter().any(|arg| arg.credential.exceeded()) {
        return beyond_limit(literal);
    }
    let mut remaining = LIMIT;
    match visit(args, &mut BTreeMap::new(), &mut remaining, &leaf) {
        Ok(mut value) => {
            value.credential.literal = literal;
            value
        }
        Err(()) => beyond_limit(literal),
    }
}

pub(super) fn concat(left: &Entry, right: &Entry) -> Entry {
    let literal = left.credential.literal || right.credential.literal;
    lift(&[left, right], literal, |parts| {
        let text = |part: &Entry| {
            part.value
                .as_ref()
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        if let (Some(left), Some(right)) = (text(parts[0]), text(parts[1])) {
            return known(Value::str(&(left + &right)));
        }
        let mut fragments = Vec::new();
        for part in parts {
            fragments.extend(text(part));
            if let Some(parts) = &part.fragments {
                fragments.extend(parts.iter().cloned());
            }
        }
        Some(Entry {
            fragments: (!fragments.is_empty()).then(|| Rc::new(fragments)),
            ..Entry::default()
        })
    })
}

pub(super) fn field(record: &Entry, index: usize) -> Entry {
    lift(&[record], false, |parts| match parts[0].value.as_ref()? {
        Value::Record(fields) => known_value(fields.get(index)?.clone()),
        _ => None,
    })
}

pub(super) fn call(plan: &Plan, id: u32, stack: &[Entry]) -> Option<Entry> {
    let function = Stdlib::from_wire(id as u8)?;
    let args = &stack[stack.len().checked_sub(function.arity())?..];
    let args = args.iter().collect::<Vec<_>>();
    Some(lift(&args, false, |parts| {
        let values = parts
            .iter()
            .map(|part| part.value.clone())
            .collect::<Option<Vec<_>>>()?;
        known_value(fold_function(plan, function, &values)?)
    }))
}

pub(super) fn attach(printed: Entry, known: Entry) -> Entry {
    Entry {
        value: known.value.or(printed.value),
        choice: known.choice.or(printed.choice),
        fragments: known.fragments.or(printed.fragments),
        credential: known.credential,
        ..printed
    }
}

pub(super) fn item_alternatives(
    plan: &Plan,
    scope: &Scope,
    depth: u64,
    item: Entry,
) -> super::Checked<Entry> {
    let mut outer = scope.clone();
    outer.shift += depth as u32 + 1;
    let list = scope
        .frame_region(depth)
        .and_then(|id| constant(plan, plan.region(id).subject, &outer));
    let Some(Value::List(items)) = list else {
        return Ok(item);
    };
    let bounded = scope.credential_alternatives.is_some();
    if bounded && items.len() > LIMIT as usize {
        return Ok(beyond_limit(false));
    }
    let known = if bounded { known_value } else { known };
    let mut values = items.iter().cloned().map(known);
    let Some(mut result) = values.next().flatten() else {
        return Ok(item);
    };
    for value in values {
        let Some(yes) = value else { return Ok(item) };
        let condition = format!("({}==={})", item.js, yes.js);
        scope.spend(condition.len() + yes.js.len() + result.js.len())?;
        let printed = entry(format!("({condition}?{}:{})", yes.js, result.js), true);
        let condition = Condition {
            js: condition,
            key: None,
            taken: None,
        };
        result = choice(printed, (condition, yes, result), bounded);
    }
    Ok(result)
}

#[cfg(test)]
#[path = "expr_alternatives_tests.rs"]
mod tests;
