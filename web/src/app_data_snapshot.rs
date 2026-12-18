//! Prepared answers are author data. Only the publication tool runs the generator.
use super::rust_plan::{Entry, Refusal};
use base64::{engine::general_purpose::STANDARD, Engine};
use exact_plan::{Plan, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

const LIMIT: usize = 16 << 20;
const MAX_CALLS: usize = 1024;
// Bump when changing the projection, interpreter policy or record-order protocol.
const RECIPE: &[u8] = b"exact-rust-answers-1/wasm32/64MiB/10000000/record-order-1";

fn refuse(message: impl Into<String>) -> Refusal {
    Refusal::new("rust.snapshot", message)
}

fn read(root: &Path, name: &str) -> Result<Vec<u8>, Refusal> {
    let path = root.join(name);
    if path.canonicalize().ok().as_ref() != Some(&path) || !path.is_file() {
        return Err(refuse(format!("Expected a regular app file at {name}")));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| refuse(format!("{name} could not be read ({e})")))?;
    if bytes.len() > LIMIT {
        return Err(refuse(format!("{name} exceeds 16 MiB")));
    }
    Ok(bytes)
}

pub fn package(root: &Path) -> Result<Option<String>, Refusal> {
    let json: serde_json::Value = match fs::read(root.join("app.json")) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|e| refuse(format!("app.json {e}")))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(refuse(format!("app.json {e}"))),
    };
    let Some(module) = json.pointer("/rust/module") else {
        return Ok(None);
    };
    if root.join("app.ts").exists()
        || root.join("store.rs").exists()
        || json.pointer("/host/linux/store").is_some()
        || json.pointer("/host/linux/local").is_some()
    {
        return Err(refuse(
            "A Rust snapshot cannot supply calls alongside a script or native store",
        ));
    }
    let name = module["package"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| refuse("Declare rust.module.package in app.json"))?;
    Ok(Some(name.to_owned()))
}

/// A module under rust/ supplies fixed queries. Live exports have a separate carrier.
pub fn fixed_package(root: &Path) -> Result<Option<String>, Refusal> {
    if !root.join("rust").is_dir() {
        return Ok(None);
    }
    let name = package(root)?;
    if name.is_some() && (root.join("app.ibc").exists() || root.join("logic").exists()) {
        return Err(refuse(
            "A Rust snapshot cannot supply calls alongside app.ibc or live logic",
        ));
    }
    Ok(name)
}

