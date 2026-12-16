//! Source ceilings for pieces and additive bounds for dependency replay.
use crate::tree::{prefetch, Inputs};
pub use exact_piece_table::{ceilings, transition, validate};
use exact_piece_table::{is_counted, revision_transition_retiring, source_lines, SOURCE_REVIEW};
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

#[cfg(test)]
pub(crate) fn check_transition(
    before: &str,
    after: &str,
    message: &str,
    inputs: &Inputs,
) -> Result<(), String> {
    check_transition_with_changed(before, after, message, inputs, &[])
}

pub(crate) fn check_transition_with_changed(
    before: &str,
    after: &str,
    message: &str,
    inputs: &Inputs,
    changed: &[String],
) -> Result<(), String> {
    let mut retired_paths = Vec::new();
    if let Ok(table) = toml::from_str::<Table>(before) {
        if let Some(rows) = table.get("piece").and_then(Value::as_array) {
            for row in rows {
                let Some(path) = row.get("path").and_then(Value::as_str) else { continue };
                let prefix = format!("{path}/");
                let deleted = changed.iter().any(|f| f.starts_with(&prefix));
                let empty = !inputs.keys().any(|f| f.starts_with(&prefix));
                if deleted && empty {
                    retired_paths.push(path.to_owned());
                }
            }
        }
    }
    let retired: BTreeSet<&str> = retired_paths.iter().map(String::as_str).collect();
    let mut revision = revision_transition_retiring(before, after, message, &retired)?;
    let mut failures = std::mem::take(&mut revision.failures);
    let mut counts = BTreeMap::<_, usize>::new();
    let files: Vec<_> = inputs
        .iter()
        .filter_map(|(file, input)| {
            let path = revision.source_owner(file)?;
            is_counted(file).then_some((path, file, input))
        })
        .collect();
    prefetch(files.iter().map(|(_, _, input)| *input))?;
    for (path, file, input) in files {
        let input = input.link.as_ref().map_or(Some(input), |(_, target)| inputs.get(target));
        let input = input.ok_or_else(|| format!("{file}: link to a tracked source file"))?;
        let text = std::str::from_utf8(input.bytes()?)
            .map_err(|_| format!("{file}: restore a readable source file"))?;
        *counts.entry(path).or_default() += source_lines(file, text);
    }
    for (path, lines) in counts {
        let limit = revision.checked_ceilings[path];
        if lines > limit {
            failures.push(format!("piece[{path}]: {lines} source lines exceed ceiling {limit}. Reduce the piece or consult {SOURCE_REVIEW} before requesting a raise."));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

pub(crate) const REPLAY: &str = "loop/src/hourly/replay-ceilings.toml";
pub(crate) const REPLAY_PATHS: crate::hourly::timings::Locations =
    crate::hourly::timings::Locations([REPLAY, "loop/tables/replay-ceilings.toml"]);
pub(crate) const REPLAY_SECTIONS: [&str; 3] = ["seconds", "shared_writers", "measured_seconds"];
pub(crate) fn replay_bounds(file: &str, text: &str) -> Result<[usize; 3], String> {
    let table: Table = toml::from_str(text).map_err(|e| format!("{file}: {e}"))?;
    let mut bounds = [0; 3];
    for (bound, name) in bounds.iter_mut().zip(REPLAY_SECTIONS) {
        let error = |reason| format!("{file}#{name}: {reason}");
        let row = table
            .get(name)
            .and_then(Value::as_table)
            .ok_or_else(|| error("retain this bound table"))?
            .clone();
        *bound = exact_piece_table::ceiling(row)
            .map_err(error)?
            .ok_or_else(|| error("state the base"))?;
    }
    Ok(bounds)
}

#[cfg(test)]
mod tests;
