//! Generates the CLI's table and dispatch from `tables/operations.toml`
//! (LLP 1172.025 A4, P15), refusing a table that does not hold together.
//! A refusal id or handler that does not exist fails the build where the
//! generated code names it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    hosts: Vec<String>,
    refusals: Vec<String>,
    budget: Budget,
    flag: Vec<Flag>,
    section: Vec<Section>,
    output_defs: BTreeMap<String, String>,
    operation: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    title: String,
    verbs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    verbs: usize,
    help_bytes: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flag {
    name: String,
    help: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arg {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    required: bool,
    #[serde(default)]
    positional: bool,
    help: String,
    /// An integer's bounds, both inclusive and both required.
    min: Option<i64>,
    max: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    name: String,
    required: bool,
    help: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    verb: String,
    summary: String,
    description: String,
    handler: String,
    hosts: Vec<String>,
    #[serde(default)]
    engine: bool,
    #[serde(default)]
    host_optional: bool,
    target: Option<Target>,
    #[serde(default)]
    flags: Vec<Flag>,
    #[serde(default)]
    args: Vec<Arg>,
    side_effects: Vec<String>,
    progress: String,
    cancellation: String,
    refusals: Vec<String>,
    output: String,
    output_defs: Option<String>,
    refused: Option<String>,
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    source_revision(&root);
    // Match the Contract CLI stack for deep plans, including debug builds.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let arg = if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            "/STACK:8388608"
        } else {
            "-Wl,--stack,8388608"
        };
        println!("cargo:rustc-link-arg-bin=exact={arg}");
    }
    let path = root.join("tables/operations.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).unwrap();
    let table: Table = toml::from_str(&text)
        .unwrap_or_else(|e| fail(&format!("tables/operations.toml does not parse: {e}")));

    let mut global = BTreeSet::new();
    for flag in &table.flag {
        check_word(&flag.name, "flag");
        if !global.insert(flag.name.as_str()) {
            fail(&format!("global flag `--{}` is declared twice", flag.name));
        }
    }
    for want in ["json", "strict", "help"] {
        if !global.contains(want) {
            fail(&format!(
                "the global flag `--{want}` is missing; the envelope and the parser need it"
            ));
        }
    }
    let hosts: BTreeSet<&str> = table.hosts.iter().map(String::as_str).collect();
    let mut verbs = BTreeSet::new();
    let mut ops = String::new();
    for row in &table.operation {
        check_row(row, &hosts, &global, &mut verbs);
        let target = match &row.target {
            None => "None".to_string(),
            Some(t) => format!(
                "Some(TargetSpec {{ name: {:?}, required: {}, help: {:?} }})",
                t.name, t.required, t.help
            ),
        };
        let _ = writeln!(
            ops,
            "    OpSpec {{\n        verb: {:?},\n        summary: {:?},\n        description: {:?},\n        \
             handler: {},\n        hosts: &{:?},\n        engine: {},\n        host_optional: {},\n        target: {target},\n        flags: &[{}],\n        \
             args: &[{}],\n        side_effects: &[{}],\n        progress: Progress::{},\n        cancellation: Cancellation::{},\n        \
             refusals: &[{}],\n        output: {:?},\n        refused: {:?},\n    }},",
            row.verb,
            row.summary,
            row.description.trim(),
            if std::env::var_os("CARGO_CFG_UNIX").is_none()
                && (row.handler.starts_with("exact_session::cli::")
                    || row.handler.starts_with("crate::ops::verify::"))
            {
                "crate::ops::session_unavailable"
            } else {
                &row.handler
            },
            row.hosts,
            row.engine,
            row.host_optional,
            flags(&row.flags),
            row.args.iter().map(|a| format!(
                "ArgSpec {{ name: {:?}, kind: ArgKind::{}, required: {}, positional: {}, help: {:?}, range: {:?} }}",
                a.name, variant(&a.kind), a.required, a.positional, a.help, a.min.zip(a.max)
            )).collect::<Vec<_>>().join(", "),
            row.side_effects.iter().map(|s| format!("SideEffect::{}", variant(s))).collect::<Vec<_>>().join(", "),
            variant(&row.progress),
            variant(&row.cancellation),
            ids(&row.refusals),
            output_schema(row, &table.output_defs),
            row.refused.as_deref().map(str::trim),
        );
    }
    if !verbs.contains("help") {
        fail("the table needs a `help` row: `--help` runs it");
    }
    let section = |s: &Section| format!("({:?}, &{:?})", s.title, s.verbs);
    let sections: Vec<_> = table.section.iter().map(section).collect();
    let generated = format!(
        "pub const HOSTS: &[&str] = &{:?};\n\
         pub static GLOBAL_FLAGS: &[FlagSpec] = &[{}];\n\
         pub static GLOBAL_REFUSALS: &[exact_diag::Id] = &[{}];\n\
         pub const BUDGET: Budget = Budget {{ verbs: {}, help_bytes: {} }};\n\
         pub static SECTIONS: &[(&str, &[&str])] = &[{}];\n\
         pub static OPERATIONS: &[OpSpec] = &[\n{ops}];\n",
        table.hosts,
        flags(&table.flag),
        ids(&table.refusals),
        table.budget.verbs,
        table.budget.help_bytes,
        sections.join(", "),
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("table.rs"), generated).unwrap();
}

