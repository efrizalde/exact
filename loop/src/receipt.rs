//! Input-keyed receipts (LLP 1172.025 B1).
use crate::tree::{digest, LinkTargets};
use crate::under;
use crate::units::{control, file_unit, Unit, Units, SETTINGS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub(crate) mod history;

// Bump when a passing receipt could mean something different under the new
// input projection or execution rules. Revision checks use their own cache.
const GATE_VERSION: &str = "unit-inputs-v21";
// Receipt compatibility unit-inputs-v21 57c83df1b28d863d32149f9e3cd7b0542a1a507fd6df7e60040ad6aa80c6be90
// A v21 receipt records a run in the scrubbed blocking environment, keyed by Cargo's active
// caller configuration, blocking package-directory ignored files, and tracked/unignored/ignored
// symlink targets, under the completion rules: shell-wrapped steps, checkout-relative manifests,
// run headers read by Cargo metadata, every named harness, each run's own summary, and
// step-delimited Bun summaries.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub hash: String,
    gate_version: String,
    pub(crate) command: String,
    tools: String,
    budget: String,
    inputs: String,
}

impl Key {
    pub(crate) fn inputs_changed(&self, previous: Option<&Self>) -> bool {
        previous.is_none_or(|previous| self.inputs != previous.inputs)
    }

    pub(crate) fn differences(&self, previous: &Self) -> Vec<&'static str> {
        [
            (self.gate_version != previous.gate_version, "gate version"),
            (self.command != previous.command, "command"),
            (self.tools != previous.tools, "tools"),
            (self.budget != previous.budget, "budget"),
            (self.inputs != previous.inputs, "inputs"),
        ]
        .into_iter()
        .filter_map(|(changed, name)| changed.then_some(name))
        .collect()
    }
}

pub(crate) type ToolDigests = BTreeMap<String, String>;

pub(crate) fn component(value: &str) -> String {
    digest([value.as_bytes()])
}

