//! Source ceilings, including legacy additive rows.
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

mod revision;
mod source;
pub use revision::{revision_transition, revision_transition_retiring};
pub use source::{is_counted, source_lines};

/// Point both the queue and the source census at the same review before a raise.
pub const SOURCE_REVIEW: &str = "llp/1177.010.000-reviewing-source-growth.principle.md";

/// Whether a repository path equals the prefix or descends from it.
/// The empty prefix denotes the repository root.
pub fn under(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

type Growth = (i64, String);
type Rows = BTreeMap<String, Row>;

struct Row {
    base: Option<i64>,
    growth: Option<Vec<Growth>>,
    metadata: Table,
    total: Option<usize>,
}

impl Row {
    fn parse(mut metadata: Table) -> Result<Self, &'static str> {
        let invalid = "state a nonnegative base and distinct [integer, reason] growths";
        let base = metadata
            .remove("ceiling")
            .map(|b| b.as_integer().filter(|b| *b >= 0).ok_or(invalid))
            .transpose()?;
        let growth: Option<Vec<Growth>> = metadata
            .remove("grow")
            .map(Value::try_into)
            .transpose()
            .map_err(|_| invalid)?;
        let entries = growth.as_deref().unwrap_or_default();
        if growth.is_some() && base.is_none()
            || entries.iter().any(|(_, reason)| reason.trim().is_empty())
            || entries.iter().collect::<BTreeSet<_>>().len() != entries.len()
        {
            return Err(invalid);
        }
        let total = base
            .map(|b| {
                let sum = entries
                    .iter()
                    .fold(i128::from(b), |sum, (n, _)| sum + i128::from(*n));
                usize::try_from(sum).map_err(|_| "ceiling sum must fit a nonnegative count")
            })
            .transpose()?;
        Ok(Self {
            base,
            growth,
            metadata,
            total,
        })
    }

    fn retains_growth(&self, next: &Self) -> bool {
        let mut retained = next.growth.iter().flatten();
        let appends = self.base == next.base
            && self
                .growth
                .iter()
                .flatten()
                .all(|entry| retained.any(|r| r == entry));
        appends
            || (next.total == self.total
                && next.base.map(|n| n as usize) == self.total
                && next.growth.as_deref() == Some(&[])
                && self.metadata == next.metadata)
    }
}

fn error(path: &str, reason: &str) -> String {
    format!("pieces.toml#piece[{path}]: {reason}")
}

fn rows(text: &str) -> Result<Rows, String> {
    let table: Table = toml::from_str(text).map_err(|e: toml::de::Error| {
        let at = e.span().map_or(0, |s| s.start);
        let start = text[..at].rfind("[[piece]]").unwrap_or(0);
        let end = text[at..].find("[[piece]]").map_or(text.len(), |i| at + i);
        let path = text[start..end]
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "path").then(|| value.trim().trim_matches(['\'', '"']))
            })
            .unwrap_or("unknown");
        error(path, &format!("{e}; repair the row before merging"))
    })?;
    let Some(pieces) = table.get("piece") else {
        return Ok(Rows::new());
    };
    let mut result = Rows::new();
    for piece in pieces
        .as_array()
        .ok_or_else(|| error("unknown", "use [[piece]] rows"))?
    {
        let path = piece
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| error("unknown", "name the row's path"))?;
        let row =
            Row::parse(piece.as_table().unwrap().clone()).map_err(|reason| error(path, reason))?;
        if result.insert(path.into(), row).is_some() {
            return Err(error(path, "duplicate row; keep one row per piece"));
        }
    }
    Ok(result)
}

/// Read a named additive ceiling in another table using the pieces row rules.
pub fn ceiling(row: Table) -> Result<Option<usize>, &'static str> {
    Row::parse(row).map(|row| row.total)
}

pub fn validate(text: &str) -> Result<(), String> {
    rows(text).map(|_| ())
}

pub fn ceilings(text: &str) -> Result<BTreeMap<String, usize>, String> {
    Ok(rows(text)?
        .into_iter()
        .filter_map(|(path, row)| Some((path, row.total?)))
        .collect())
}

pub fn transition(before: &str, after: &str) -> Result<(), String> {
    let new = rows(after)?;
    for (path, a) in rows(before)? {
        let Some(b) = new
            .get(&path)
            .filter(|b| a.base.is_some() && b.base.is_some())
        else {
            continue;
        };
        if !a.retains_growth(b) {
            return Err(growth_error(&path));
        }
    }
    Ok(())
}

fn growth_error(path: &str) -> String {
    error(path, "retain existing growths in order without editing them; fold only an otherwise unchanged row to its sum with grow = []")
}
