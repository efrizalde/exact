use exact_plan_analysis::device::{Device, DEVICES};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const PAGE: &str = "contract/reference/APP-JSON.md";

const MANIFEST_SECTIONS: &[&str] = &[
    "Identity and install",
    "System integration",
    "Packages and modules",
    "Data, build and run",
    "Hosts and release",
    "Static web build",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(repo().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn section_lines<'a>(page: &'a str, headings: &[&str]) -> Vec<&'a str> {
    let mut current: Option<&str> = None;
    let mut out = Vec::new();
    for line in page.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            current = Some(heading.trim());
            continue;
        }
        if current.is_some_and(|heading| headings.contains(&heading)) {
            out.push(line);
        }
    }
    out
}

fn check_entries<'a>(
    label: &str,
    expected: BTreeSet<String>,
    entries: impl Iterator<Item = &'a str>,
) {
    let mut seen = BTreeSet::new();
    for entry in entries {
        assert!(
            seen.insert(entry.to_owned()),
            "{PAGE} repeats {label} {entry}"
        );
    }
    let difference =
        |a: &BTreeSet<String>, b| a.difference(b).cloned().collect::<Vec<_>>().join("\n");
    assert!(
        seen == expected,
        "{PAGE} has incorrect {label} entries\nMissing:\n{}\nStale:\n{}",
        difference(&expected, &seen),
        difference(&seen, &expected),
    );
}

fn first_column(line: &str) -> Option<&str> {
    let (name, _) = line.strip_prefix("| `")?.split_once("` |")?;
    Some(name)
}

#[test]
fn every_manifest_key_has_a_row() {
    let schema: Value = serde_json::from_str(&read("tools/browser/app.schema.json")).unwrap();
    let expected: BTreeSet<String> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let page = read(PAGE);
    let lines = section_lines(&page, MANIFEST_SECTIONS);
    check_entries(
        "manifest key",
        expected,
        lines.into_iter().filter_map(first_column),
    );
}

fn capabilities(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if map.get("kind").and_then(Value::as_str) == Some("capability") {
                if let Some(name) = map.get("name").and_then(Value::as_str) {
                    out.insert(name.to_owned());
                }
            }
            map.values().for_each(|v| capabilities(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| capabilities(v, out)),
        _ => {}
    }
}

#[test]
fn every_module_capability_has_a_row() {
    let mut expected = BTreeSet::new();
    let dir = repo().join("modules/registry/declarations");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let text = std::fs::read_to_string(&path).unwrap();
            capabilities(&serde_json::from_str(&text).unwrap(), &mut expected);
        }
    }
    assert!(expected.len() >= 17, "found only {expected:?}");
    let page = read(PAGE);
    let lines = section_lines(&page, &["Module capabilities"]);
    check_entries(
        "capability",
        expected,
        lines.into_iter().filter_map(first_column),
    );
}

#[test]
fn grant_line_examples_parse_as_data_module_grants() {
    let page = read(PAGE);
    let examples = section_lines(&page, &["Grant lines"])
        .into_iter()
        .filter_map(first_column)
        .flat_map(|cell| cell.split("`, `"))
        .collect::<Vec<_>>();
    assert!(!examples.is_empty(), "{PAGE} needs grant line examples");
    exact_data_seam::grants::parse(&examples.join("\n"))
        .unwrap_or_else(|errors| panic!("{PAGE} grant examples: {errors:?}"));
}

fn quoted(items: &[&str]) -> String {
    items
        .iter()
        .map(|item| format!("`{}`", item.trim_start_matches("android.permission.")))
        .collect::<Vec<_>>()
        .join(", ")
}

fn device_item(device: &Device) -> String {
    let line = if device.purpose {
        format!("`device.{} <key>`", device.name)
    } else {
        format!("`device.{}`", device.name)
    };
    let ios = quoted(device.ios);
    let android = quoted(device.android);
    let writes = quoted(device.android_writes);
    let parts: Vec<String> = [
        (!ios.is_empty()).then(|| format!("iOS {ios}")),
        device.companion.map(|key| format!("companion key `{key}`")),
        (!android.is_empty()).then(|| format!("Android {android}")),
        (!writes.is_empty()).then(|| format!("Android {writes} for writes")),
        device.needs.map(|name| format!("needs `device.{name}`")),
        device
            .narrows
            .map(|name| format!("instead of `device.{name}`")),
        device
            .conflicts
            .map(|name| format!("not with `device.{name}`")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let says = if parts.is_empty() {
        "no iOS key or Android permission".to_owned()
    } else {
        parts.join("; ")
    };
    format!("- {line}: {says}.")
}

#[test]
fn every_device_grant_has_its_item() {
    let page = read(PAGE);
    let expected: BTreeSet<String> = DEVICES.iter().map(device_item).collect();
    let lines = section_lines(&page, &["Device grants"]);
    check_entries(
        "device grant",
        expected,
        lines
            .into_iter()
            .filter(|line| line.starts_with("- `device.")),
    );
}