fn key_hash(command: &str, tools: &str, budget: &str, parts: &[String]) -> String {
    digest(
        [GATE_VERSION, command, tools, budget]
            .into_iter()
            .map(str::as_bytes)
            .chain(parts.iter().map(|p| p.as_bytes())),
    )
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Qualification {
    pub(crate) base: String,
    pub(crate) tree: String,
    pub(crate) keys: BTreeMap<String, Key>,
    pub(crate) tools: ToolDigests,
    #[serde(rename = "processor_confirmations", default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) processor_misses: Vec<crate::gate::BudgetMiss>,
}

pub(crate) fn qualification_path(cache: &Path, revision: &str) -> PathBuf {
    cache.join("qualification-inputs").join(format!("{revision}.json"))
}

pub(crate) fn rerun(
    prior: Option<&Qualification>,
    unit: &Unit,
    integrated: &Key,
    tools: &[String],
) -> crate::gate::Rerun {
    let qualified = prior.and_then(|q| {
        let mut matches = q.keys.values().filter(|key| key.command == integrated.command);
        match (matches.next(), matches.next()) {
            (Some(key), None) => Some(key),
            _ => q.keys.get(&unit.id),
        }
    });
    let differences = qualified.map(|key| integrated.differences(key));
    let component = match differences.as_deref() {
        None => "no matching qualification".into(),
        Some([]) => "receipt missing".into(),
        Some(parts) => parts.join(", "),
    };
    crate::gate::Rerun {
        unit: unit.id.clone(),
        changed_tools: qualified
            .filter(|key| key.tools != integrated.tools)
            .map_or_else(Vec::new, |_| tools.to_vec()),
        reason: format!("re-run: {component}"),
        qualified: qualified.cloned(),
        integrated: integrated.clone(),
        causes: Vec::new(),
    }
}

pub(crate) fn changed_tools(prior: &ToolDigests, current: &ToolDigests) -> Vec<String> {
    prior
        .keys()
        .chain(current.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|name| prior.get(*name) != current.get(*name))
        .cloned()
        .collect()
}

pub(crate) struct Inputs {
    entries: BTreeMap<String, [String; 6]>,
    ignored: BTreeSet<String>,
    ignored_links: LinkTargets,
    tables: BTreeMap<String, toml::Value>,
    common: std::sync::OnceLock<BTreeSet<String>>,
    locks: BTreeMap<String, crate::lock::Graph>,
}

impl Inputs {
    pub(crate) fn load_with(
        root: &Path,
        trees: (&str, &str),
        ignored: &BTreeSet<String>,
        ignored_links: &LinkTargets,
        deadline: Instant,
        base: &str,
        work: &crate::work::Work,
    ) -> Result<Self, String> {
        let mut inputs = Self {
            entries: BTreeMap::new(),
            ignored: ignored.clone(),
            ignored_links: ignored_links.clone(),
            tables: BTreeMap::new(),
            locks: BTreeMap::new(),
            common: std::sync::OnceLock::new(),
        };
        for (side, tree) in [trees.0, trees.1, base].into_iter().enumerate() {
            let listing = if side == 2 {
                work.add(|c| c.object_id_lookups += 1);
                let mut args = vec!["git", "ls-tree", "-r", "-z", tree, "--", "copied"];
                args.extend(CONTROL_PATHS);
                work.capture(root, &args, &[], Some(deadline))?
            } else {
                work.listing(root, tree, Some(deadline))?
            };
            for entry in listing.split('\0').filter(|e| !e.is_empty()) {
                let (header, path) = entry.split_once('\t').ok_or("invalid git ls-tree entry")?;
                if side == 2 && !partial(path) {
                    continue;
                }
                let header: Vec<_> = header.split_whitespace().collect();
                if header.len() != 3 {
                    return Err("invalid git ls-tree header".into());
                }
                inputs.load_control(root, path, header[2], deadline, work)?;
                let entry = inputs
                    .entries
                    .entry(path.to_string())
                    .or_insert_with(|| std::array::from_fn(|_| "absent".to_string()));
                entry[side * 2] = header[2].to_string();
                entry[side * 2 + 1] = header[0].to_string();
            }
        }
        Ok(inputs)
    }

    fn load_control(
        &mut self,
        root: &Path,
        path: &str,
        oid: &str,
        deadline: Instant,
        work: &crate::work::Work,
    ) -> Result<(), String> {
        if !partial(path) || oid == "absent" || self.tables.contains_key(oid) {
            return Ok(());
        }
        let text = work.capture(root, &["git", "cat-file", "blob", oid], &[], Some(deadline))?;
        if path == "Cargo.lock" {
            if let Some(graph) = crate::lock::graph(&text) {
                self.locks.insert(oid.to_string(), graph);
            }
        }
        let table = toml::from_str(&text).unwrap_or(toml::Value::String(text));
        self.tables.insert(oid.into(), table);
        Ok(())
    }

    pub(crate) fn key(
        &self,
        units: &Units,
        unit: &Unit,
        command: &str,
        tools: &str,
        prose: &impl Fn(&str) -> bool,
    ) -> Result<Key, String> {
        let budget = unit.budget_ms.unwrap().to_string();
        let parts = self.input_parts(units, unit, prose)?;
        Ok(Key {
            hash: key_hash(command, tools, &budget, &parts),
            gate_version: component(GATE_VERSION),
            command: component(command),
            tools: component(tools),
            budget: component(&budget),
            inputs: digest(parts.iter().map(|p| p.as_bytes())),
        })
    }

    fn input_parts(
        &self,
        units: &Units,
        unit: &Unit,
        prose: &impl Fn(&str) -> bool,
    ) -> Result<Vec<String>, String> {
        let mut parts = Vec::new();
        let common = self.common.get_or_init(|| {
            self.entries
                .keys()
                .filter(|p| control(p) || partial(p) || units.undeclared(p, prose))
                .cloned()
                .collect()
        });
        let packages: BTreeSet<_> = units.selection_packages(unit).collect();
        let declared: Vec<_> = units.receipt_paths(unit).collect();
        let mut names = common.clone();
        let prefixes = declared
            .iter()
            .map(|p| p.as_str())
            .chain(
                packages
                    .iter()
                    .filter_map(|p| units.packages.get(*p))
                    .map(|p| p.directory.as_str()),
            )
            .chain(unit.source.as_deref());
        for prefix in prefixes {
            if prefix == "." {
                names.extend(self.entries.keys().cloned());
                continue;
            }
            if self.entries.contains_key(prefix) {
                names.insert(prefix.to_string());
            }
            let directory = format!("{prefix}/");
            for (path, _) in self.entries.range(directory.clone()..) {
                if !path.starts_with(&directory) {
                    break;
                }
                names.insert(path.clone());
            }
        }
        if unit.whole_tables {
            names.extend(self.entries.keys().filter(|p| file_unit(p).is_some()).cloned());
        }
        let mut links = Vec::new();
        let mut fingerprinted = BTreeSet::new();
        for path in &names {
            let entries = &self.entries[path];
            let values: Vec<_> = if partial(path) {
                let value = self.reading(units, unit, path, &entries[..2], prose);
                let index = if entries[..2] == entries[2..4] {
                    value.clone()
                } else {
                    self.reading(units, unit, path, &entries[2..4], prose)
                };
                vec![value, index]
            } else {
                let reads = if file_unit(path).is_some() {
                    unit.reads_unit_file(path)
                } else if crate::hourly::timings::is_data(path) {
                    declares_timing_input(unit, path)
                } else {
                    common.contains(path)
                        || declared.iter().any(|p| {
                            if p.as_str() == "." {
                                !self.ignored.contains(path)
                                    && !["pieces.toml", "owners.toml"].contains(&path.as_str())
                            } else {
                                under(path, p)
                            }
                        })
                        || units.owner(path).is_some_and(|o| packages.contains(o))
                };
                if !reads {
                    continue;
                }
                entries[..4].chunks(2).map(|e| Some(format!("{e:?}"))).collect()
            };
            if values.iter().any(Option::is_some) {
                parts.push(format!("{path}{values:?}"));
                if let Some(target) = self.ignored_links.get(path) {
                    links.push((path, target.as_ref().map_err(Clone::clone)?));
                }
                if !self.ignored_links.is_empty()
                    && entries[1].starts_with("100")
                    && values[0].is_some()
                {
                    fingerprinted.insert(path);
                }
            }
        }
        for (link, target) in links {
            if !fingerprinted.contains(target) {
                return Err(format!("{link}: link target {target:?} is not a fingerprinted file for {}; declare the target as an input or materialize the link", unit.id));
            }
            // A command following a link reads the target's full bytes, including for a projected table.
            parts.push(format!("link target {link:?} {target:?} {}", self.entries[target][0]));
        }
        Ok(parts)
    }

    fn reading(
        &self,
        units: &Units,
        unit: &Unit,
        path: &str,
        entry: &[String],
        prose: &impl Fn(&str) -> bool,
    ) -> Option<String> {
        if path == "Cargo.lock" && !unit.whole_tables && !unit.cargo_inputs {
            if let Some(graph) = self.locks.get(&entry[0]) {
                return crate::lock::project(graph, &units.command_packages(unit))
                    .map(|v| format!("{}{v}", entry[1]));
            }
        }
        if partial(path) {
            return self
                .tables
                .get(&entry[0])
                .and_then(|t| units.reads(unit, path, Some(t)))
                .map(|v| format!("{}{v}", entry[1]));
        }
        (control(path) || units.reads(unit, path, None).is_some() || units.undeclared(path, prose))
            .then(|| format!("{entry:?}"))
    }

    pub(crate) fn changed_readers(&self, units: &Units) -> BTreeMap<String, Vec<bool>> {
        self.entries
            .iter()
            .filter(|(p, _)| partial(p))
            .map(|(path, e)| {
                (
                    path.clone(),
                    units
                        .units
                        .iter()
                        .map(|u| {
                            e[..2] != e[4..]
                                && self.reading(units, u, path, &e[..2], &|_| false)
                                    != self.reading(units, u, path, &e[4..], &|_| false)
                        })
                        .collect(),
                )
            })
            .collect()
    }
}

const CONTROL_PATHS: [&str; 3] = ["Cargo.toml", "Cargo.lock", SETTINGS];

pub(crate) fn partial(path: &str) -> bool {
    CONTROL_PATHS.contains(&path) || path.starts_with("copied/") && path.ends_with(".toml")
}

/// Package names from `-p`/`--package` options of Cargo subcommands in a shell command.
fn cargo_packages(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut i = 0;
    let mut segments: Vec<Vec<&str>> = vec![vec![]];
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i..].starts_with(b"&&") || bytes[i..].starts_with(b"||") {
            segments.push(vec![]);
            i += 2;
            continue;
        }
        if matches!(bytes[i], b';' | b'|') {
            segments.push(vec![]);
            i += 1;
            continue;
        }
        let start = i;
        let mut quote = 0u8;
        while i < bytes.len() {
            let b = bytes[i];
            if quote == 0 {
                if b.is_ascii_whitespace()
                    || b == b';'
                    || b == b'|'
                    || bytes[i..].starts_with(b"&&")
                {
                    break;
                }
                if b == b'\'' || b == b'"' {
                    quote = b;
                    i += 1;
                } else if b == b'\\' && i + 1 < bytes.len() {
                    i += 1 + command[i + 1..].chars().next().map_or(0, char::len_utf8);
                } else {
                    i += 1;
                }
            } else if b == quote {
                quote = 0;
                i += 1;
            } else if quote == b'"' && b == b'\\' && i + 1 < bytes.len() {
                i += 1 + command[i + 1..].chars().next().map_or(0, char::len_utf8);
            } else {
                i += 1;
            }
        }
        segments.last_mut().unwrap().push(&command[start..i]);
    }
    let mut packages = Vec::new();
    for words in segments {
        let mut rest = words.as_slice();
        while let Some((&first, tail)) = rest.split_first() {
            if first == "env" || first.contains('=') {
                rest = tail;
            } else {
                break;
            }
        }
        let Some(&program) = rest.first() else {
            continue;
        };
        if program != "cargo" && !program.ends_with("/cargo") {
            continue;
        }
        let sep = rest.iter().position(|w| *w == "--").unwrap_or(rest.len());
        let cargo_args = &rest[1..sep];
        for pkg in crate::hourly::artifacts::option_values(cargo_args, "--package", "-p") {
            let name = pkg.trim_matches(['\'', '"']);
            if let Some(name) = name.split('@').next().filter(|n| !n.is_empty()) {
                packages.push(name);
            }
        }
    }
    packages
}

