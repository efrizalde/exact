//! Generates the id constants and the catalogue from the diagnostic table
//! (`tables/diagnostics.toml`) and its fixtures (`fixtures/<id>/`), refusing a
//! table that does not hold together (P13, P15).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    budget: Budget,
    section: Vec<Section>,
    diagnostic: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    title: String,
    prefixes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // read by the test that counts ids against it
struct Budget {
    ids: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    id: String,
    layer: String,
    class: String,
    severity: String,
    title: String,
    rule: String,
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let table_path = root.join("tables/diagnostics.toml");
    let fixtures = root.join("fixtures");
    println!("cargo:rerun-if-changed={}", table_path.display());
    println!("cargo:rerun-if-changed={}", fixtures.display());

    let text = std::fs::read_to_string(&table_path).unwrap();
    let table: Table = toml::from_str(&text)
        .unwrap_or_else(|e| fail(&format!("tables/diagnostics.toml does not parse: {e}")));

    let mut seen = BTreeSet::new();
    let mut ids = String::new();
    let mut entries = String::new();
    let mut all = Vec::new();
    for row in &table.diagnostic {
        check_row(row, &mut seen);
        let name = const_name(&row.id);
        let dir = fixtures.join(&row.id);
        if !dir.join("record.json").is_file() || files(&dir.join("input")).is_empty() {
            fail(&format!(
                "`{}` has no fixture: add fixtures/{}/input/ (the failing input) and \
                 fixtures/{}/record.json (its record)",
                row.id, row.id, row.id
            ));
        }
        let _ = writeln!(
            ids,
            "/// {}\npub const {name}: Id = Id {{ name: {:?}, class: Class::{}, severity: Severity::{}, title: {:?} }};",
            row.title,
            row.id,
            variant(&row.class),
            variant(&row.severity),
            row.title,
        );
        all.push(name.clone());
        let _ = writeln!(
            entries,
            "    Entry {{ id: crate::ids::{name}, layer: {:?}, rule: {:?}, input: {}, record: include_str!({:?}), repaired: {} }},",
            row.layer,
            row.rule.trim(),
            tree(&dir.join("input")),
            dir.join("record.json").display().to_string(),
            tree(&dir.join("repaired")),
        );
    }
    for entry in std::fs::read_dir(&fixtures).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && !seen.contains(&name) {
            fail(&format!(
                "fixtures/{name} has no row in tables/diagnostics.toml: add the row or delete the fixture"
            ));
        }
    }
    let _ = writeln!(
        ids,
        "/// Every id, in table order.\npub const ALL: &[Id] = &[{}];",
        all.join(", ")
    );
    let section = |s: &Section| format!("({:?}, &{:?})", s.title, s.prefixes);
    let sections: Vec<_> = table.section.iter().map(section).collect();
    let catalog = format!(
        "/// The number of ids the table allows (P17).\npub const ID_BUDGET: usize = {};\n\
         pub static SECTIONS: &[(&str, &[&str])] = &[{}];\n\
         /// Every row of the table, in table order.\npub static ENTRIES: &[Entry] = &[\n{entries}];\n",
        table.budget.ids,
        sections.join(", "),
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("ids.rs"), ids).unwrap();
    std::fs::write(out.join("catalog.rs"), catalog).unwrap();
}

fn check_row(row: &Row, seen: &mut BTreeSet<String>) {
    let well_formed =
        row.id
            .split_once('.')
            .or_else(|| row.id.split_once('-'))
            .is_some_and(|(layer, rest)| {
                !layer.is_empty()
                    && !rest.is_empty()
                    && row.id.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'
                    })
            });
    if !well_formed {
        fail(&format!(
            "id `{}` must be `<layer>.<name>` (or a retained `<layer>-<name>`) in lowercase, digits, `-` and `.`",
            row.id
        ));
    }
    if !seen.insert(row.id.clone()) {
        fail(&format!("id `{}` is declared twice", row.id));
    }
    if !["finding", "usage", "environment", "internal"].contains(&row.class.as_str()) {
        fail(&format!(
            "`{}`: class must be finding, usage, environment or internal",
            row.id
        ));
    }
    if !["error", "warning"].contains(&row.severity.as_str()) {
        fail(&format!("`{}`: severity must be error or warning", row.id));
    }
    if row.severity == "warning" && row.class != "finding" {
        fail(&format!("`{}`: only a finding may be a warning", row.id));
    }
    if row.title.trim().is_empty() || row.rule.trim().is_empty() || row.layer.is_empty() {
        fail(&format!("`{}`: title, rule and layer are required", row.id));
    }
}

fn const_name(id: &str) -> String {
    id.to_ascii_uppercase().replace(['.', '-'], "_")
}

fn variant(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in read {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn tree(dir: &Path) -> String {
    let mut out = String::from("&[");
    for file in files(dir) {
        let rel = file
            .strip_prefix(dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let _ = write!(
            out,
            "crate::catalog::FixtureFile {{ path: {rel:?}, bytes: include_bytes!({:?}) }}, ",
            file.display().to_string()
        );
    }
    out.push(']');
    out
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1)
}