fn source_revision(root: &std::path::Path) {
    let git = |args: &[&str]| {
        let result = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .ok()?;
        result
            .status
            .success()
            .then(|| String::from_utf8_lossy(&result.stdout).trim().to_owned())
    };
    let Some(revision) = git(&["rev-parse", "HEAD"]) else {
        return;
    };
    println!("cargo:rustc-env=EXACT_SOURCE_REVISION={revision}");
    let branch = git(&["symbolic-ref", "--quiet", "HEAD"]);
    for name in ["HEAD", "packed-refs"].into_iter().chain(branch.as_deref()) {
        if let Some(path) = git(&["rev-parse", "--path-format=absolute", "--git-path", name]) {
            if std::path::Path::new(&path).is_file() {
                println!("cargo:rerun-if-changed={path}");
            }
        }
    }
}

fn check_row(
    row: &Row,
    hosts: &BTreeSet<&str>,
    global: &BTreeSet<&str>,
    verbs: &mut BTreeSet<String>,
) {
    let at = format!("operation `{}`", row.verb);
    for word in row.verb.split(' ') {
        check_word(word, "verb");
    }
    if hosts.contains(row.verb.as_str()) {
        fail(&format!("{at}: a verb may not be a host's name"));
    }
    if !verbs.insert(row.verb.clone()) {
        fail(&format!("{at} is declared twice"));
    }
    if row.summary.trim().is_empty() || row.description.trim().is_empty() {
        fail(&format!("{at}: summary and description are required"));
    }
    for host in &row.hosts {
        if !hosts.contains(host.as_str()) {
            fail(&format!(
                "{at}: host `{host}` is not in the table's `hosts`"
            ));
        }
    }
    if row.host_optional && (row.engine || row.hosts.is_empty()) {
        fail(&format!(
            "{at}: `host_optional` requires at least one host and cannot combine with `engine`"
        ));
    }
    let mut own = BTreeSet::new();
    for flag in &row.flags {
        check_word(&flag.name, "flag");
        if global.contains(flag.name.as_str()) || !own.insert(flag.name.as_str()) {
            fail(&format!(
                "{at}: flag `--{}` is declared twice or shadows a global flag",
                flag.name
            ));
        }
    }
    for arg in &row.args {
        check_word(&arg.name, "argument");
        if global.contains(arg.name.as_str()) || !own.insert(arg.name.as_str()) {
            fail(&format!(
                "{at}: argument `--{}` is declared twice or shadows a flag",
                arg.name
            ));
        }
        if !["string", "path", "integer"].contains(&arg.kind.as_str()) {
            fail(&format!(
                "{at}: argument `--{}` must be of type string, path or integer",
                arg.name
            ));
        }
        let bounded = matches!((arg.min, arg.max), (Some(min), Some(max)) if min <= max);
        let given = arg.min.is_some() || arg.max.is_some();
        if bounded != (arg.kind == "integer") || given != bounded {
            fail(&format!(
                "{at}: argument `--{}`: an integer needs `min` <= `max`, and only an integer has them",
                arg.name
            ));
        }
    }
    for effect in &row.side_effects {
        if !["writes-files", "network", "spawns", "device"].contains(&effect.as_str()) {
            fail(&format!(
                "{at}: side effect `{effect}` is not writes-files, network, spawns or device"
            ));
        }
    }
    if !["none", "events"].contains(&row.progress.as_str()) {
        fail(&format!("{at}: progress must be none or events"));
    }
    if !["instant", "per-file"].contains(&row.cancellation.as_str()) {
        fail(&format!("{at}: cancellation must be instant or per-file"));
    }
}

fn output_schema(row: &Row, shared: &BTreeMap<String, String>) -> String {
    let at = format!("operation `{}`", row.verb);
    let parse = |name: &str, text: &str| match serde_json::from_str(text) {
        Ok(object @ Value::Object(_)) => object,
        Ok(_) => fail(&format!("{at}: {name} must be a JSON schema object")),
        Err(e) => fail(&format!("{at}: {name} is not JSON: {e}")),
    };
    if let Some(refused) = &row.refused {
        parse("refused", refused);
    }
    let mut output = parse("output", &row.output);
    if let Some(name) = &row.output_defs {
        let defs = shared
            .get(name)
            .unwrap_or_else(|| fail(&format!("{at}: unknown output_defs `{name}`")));
        if output.get("$defs").is_some() {
            fail(&format!("{at}: output defines $defs twice"));
        }
        output["$defs"] = parse(name, defs);
    }
    output.to_string()
}

fn check_word(word: &str, what: &str) {
    let ok = word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        fail(&format!(
            "{what} `{word}` must be lowercase letters, digits and `-`, starting with a letter"
        ));
    }
}

fn flags(flags: &[Flag]) -> String {
    flags
        .iter()
        .map(|f| format!("FlagSpec {{ name: {:?}, help: {:?} }}", f.name, f.help))
        .collect::<Vec<_>>()
        .join(", ")
}

fn ids(names: &[String]) -> String {
    names
        .iter()
        .map(|n| {
            format!(
                "exact_diag::ids::{}",
                n.to_ascii_uppercase().replace(['.', '-'], "_")
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn variant(word: &str) -> String {
    word.split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1)
}