pub fn inputs(root: &Path, package: &str) -> Result<String, Refusal> {
    let root = root.canonicalize().map_err(|e| refuse(e.to_string()))?;
    let mut hash = Sha256::new();
    for bytes in [
        RECIPE,
        &exact_plan::FORMAT_DIGEST.to_le_bytes(),
        package.as_bytes(),
        &read(&root, "rust/Cargo.toml")?,
        &read(&root, "rust/src/lib.rs")?,
    ] {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answers {
    inputs: String,
    module: String,
    calls: Vec<(String, String)>,
}

impl Answers {
    fn checksum(&self) -> String {
        format!("{:x}", Sha256::digest(serde_json::to_vec(self).unwrap()))
    }
}

fn closed(
    entry: &Entry<'_>,
    mut call: impl FnMut(&[u8]) -> Result<Vec<u8>, Refusal>,
) -> Result<Plan, Refusal> {
    let plan = entry.plan;
    let app = |name| !exact_plan::host_owned_source(plan.str(name));
    if !plan.fetches.is_empty()
        || !plan.modules.is_empty()
        || !plan.mutations.is_empty()
        || !plan.tools.is_empty()
        || plan
            .sources
            .iter()
            .any(|s| app(s.name) && !entry.names().contains(plan.str(s.name)))
    {
        return Err(refuse("Every app source must have a fixed Rust query"));
    }
    entry.evaluate(|request| {
        let bytes = call(request)?;
        Value::from_bytes_bounded(&bytes, (1_000_000, LIMIT))
            .ok()
            .flatten()
            .filter(|value| value.to_bytes() == bytes)
            .ok_or_else(|| refuse("Expected one bounded, canonical answer"))
    })
}

fn fold(entry: &Entry<'_>, baked: Plan) -> Result<Plan, Refusal> {
    let app = |name| !exact_plan::host_owned_source(entry.plan.str(name));
    let mut folded = entry.fold(baked)?;
    if folded.resources.iter().any(|r| app(r.source)) {
        return Err(refuse("A Rust call still needs a runtime provider"));
    }
    folded.sources.retain(|s| !app(s.name));
    folded.validate().map_err(|e| refuse(e.to_string()))?;
    Ok(folded)
}

pub fn prepare(
    entry: &Entry<'_>,
    inputs: String,
    wasm: &[u8],
    mut call: impl FnMut(&[u8]) -> Result<Vec<u8>, Refusal>,
) -> Result<Vec<u8>, Refusal> {
    let mut calls = Vec::new();
    let mut budget = LIMIT;
    let baked = closed(entry, |request| {
        let answer = call(request)?;
        budget = budget
            .checked_sub(request.len() + answer.len())
            .filter(|_| calls.len() < MAX_CALLS)
            .ok_or_else(|| refuse("Too many Rust answers"))?;
        calls.push((STANDARD.encode(request), STANDARD.encode(&answer)));
        Ok(answer)
    })?;
    fold(entry, baked)?;
    calls.sort_unstable();
    let answers = Answers {
        inputs,
        module: format!("{:x}", Sha256::digest(wasm)),
        calls,
    };
    let mut bytes = serde_json::to_vec_pretty(&(answers.checksum(), answers)).unwrap();
    bytes.push(b'\n');
    if bytes.len() > LIMIT {
        return Err(refuse("Rust answers exceed 16 MiB"));
    }
    Ok(bytes)
}

/// Only a fixed answer with a literal boolean guard can rule out an arm.
pub fn excludes_arm(plan: &Plan, arm: exact_plan::ArmsId) -> bool {
    let region = plan.region(plan.arm(arm).region);
    region.kind == exact_plan::RegionKind::When
        && crate::baked_arms::branch(plan, region.subject)
            .is_some_and(|chosen| region.arms.iter().nth(chosen) != Some(arm))
}

pub fn apply(root: &Path, package: &str, plan: &Plan) -> Result<Plan, Refusal> {
    let entry = Entry::new(plan)?;
    fold(&entry, replay(root, package, &entry)?)
}

/// Keep the checked values and argument identities for delivery as individual calls.
pub fn queries(root: &Path, package: &str, plan: &Plan) -> Result<Plan, Refusal> {
    match fs::symlink_metadata(root.join("rust/answers.json")) {
        Ok(_) => replay(root, package, &Entry::new(plan)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            super::rust::invoke(plan, root, package, "queries").map(|(baked, _)| baked)
        }
        Err(e) => Err(refuse(e.to_string())),
    }
}

fn replay(root: &Path, package: &str, entry: &Entry<'_>) -> Result<Plan, Refusal> {
    let root = root.canonicalize().map_err(|e| refuse(e.to_string()))?;
    let bytes = read(&root, "rust/answers.json")?;
    let (digest, answers): (String, Answers) =
        serde_json::from_slice(&bytes).map_err(|_| refuse("Malformed Rust answers"))?;
    if answers.inputs != inputs(&root, package)? {
        return Err(refuse("Rust inputs changed"));
    }
    if answers.calls.len() > MAX_CALLS
        || answers.calls.windows(2).any(|w| w[0].0 >= w[1].0)
        || digest != answers.checksum()
    {
        return Err(refuse("Damaged or duplicate Rust answers"));
    }
    let mut calls: BTreeMap<_, _> = answers.calls.into_iter().collect();
    let baked = closed(entry, |request| {
        let answer = calls
            .remove(&STANDARD.encode(request))
            .ok_or_else(|| refuse("Missing Rust answer for these arguments"))?;
        STANDARD
            .decode(answer)
            .map_err(|_| refuse("Malformed Rust answer"))
    })?;
    if !calls.is_empty() {
        return Err(refuse("Unexpected Rust answers"));
    }
    Ok(baked)
}

#[test]
fn seeded_snapshot_requires_exact_coverage_and_preserves_live_resources() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("rust/src")).unwrap();
    fs::write(root.join("rust/Cargo.toml"), "").unwrap();
    fs::write(root.join("rust/src/lib.rs"), "").unwrap();
    let path = root.join("rust/answers.json");
    let source = r#"type Viewport = { width: number }
component App:
  resource viewport = exactViewport() as shape Viewport
  resource word = label("a") as shape string
  view:
    column:
      text word
      text viewport.width.toString()
"#;
    let plan = contract::compile(source).unwrap();
    let data = prepare(
        &Entry::new(&plan).unwrap(),
        inputs(root, "letters").unwrap(),
        b"module",
        |_| Ok(Value::str("A").to_bytes()),
    )
    .unwrap();
    fs::write(&path, &data).unwrap();
    let replay = || apply(root, "letters", &plan);
    let result = replay().unwrap();
    assert_eq!(result.resources.len(), 1);
    assert_eq!(result.sources.len(), 1);
    assert_eq!(result.str(result.sources[0].name), "exactViewport");
    assert!(apply(root, "other", &plan).is_err());
    let (hash, mut answers): (String, Answers) = serde_json::from_slice(&data).unwrap();
    let (key, answer) = answers.calls.pop().unwrap();
    for calls in [
        vec![],
        vec![(key.clone(), answer.clone()); 2],
        vec![(key.clone(), answer.clone()), ("zz".into(), answer.clone())],
        vec![(key.clone(), STANDARD.encode(Value::Bool(false).to_bytes()))],
        vec![(key.clone(), STANDARD.encode([255]))],
    ] {
        answers.calls = calls;
        fs::write(
            &path,
            serde_json::to_vec(&(answers.checksum(), &answers)).unwrap(),
        )
        .unwrap();
        assert!(replay().is_err());
    }
    answers.calls = vec![(key, STANDARD.encode(Value::str("B").to_bytes()))];
    fs::write(&path, serde_json::to_vec(&(hash, answers)).unwrap()).unwrap();
    assert!(replay().is_err());
    for text in [
        source.replace("  view:", "  action reload:\n    refresh word\n  view:"),
        source.replace("label(\"a\")", "label(viewport.width.toString())"),
    ] {
        let dynamic = contract::compile(&text).unwrap();
        assert!(Entry::new(&dynamic).is_err())
    }
}
