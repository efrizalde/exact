//! Intended fixture shapes are declared, counted and checked for stale rows.
use super::{CheckReport, Inputs};
use crate::{under, validate_path};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Table {
    #[serde(default)]
    exemption: Vec<Row>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    path: String,
    category: String,
    line_pattern: String,
    reason: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Count {
    pub row: usize,
    pub path: String,
    pub category: String,
    pub reason: String,
    pub exempted_lines: usize,
}

pub(super) const FILE: &str = "loop/tables/privacy-exemptions.toml";

pub(super) fn apply(
    inputs: &Inputs,
    report: &mut CheckReport,
    categories: &[String],
) -> Result<(), String> {
    let path = FILE;
    let text = inputs
        .get(path)
        .map(|input| input.bytes().map(|b| String::from_utf8_lossy(b).into_owned()))
        .transpose()?
        .unwrap_or_default();
    let table: Table = toml::from_str(&text).map_err(|e| crate::table_error(path, e))?;
    let mut removed = BTreeSet::new();
    for (index, row) in table.exemption.into_iter().enumerate() {
        validate_path(&row.path)?;
        if row.reason.trim().is_empty() || row.category.trim().is_empty() {
            return Err("privacy exemptions need a category and a reason".into());
        }
        let pattern = Regex::new(&row.line_pattern)
            .map_err(|e| format!("privacy exemption row {}: {e}", index + 1))?;
        let mut lines = BTreeSet::new();
        for (finding_index, finding) in report.findings.iter().enumerate() {
            if finding.category != row.category || !under(&finding.file, &row.path) {
                continue;
            }
            let line = inputs
                .get(&finding.file)
                .map(|input| input.bytes().map(String::from_utf8_lossy))
                .transpose()?
                .and_then(|text| {
                    text.lines().nth(finding.line.saturating_sub(1)).map(str::to_string)
                });
            if line.as_ref().is_some_and(|l| pattern.is_match(l)) {
                lines.insert((finding.file.clone(), finding.line));
                removed.insert(finding_index);
            }
        }
        report.exemptions.push(Count {
            row: index + 1,
            path: row.path,
            category: row.category,
            reason: row.reason,
            exempted_lines: lines.len(),
        });
    }
    let mut index = 0;
    report.findings.retain(|_| {
        let keep = !removed.contains(&index);
        index += 1;
        keep
    });
    report.by_category.clear();
    report.by_directory.clear();
    for finding in &report.findings {
        *report.by_category.entry(finding.category.clone()).or_default() += 1;
        *report.by_directory.entry(finding.file.split('/').next().unwrap().into()).or_default() +=
            1;
    }
    // A local run without the external list cannot establish that an
    // external rule went unused. The queue still requires the full list.
    let stale: Vec<_> = report
        .exemptions
        .iter()
        .filter(|row| row.exempted_lines == 0)
        .filter(|row| report.unchecked.is_empty() || categories.contains(&row.category))
        .map(|row| row.row)
        .collect();
    // A row is reported at its own `[[exemption]]` header.
    let headers: Vec<usize> = text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.trim() == "[[exemption]]")
        .map(|(index, _)| index + 1)
        .collect();
    for row in stale {
        let line = headers.get(row - 1).copied().unwrap_or(1);
        report.finding(path, line, "unused-exemption", "scripts/gate check");
        report.findings.last_mut().unwrap().fix = Some(format!(
            "exemption row {row} matches no finding; remove it, or correct its path, category or line_pattern"
        ));
    }
    Ok(())
}
