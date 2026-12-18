//! The diagnostic table with its fixtures, generated from
//! `tables/diagnostics.toml` and `fixtures/`, for `exact explain` and for the
//! tests that walk every id.

use crate::Id;

/// A file of a fixture's input or repaired tree.
#[derive(Debug)]
pub struct FixtureFile {
    pub path: &'static str,
    pub bytes: &'static [u8],
}

/// A row of the diagnostic table with its fixture.
#[derive(Debug)]
pub struct Entry {
    pub id: Id,
    /// The layer that produces the record; its tests check the fixture's
    /// record against what it emits.
    pub layer: &'static str,
    /// The rule, in prose: what holds, and how to repair a breach.
    pub rule: &'static str,
    /// The failing input. For the CLI's ids, `command` is the command line.
    pub input: &'static [FixtureFile],
    /// The record the input produces, as JSON.
    pub record: &'static str,
    /// The input after the first machine-applicable fix; empty when the
    /// record has none.
    pub repaired: &'static [FixtureFile],
}

include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

/// The entry for an id's name.
pub fn find(name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id.name == name)
}

fn severity_word(entry: &Entry) -> &'static str {
    match entry.id.severity {
        crate::Severity::Error => "error",
        crate::Severity::Warning => "warning",
    }
}

/// A fixture's files for a reader: the command line after `$`, any other file
/// under its name.
pub fn show_files(files: &[FixtureFile]) -> String {
    let mut out = String::new();
    for f in files {
        let text = String::from_utf8_lossy(f.bytes);
        if f.path == "command" {
            out.push_str(&format!("  $ {}\n", text.trim_end()));
        } else {
            out.push_str(&format!("  --- {}\n", f.path));
            for line in text.lines() {
                out.push_str(&format!("  {line}\n"));
            }
        }
    }
    out
}

impl Entry {
    /// The record of the fixture. The table's test holds it well formed.
    pub fn diagnostic(&self) -> Option<crate::Diagnostic> {
        serde_json::from_str(self.record).ok()
    }

    /// `exact explain <id>`: the rule, the failing input, its record and the
    /// repaired input.
    pub fn explain(&self) -> String {
        let record = match self.diagnostic() {
            Some(d) => crate::render(&d),
            None => format!("{}\n", self.record.trim_end()),
        };
        let repaired = if self.repaired.is_empty() {
            "It has no machine-applicable fix: its fixes are steps to complete.\n".to_string()
        } else {
            format!(
                "Repaired, by its machine-applicable fix:\n{}",
                show_files(self.repaired)
            )
        };
        format!(
            "{}: {}\n{}, {}; emitted by {}\n\n{}\n\nFailing input:\n{}\nIts record:\n{}\n{}",
            self.id.name,
            self.id.title,
            crate::render::class_word(self.id.class),
            severity_word(self),
            self.layer,
            self.rule,
            show_files(self.input),
            indent(&record),
            repaired,
        )
    }
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("  {l}\n")).collect()
}

/// The diagnostic reference page, `diag/REFERENCE.md`, which records' doc
/// anchors point into.
pub fn reference() -> String {
    let mut out = String::from(
        "# Diagnostic reference\n\n\
         Generated from `diag/tables/diagnostics.toml` and `diag/fixtures/`; do not edit. \
         `exact explain <id>` prints the same entry. Contract compiler IDs, such as \
         `type-unknown-name`, are in the [compiler diagnostic reference](../contract/reference/DIAGNOSTICS.md), \
         and the static web build's `web.*` IDs in the [web build reference](../web/README.md#refusals).\n\n\
         Choose a section by ID prefix.\n\n",
    );
    for (title, prefixes) in SECTIONS {
        let patterns: Vec<_> = prefixes.iter().map(|p| format!("`{p}*`")).collect();
        let anchor = reference_anchor(title);
        out.push_str(&format!(
            "- [{title}](#{anchor}): {}\n",
            patterns.join(", ")
        ));
    }
    for (title, prefixes) in SECTIONS {
        out.push_str(&format!("\n## {title}\n"));
        for prefix in *prefixes {
            for entry in ENTRIES.iter().filter(|e| e.id.name.starts_with(prefix)) {
                out.push_str(&format!(
                    "\n<a id=\"{id}\"></a>\n### `{id}`\n\n{title}. {class}, {severity}; emitted by {layer}.\n\n```text\n{body}```\n",
                    id = entry.id.name,
                    title = entry.id.title,
                    class = crate::render::class_word(entry.id.class),
                    severity = severity_word(entry),
                    layer = entry.layer,
                    body = entry.explain().split_once("\n\n").map_or("", |(_, rest)| rest),
                ));
            }
        }
    }
    out
}

/// The Markdown heading fragment used by both generated references.
pub fn reference_anchor(heading: &str) -> String {
    let punctuation = |c: char| !c.is_alphanumeric() && !matches!(c, ' ' | '-' | '_');
    let kept = heading.replace(punctuation, "");
    kept.trim().to_lowercase().replace(' ', "-")
}