pub(crate) fn declares_timing_input(unit: &Unit, path: &str) -> bool {
    unit.paths.iter().any(|input| input == path)
}

impl Units {
    pub(crate) fn receipt_paths<'a>(&'a self, unit: &'a Unit) -> impl Iterator<Item = &'a String> {
        let hourly = (!unit.gate())
            .then(|| self.selection_packages(unit).filter_map(|p| self.inputs.get(p)).flatten());
        unit.paths.iter().chain(hourly.into_iter().flatten())
    }

    pub(crate) fn command_packages<'a>(&'a self, unit: &'a Unit) -> BTreeSet<&'a str> {
        let mut packages: BTreeSet<_> = unit.package.as_deref().into_iter().collect();
        for command in [
            Some(unit.check.as_str()),
            unit.prepare.as_deref(),
            unit.build_prepare.as_deref(),
            unit.tool_build.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            packages.extend(cargo_packages(command));
        }
        packages.extend(unit.paths.iter().filter_map(|p| self.owner(p)));
        packages
    }
    pub(crate) fn declaration_rows<'a>(
        unit: &'a Unit,
        rows: &'a [(String, toml::Value)],
    ) -> impl Iterator<Item = &'a (String, toml::Value)> {
        rows.iter()
            .filter(move |(_, row)| crate::units::copy_signature(row) == unit.copy_signature())
    }
    // Selection and receipt keys read this projection. Hourly runs every unit
    // without receipts, catching a read wrongly excluded by this narrowing.
    pub(crate) fn reads(
        &self,
        unit: &Unit,
        path: &str,
        table: Option<&toml::Value>,
    ) -> Option<String> {
        if file_unit(path).is_some() {
            return unit.reads_unit_file(path).then(String::new);
        }
        if crate::hourly::timings::is_data(path) {
            return declares_timing_input(unit, path).then(String::new);
        }
        if let Some(value) = table.filter(|_| partial(path)) {
            if unit.whole_tables || unit.cargo_inputs && crate::lockfiles::input(path) {
                return Some(value.to_string());
            }
            if let Some(raw) = value.as_str() {
                return Some(raw.into());
            }
            let packages = self.command_packages(unit);
            if path == "Cargo.lock" {
                return Some(
                    crate::lock::projection(&toml::to_string(value).unwrap(), &packages)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
            if path == "Cargo.toml" {
                let mut globals = value.as_table().cloned().unwrap_or_default();
                let mut workspace = globals
                    .remove("workspace")
                    .and_then(|v| v.as_table().cloned())
                    .unwrap_or_default();
                let members = workspace.remove("members");
                let excluded = workspace.remove("exclude");
                workspace.remove("default-members");
                let names = |rows: Option<toml::Value>| {
                    rows.and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect::<BTreeSet<_>>()
                };
                let (members, excluded) = (names(members), names(excluded));
                // A globbed membership declaration conservatively reads the manifest.
                if members.iter().chain(&excluded).any(|p| p.contains(['*', '?', '['])) {
                    return Some(value.to_string());
                }
                let membership: Vec<_> = packages
                    .iter()
                    .filter_map(|p| {
                        self.packages.get(*p).map(|v| {
                            (*p, members.contains(&v.directory) && !excluded.contains(&v.directory))
                        })
                    })
                    .collect();
                let closure: BTreeSet<_> = packages
                    .iter()
                    .flat_map(|p| self.closure(p).iter().map(String::as_str))
                    .chain(packages.iter().copied())
                    .collect();
                let keys: BTreeSet<_> = closure
                    .iter()
                    .filter_map(|p| self.packages.get(*p))
                    .flat_map(|p| p.workspace_keys.iter().map(String::as_str))
                    .collect();
                let dependencies = workspace
                    .remove("dependencies")
                    .and_then(|v| v.as_table().cloned())
                    .unwrap_or_default();
                let dependencies: Vec<_> =
                    dependencies.iter().filter(|(k, _)| keys.contains(k.as_str())).collect();
                return Some(format!("{globals:?}{workspace:?}{membership:?}{dependencies:?}"));
            }
            if path == SETTINGS {
                let mut global = value.as_table().cloned().unwrap_or_default();
                if unit.gate() {
                    if let Some(settings) =
                        global.get_mut("settings").and_then(toml::Value::as_table_mut)
                    {
                        settings.retain(|key, _| {
                            key != "simulator_limit"
                                && key != "browser_limit"
                                && !key.starts_with("hourly_")
                        });
                        if settings.is_empty() {
                            global.remove("settings");
                        }
                    }
                }
                return (!global.is_empty()).then(|| toml::Value::Table(global).to_string());
            }
            let mut declarations = Vec::new();
            crate::units::visit("", value, &mut declarations);
            let mut rows: Vec<_> =
                Self::declaration_rows(unit, &declarations).map(|(_, r)| r.to_string()).collect();
            rows.sort();
            return (!rows.is_empty()).then(|| format!("{rows:?}"));
        }
        let packages: BTreeSet<_> = self.selection_packages(unit).collect();
        let explicit = self.receipt_paths(unit).any(|p| {
            (p.as_str() != "." || !["pieces.toml", "owners.toml"].contains(&path))
                && (*p == "." || crate::under(path, p))
        });
        (unit.source.as_deref() == Some(path)
            || explicit
            || self.owner(path).is_some_and(|o| packages.contains(o)))
        .then(String::new)
    }
}

#[cfg(test)]
#[path = "tests/key_compatibility.rs"]
mod tests;
