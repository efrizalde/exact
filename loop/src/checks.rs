//! Revision-wide caps, privacy, and P15 (LLP 1177 §6).
mod declared;
mod exemptions;
mod file_cache;
mod format;
mod substitutes;

use crate::process::capture;
use crate::tree::{self as inputs, Inputs};
use crate::units::Units;
use crate::{under, validate_path, AppendLine, Finding};
use regex::{Regex, RegexBuilder, RegexSet};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub struct CheckOptions {
    pub root: PathBuf,
    pub range: Option<String>,
    pub deny: Option<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct CheckReport {
    pub schema: u32,
    #[serde(default)]
    pub budgets: Option<crate::units::BudgetDistribution>,
    pub reused: bool,
    #[serde(default)]
    pub exemptions: Vec<exemptions::Count>,
    pub passed: bool,
    pub wall_ms: u64,
    pub findings: Vec<CheckFinding>,
    pub unchecked: Vec<String>,
    pub by_category: BTreeMap<String, usize>,
    pub by_directory: BTreeMap<String, usize>,
    pub files_checked: usize,
    pub files_reused: usize,
    pub binary_unchecked: BTreeMap<String, usize>,
    pub source_files: usize,
    pub generators_checked: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckFinding {
    pub file: String,
    pub line: usize,
    pub category: String,
    pub command: String,
    #[serde(default)]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub append: Option<AppendLine>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    #[serde(default)]
    generator: Vec<Generator>,
    #[serde(default)]
    vendor: Vec<Vendor>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Generator {
    pub(crate) name: String,
    pub(crate) command: Vec<String>,
    pub(crate) outputs: Vec<String>,
}

impl Generator {
    fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() || self.command.is_empty() || self.outputs.is_empty() {
            return Err("generator rows need name, nonempty command argv, and outputs".into());
        }
        self.outputs.iter().try_for_each(|path| validate_path(path))
    }
}

pub(crate) const REVISION_TABLE: &str = "loop/tables/revision.toml";
pub(crate) const PRIVACY_EXEMPTIONS: &str = exemptions::FILE;

pub(crate) fn check_schema(file: &str, text: &str) -> Result<(), String> {
    match file {
        REVISION_TABLE => toml::from_str::<Table>(text).map(|_| ()),
        PRIVACY_EXEMPTIONS => toml::from_str::<exemptions::Table>(text).map(|_| ()),
        _ => unreachable!(),
    }
    .map_err(|e| crate::table_error(file, e))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vendor {
    path: String,
}

pub fn default_deny() -> Option<PathBuf> {
    std::env::var_os("EXACT3_PRIVACY_DENY").map(PathBuf::from).or_else(|| {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config/exact3/privacy-deny.txt"))
    })
}

impl CheckReport {
    fn include_file(&mut self, file: &Self) {
        self.files_checked += file.files_checked;
        self.source_files += file.source_files;
        for (totals, counts) in [
            (&mut self.by_category, &file.by_category),
            (&mut self.by_directory, &file.by_directory),
            (&mut self.binary_unchecked, &file.binary_unchecked),
        ] {
            for (key, count) in counts {
                *totals.entry(key.clone()).or_default() += count;
            }
        }
        self.findings.extend_from_slice(&file.findings);
    }

    /// Adds undeclared Rust and build-script inputs found by unit discovery.
    pub(crate) fn declare(
        &mut self,
        units: &Units,
        inputs: &Inputs,
        cache: Option<&Path>,
    ) -> Result<(), String> {
        for (file, line, fix) in declared::undeclared(units, inputs, cache)? {
            self.finding(&file, line, "undeclared-input", "scripts/gate check");
            self.findings.last_mut().unwrap().fix = Some(fix);
        }
        let (distribution, errors) = units.budget_report();
        self.budgets = Some(distribution);
        for fix in errors {
            self.finding("loop/tables/units.toml", 1, "blocking-budget", "scripts/gate check");
            self.findings.last_mut().unwrap().fix = Some(fix);
        }
        self.passed = self.findings.is_empty();
        Ok(())
    }

    fn finding(&mut self, file: &str, line: usize, category: &str, command: &str) {
        *self.by_category.entry(category.into()).or_default() += 1;
        *self.by_directory.entry(file.split('/').next().unwrap_or(file).into()).or_default() += 1;
        self.findings.push(CheckFinding {
            file: file.into(),
            line,
            category: category.into(),
            command: command.into(),
            fix: (category == "ownership-coverage").then(|| command.into()),
            append: None,
        });
    }
}

/// The gate's revision checks: the report, and each finding as a failure.
#[allow(clippy::too_many_arguments)]
pub(crate) fn for_gate(
    root: &Path,
    range: &str,
    change: (&str, &str),
    changed: &[String],
    deny: &Option<PathBuf>,
    cache: &Path,
    units: Option<&Units>,
    integration_commands: Option<bool>,
    deadline: Option<Instant>,
    work: std::rc::Rc<crate::work::Work>,
) -> (Option<CheckReport>, Vec<Finding>) {
    let options = CheckOptions { root: root.into(), range: Some(range.into()), deny: deny.clone() };
    let report =
        inputs::inventory_with(root, change.1, deadline, work.clone()).and_then(|inputs| {
            #[cfg(test)]
            if work.seed_exhaustive_reads {
                inputs::prefetch(inputs.values())?;
                for input in inputs.values() {
                    input.visit();
                }
            }
            inputs::prefetch(
                [
                    "pieces.toml",
                    "owners.toml",
                    "rust-toolchain.toml",
                    "loop/tables/revision.toml",
                    "loop/tables/privacy-exemptions.toml",
                ]
                .iter()
                .filter_map(|p| inputs.get(*p)),
            )?;
            let mut report = check_inputs(&options, &inputs, Some(cache), deadline, &work)?;
            let previous = |file: &str| {
                let old =
                    work.capture(root, &["git", "ls-tree", change.0, "--", file], &[], deadline)?;
                if old.is_empty() {
                    Ok(String::new())
                } else {
                    work.capture(
                        root,
                        &["git", "show", &format!("{}:{file}", change.0)],
                        &[],
                        deadline,
                    )
                }
            };
            if changed.iter().any(|path| path == "pieces.toml") {
                let bytes = inputs.get("pieces.toml").map(|input| input.bytes()).transpose()?;
                let current = String::from_utf8_lossy(bytes.unwrap_or_default());
                let before = previous("pieces.toml")?;
                let message = work.capture(
                    root,
                    &["git", "show", "-s", "--format=%B", "HEAD"],
                    &[],
                    deadline,
                )?;
                if let Err(fix) = crate::pieces::check_transition_with_changed(
                    &before, &current, &message, &inputs, changed,
                ) {
                    report.finding("pieces.toml", 1, "piece-growth", "scripts/gate");
                    report.findings.last_mut().unwrap().fix = Some(fix);
                }
            }
            if let Some(units) = units {
                report.declare(units, &inputs, Some(cache))?;
                let command = format!("scripts/gate --base {}", change.0);
                use crate::hourly::{apple_trace, timings};
                let previous_timings = || {
                    timings::RECORD_PATHS
                        .in_revision(root, change.0, false, &work, deadline)
                        .map(|(_, text)| text)
                };
                for refusal in timings::refusals(units, &inputs, changed, previous_timings, &work)?
                {
                    report.finding(refusal.file, 1, "hourly-timing", &command);
                    let finding = report.findings.last_mut().unwrap();
                    finding.fix = Some(refusal.reason);
                    finding.append = refusal.append;
                }
                for reason in apple_trace::refusals(
                    units,
                    &inputs,
                    changed,
                    || previous(apple_trace::FILE),
                    &work,
                )? {
                    report.finding(apple_trace::FILE, 1, "apple-trace", &command);
                    report.findings.last_mut().unwrap().fix = Some(reason);
                }
                for (file, line, category, fix) in
                    format::refusals(root, change, units, &inputs, deadline, &work, &[])?
                {
                    report.finding(&file, line, category, &command);
                    report.findings.last_mut().unwrap().fix = Some(fix);
                }
            }
            if integration_commands.is_none_or(|allowed| {
                allowed && report.findings.is_empty() && report.unchecked.is_empty()
            }) {
                generators(root, &inputs, &mut report, deadline)?;
            }
            report.passed = report.findings.is_empty();
            Ok(report)
        });
    match report {
        Ok(report) => {
            let failures = report.findings.iter().map(|f| {
                let fix = f.fix.as_ref().map_or(String::new(), |x| format!(": {x}"));
                Finding {
                    unit: format!("revision:{}", f.category),
                    command: f.command.clone(),
                    reason: format!("{}:{}{fix}", f.file, f.line),
                    append: f.append.clone(),
                }
            });
            let failures = failures.collect();
            (Some(report), failures)
        }
        Err(reason) => {
            let command = "scripts/gate check".into();
            (
                None,
                vec![Finding { unit: "revision:discovery".into(), command, reason, append: None }],
            )
        }
    }
}

/// Submission messages are refused before discovery, building or integration.
pub(crate) fn submission_message(message: &str, deny: Option<&Path>) -> Result<(), String> {
    let mut report = CheckReport::default();
    Patterns::load(deny)?.scan("submission", message, true, false, &mut report);
    if report.findings.is_empty() {
        return Ok(());
    }
    Err(format!(
        "message: {}; edit the submission message and retry",
        report
            .findings
            .iter()
            .map(|f| format!("{} at line {}", f.category, f.line))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Checks the working tree and the commit messages of `range`.
pub fn check(options: &CheckOptions) -> Result<CheckReport, String> {
    check_with(options, None, Units::load_blocking)
}

pub fn check_cached(options: &CheckOptions, cache: &Path) -> Result<CheckReport, String> {
    check_with(options, Some(cache), Units::load_blocking)
}

#[cfg(test)]
pub(crate) fn check_fixture(options: &CheckOptions) -> Result<CheckReport, String> {
    check_with(options, None, Units::load)
}

fn check_with(
    options: &CheckOptions,
    cache: Option<&Path>,
    discover: impl FnOnce(&Path, Option<Instant>) -> Result<Units, String>,
) -> Result<CheckReport, String> {
    let start = Instant::now();
    let root = options.root.canonicalize().map_err(|e| e.to_string())?;
    let units = discover(&root, None)?;
    let inputs = inputs::inventory(&root, None)?;
    let mut report = check_inputs(options, &inputs, cache, None, &crate::work::Work::default())?;
    generators(&root, &inputs, &mut report, None)?;
    report.declare(&units, &inputs, cache)?;
    report.wall_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

pub(crate) fn check_inputs(
    options: &CheckOptions,
    inputs: &Inputs,
    cache: Option<&Path>,
    deadline: Option<Instant>,
    work: &crate::work::Work,
) -> Result<CheckReport, String> {
    let start = Instant::now();
    let root = &options.root;
    let deny_bytes = match options.deny.as_ref().map(fs::read).transpose() {
        Ok(Some(bytes)) => inputs::digest([b"present".as_slice(), bytes.as_slice()]),
        Ok(None) => "absent".into(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "absent".into(),
        Err(_) => return Err("cannot read privacy deny-list; check its permissions".into()),
    };
    let identity =
        inputs::digest([deny_bytes.as_bytes(), env!("EXACT_LOOP_IMPLEMENTATION").as_bytes()]);
    let key = inputs::content_key(inputs, &inputs.keys().cloned().collect(), &identity);
    let cached_path = cache.map(|c| c.join("revision-checks").join(format!("{key}.json")));
    let mut report = if let Some(saved) =
        cached_path.as_ref().map(|p| crate::read_json::<CheckReport>(p)).transpose()?.flatten()
    {
        CheckReport { reused: true, files_reused: saved.files_checked, ..saved }
    } else {
        let report = inspect(inputs, options.deny.as_deref(), cache, &identity)?;
        if let Some(path) = &cached_path {
            fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
            crate::write_json(path, &report)?;
        }
        report
    };
    if let Some(range) = &options.range {
        let commits = work.capture(root, &["git", "rev-list", range, "--"], &[], deadline)?;
        let patterns = Patterns::load(options.deny.as_deref())?;
        for commit in commits.lines() {
            let message =
                work.capture(root, &["git", "show", "-s", "--format=%B", commit], &[], deadline)?;
            patterns.scan(&format!("commits/{commit}"), &message, true, false, &mut report);
        }
    }
    let range = options.range.as_ref().map(|r| format!(" --range {r}")).unwrap_or_default();
    let deny = options.deny.as_deref().unwrap_or(Path::new("/dev/null"));
    let reproduce = format!("scripts/gate check{range} --deny {}", deny.display());
    for finding in &mut report.findings {
        finding.command.clone_from(&reproduce);
    }
    report.passed = report.findings.is_empty();
    report.wall_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

fn table(inputs: &Inputs) -> Result<Table, String> {
    let parsed: Table = inputs
        .get(REVISION_TABLE)
        .map(|i| {
            toml::from_str(std::str::from_utf8(i.bytes()?).map_err(|e| e.to_string())?)
                .map_err(|e| crate::table_error(REVISION_TABLE, e))
        })
        .transpose()?
        .unwrap_or_default();
    for vendor in &parsed.vendor {
        validate_path(&vendor.path)?;
    }
    for generator in &parsed.generator {
        generator.validate()?;
    }
    Ok(parsed)
}

pub(crate) fn inspect(
    inputs: &Inputs,
    deny: Option<&Path>,
    cache: Option<&Path>,
    identity: &str,
) -> Result<CheckReport, String> {
    inspect_inner(
        inputs,
        deny,
        cache,
        identity,
        #[cfg(test)]
        None,
    )
}

fn inspect_inner(
    inputs: &Inputs,
    deny: Option<&Path>,
    cache: Option<&Path>,
    identity: &str,
    #[cfg(test)] publications: Option<&mut usize>,
) -> Result<CheckReport, String> {
    let patterns = Patterns::load(deny)?;
    let table = table(inputs)?;
    let mut report =
        CheckReport { schema: 1, unchecked: patterns.unchecked.clone(), ..Default::default() };
    if let Some(input) = inputs.get("pieces.toml") {
        if let Err(fix) = crate::pieces::validate(&String::from_utf8_lossy(input.bytes()?)) {
            report.finding("pieces.toml", 1, "piece-growth", "scripts/gate check");
            report.findings.last_mut().unwrap().fix = Some(fix);
        }
    }
    let table_key = inputs.get(REVISION_TABLE).map_or("absent", |i| i.fingerprint.as_str());
    let scope = inputs::digest([identity.as_bytes(), table_key.as_bytes()]);
    let mut cache = cache
        .map(|c| file_cache::FileCache::open(c.join("file-checks").join(scope)))
        .transpose()?;
    inputs::prefetch(inputs.values().filter(|i| {
        i.link.is_none() && cache.as_ref().is_none_or(|c| !c.contains(&i.fingerprint))
    }))?;
    for (name, input) in inputs {
        if input.link.is_some() {
            continue;
        }
        let key = &input.fingerprint;
        let packed = cache.as_ref().and_then(|c| c.packed(key));
        let loose = cache
            .as_ref()
            .filter(|_| packed.is_none())
            .map(|c| c.read_loose(key))
            .transpose()?
            .flatten();
        if let Some(file) = packed.or(loose.as_ref()) {
            report.files_reused += 1;
            report.include_file(file);
        } else {
            let file = inspect_file(name, input, &patterns, &table)?;
            report.include_file(&file);
            if let Some(cache) = &mut cache {
                cache.record(key, file)?;
            }
        }
    }
    if let Some(cache) = &mut cache {
        cache.flush()?;
        #[cfg(test)]
        if let Some(publications) = publications {
            *publications = cache.publications;
        }
    }
    inputs::prefetch(report.findings.iter().filter_map(|f| inputs.get(&f.file)))?;
    exemptions::apply(inputs, &mut report, &patterns.categories)?;
    if let Some(input) = inputs.get("owners.toml") {
        let owners = crate::owners::Owners::parse(
            std::str::from_utf8(input.bytes()?).map_err(|e| e.to_string())?,
        )?;
        for name in inputs.keys() {
            if owners.row(name).is_err() {
                report.finding(
                    name,
                    1,
                    "ownership-coverage",
                    &format!(
                        "add [[owner]] path = {:?}, owner = <lane> to owners.toml",
                        name.split('/').next().unwrap()
                    ),
                );
            }
        }
    }
    report.passed = report.findings.is_empty();
    Ok(report)
}

fn inspect_file(
    name: &str,
    input: &inputs::Input,
    patterns: &Patterns,
    table: &Table,
) -> Result<CheckReport, String> {
    input.visit();
    let mut report = CheckReport::default();
    report.files_checked += 1;
    // Invalid UTF-8 cannot hide source text; binary assets are not source files.
    let source = is_source(name, input.bytes()?);
    let content = String::from_utf8_lossy(input.bytes()?);
    if source {
        report.source_files += 1;
        if content.lines().count() > 1500 {
            report.finding(name, 1501, "source-cap", "scripts/gate check");
        }
    }
    if is_binary(name) && !source {
        *report.binary_unchecked.entry(name.split('/').next().unwrap().into()).or_default() += 1;
        return Ok(report);
    }
    if input.bytes()?.contains(&0) && !source && !is_text(name) {
        report.finding(name, 1, "unrecognized-nul", "scripts/gate check");
    }
    let basename = Path::new(name).file_name().unwrap().to_string_lossy();
    let legal_path = name.starts_with("vendor/")
        || ["LICENSE", "NOTICE", "COPYING", "AUTHORS"].iter().any(|p| basename.starts_with(p));
    let vendor = legal_path
        && (table.vendor.is_empty()
            || !name.starts_with("vendor/")
            || table.vendor.iter().any(|v| under(name, &v.path)));
    patterns.scan(name, &content, false, vendor, &mut report);
    substitutes::scan(name, &content, &mut report);
    Ok(report)
}

fn is_binary(name: &str) -> bool {
    let extension =
        Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase();
    "wav der heic heif png jpg jpeg gif webp ico avif ttf otf woff woff2 wasm pdf zip gz mp3 mp4"
        .split_whitespace()
        .any(|e| e == extension)
}

fn is_text(name: &str) -> bool {
    matches!(
        Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or(""),
        "txt" | "md" | "toml" | "json" | "jsonl" | "yaml" | "yml" | "xml" | "svg" | "csv" | "lock"
    )
}

fn is_source(name: &str, bytes: &[u8]) -> bool {
    let extension = Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or("");
    "rs js mjs cjs jsx ts tsx py sh bash zsh c h cc cpp hpp m mm swift kt java go lean css html wgsl glsl contract ex sql rb"
        .split_whitespace().any(|e| e == extension) || bytes.starts_with(b"#!")
}

struct Patterns {
    set: RegexSet,
    categories: Vec<String>,
    unchecked: Vec<String>,
    trailer: Regex,
    author: Regex,
    legal: Regex,
    colors: Regex,
    urls: Regex,
    url_tokens: Regex,
    email: Regex,
}

impl Patterns {
    fn load(deny: Option<&Path>) -> Result<Self, String> {
        // Patterns describe categories, never private literal examples.
        let builtins = [
            (
                "internal-host",
                r"(?i)(?:(?:^|[^a-z0-9_.-])(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+(?:internal|corp|lan|local|ts\.net)\b(?:$|[^a-z0-9.-])|(?:^|[^a-z0-9.])(?:10\.(?:(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.){2}(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])|172\.(?:1[6-9]|2[0-9]|3[01])\.(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])|192\.168\.(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9])\.(?:25[0-5]|2[0-4][0-9]|1[0-9]{2}|[1-9]?[0-9]))(?:$|[^a-z0-9.]))",
            ),
            (
                "home-path",
                r#"(?:^|[\s"'`(<=>]|file://)(?:(?:/Users/|/home/)[^/\s"'`]+(?:/|\b)|~[^/\s"'`]*/)[^\s"'`]*"#,
            ),
            ("email", r"(?i)\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b"),
            (
                "issue-reference",
                r"(?i)(?:\b(?:issue|pr|pull request)\s*#?\s*\d+\b|/(?:issues|pull)/\d+\b|\b(?:fixes|closes|resolves|see|refs)\s+#[0-9]+\b|\(#[0-9]+\)\s*$)",
            ),
            (
                "attribution",
                r"(?:\b(?i:decision|decided|approved|agreed|chosen|accepted|rejected)\b\s*(?:(?i:on|at)\s*)?[:,(]?\s*\d{4}[-/]\d{1,2}[-/]\d{1,2}\b|\([A-Z][a-z]+(?: [A-Z][a-z]+)*,\s*\d{4}[-/]\d{1,2}[-/]\d{1,2}\))",
            ),
        ];
        let mut categories: Vec<String> = builtins.iter().map(|(c, _)| (*c).into()).collect();
        let mut expressions: Vec<String> = builtins.iter().map(|(_, p)| (*p).into()).collect();
        let mut unchecked = Vec::new();
        let external = match deny.map(fs::read_to_string).transpose() {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err("cannot read privacy deny-list; check its permissions".into()),
        };
        if let Some(text) = external {
            for (i, line) in text.lines().enumerate() {
                if line.trim().is_empty() || line.trim_start().starts_with('#') {
                    continue;
                }
                let (category, pattern) = line.split_once('\t').ok_or_else(|| {
                    format!("deny-list line {} needs category, tab, regex", i + 1)
                })?;
                if category.trim().is_empty() || pattern.is_empty() {
                    return Err(format!("deny-list line {} is empty", i + 1));
                }
                // Never echo the expression, even in a regex parser error.
                RegexBuilder::new(pattern).case_insensitive(true).build().map_err(|_| {
                    format!("deny-list line {} has invalid Rust regex syntax", i + 1)
                })?;
                categories.push(category.into());
                expressions.push(format!("(?i:{pattern})"));
            }
        } else {
            unchecked.extend(
                ["people", "frameworks", "private-references", "private-design"]
                    .map(str::to_string),
            );
        }
        Ok(Self {
            set: RegexSet::new(expressions)
                .map_err(|_| "cannot compile privacy category patterns")?,
            categories,
            unchecked,
            urls: Regex::new(
                r#"(?:[A-Za-z][A-Za-z0-9+.-]*://[^/\s"'`<>]+|//(?:[^/\s"'`<>:@]+:[^/\s"'`<>@]*@[^/\s"'`<>]+|[^/\s"'`<>@]+@[^/\s"'`<>]+/))"#,
            )
            .unwrap(),
            url_tokens: Regex::new(
                r#"(?:(?i:file://)[^\s"'`<>]+|(?:[A-Za-z][A-Za-z0-9+.-]*:)?//[^\s"'`<>]+)"#,
            )
            .unwrap(),
            email: Regex::new(r"(?i)\b[A-Z0-9._%+-]+@([A-Z0-9.-]+\.[A-Z]{2,})\b").unwrap(),
            legal: Regex::new(r"(?i)^\s*(?:(?://|/\*+|\*|#|--|<!--)\s*)?(?:Copyright\b|\(c\)|SPDX-License-Identifier:|Licensed under\b)").unwrap(),
            colors: Regex::new(r##"(?i)(?:#[0-9a-f]{3,8}\s*;|color\s*:\s*#[0-9a-f]{3,8}\b|["']#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{4}|[0-9a-f]{3})["'])"##).unwrap(),
            author: Regex::new(r"(?i)^Co-Authored-By: [^<>\r\n]+ <[^<>\s@]+@[^<>\s@]+>").unwrap(),
            trailer: Regex::new(
                r"(?i)^[A-Z][A-Z-]*: .+$",
            )
            .unwrap(),
        })
    }

    fn scan(&self, file: &str, text: &str, commit: bool, vendor: bool, report: &mut CheckReport) {
        let lines: Vec<_> = text.lines().collect();
        let trailer_start = if commit {
            let end = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
            let start =
                lines[..end].iter().rposition(|l| l.trim().is_empty()).map_or(end, |i| i + 1);
            if start < end && lines[start..end].iter().all(|l| self.trailer.is_match(l)) {
                start
            } else {
                usize::MAX
            }
        } else {
            usize::MAX
        };
        for (index, line) in lines.iter().enumerate() {
            let masked = if commit && index >= trailer_start {
                self.author.replace(line, "Co-Authored-By: ")
            } else {
                std::borrow::Cow::Borrowed(*line)
            };
            let line = masked.as_ref();
            let legal = vendor && self.legal.is_match(line);
            for matched in self.set.matches(line).iter() {
                let category = &self.categories[matched];
                if legal && matches!(category.as_str(), "email" | "person" | "people") {
                    continue;
                }
                if category == "issue-reference" {
                    let masked = self.colors.replace_all(line, "COLOR");
                    if !self.set.matches(&masked).matched(matched) {
                        continue;
                    }
                }
                if category == "home-path" {
                    let outside = self.url_tokens.replace_all(line, |caps: &regex::Captures| {
                        let m = &caps[0];
                        if m.len() >= 7 && m[..7].eq_ignore_ascii_case("file://") {
                            m.to_string()
                        } else {
                            "URL".to_string()
                        }
                    });
                    if !self.set.matches(&outside).matched(matched) {
                        continue;
                    }
                }
                if category == "email" {
                    let outside = self.urls.replace_all(line, "URL");
                    if !self.email.captures_iter(&outside).any(|capture| !reserved(&capture[1])) {
                        continue;
                    }
                }
                report.finding(file, index + 1, category, "scripts/gate check");
            }
        }
    }
}

fn reserved(domain: &str) -> bool {
    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
    ["example.com", "example.org", "example.net", "test", "example", "invalid", "localhost"]
        .iter()
        .any(|suffix| domain == *suffix || domain.ends_with(&format!(".{suffix}")))
}

fn generators(
    root: &Path,
    inputs: &Inputs,
    report: &mut CheckReport,
    deadline: Option<Instant>,
) -> Result<(), String> {
    let table = table(inputs)?;
    if table.generator.is_empty() {
        return Ok(());
    }
    let view = tempfile::tempdir().map_err(|e| e.to_string())?;
    inputs::prefetch(inputs.values().filter(|i| i.link.is_none()))?;
    let target = root.join("target/exact3-generators");
    for generator in table.generator {
        inputs::sync_snapshot(inputs, view.path())?;
        let command = generator.command.join(" ");
        let args: Vec<&str> = generator.command.iter().map(String::as_str).collect();
        let result = capture(view.path(), &args, &[("CARGO_TARGET_DIR", &target)], deadline);
        report.generators_checked += 1;
        if let Err(error) = result {
            if crate::process::stopped(&error) {
                return Err(error);
            }
            report.finding(
                &format!("generator/{}", generator.name),
                0,
                "generator-command",
                &command,
            );
            continue;
        }
        for path in generator.outputs {
            let expected = inputs.get(&path).filter(|i| i.link.is_none()).map(inputs::Input::oid);
            let generated = view.path().join(&path);
            let generated_hash = if fs::symlink_metadata(&generated).is_ok_and(|m| m.is_file()) {
                Some(capture(
                    root,
                    &[
                        "git",
                        "hash-object",
                        "--no-filters",
                        generated.to_str().ok_or("non UTF-8 generator output")?,
                    ],
                    &[],
                    deadline,
                )?)
            } else {
                None
            };
            if expected.is_none() || generated_hash.as_deref().map(str::trim) != expected {
                report.finding(&path, 1, "generator-drift", &command);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
