//! Trusted browser sources use the same staged inputs for TypeScript and esbuild.
use crate::{
    bundle_error, check, snapshot, BuildError, BuildMode, BuildRequest, Tools,
    TARGET_ECMASCRIPT_EDITION,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn checked_snapshot(
    tools: &Tools,
    req: &BuildRequest<'_>,
    probes: Option<&mut BTreeSet<PathBuf>>,
) -> Result<snapshot::Snapshot, BuildError> {
    let mut snapshot = snapshot::stage(req.app_dir, req.entry_file, req.dep_root, None, probes)?;
    snapshot.work.allow_ts_extensions = true;
    let stage = snapshot.path().canonicalize()?;
    let source = fs::read_to_string(snapshot::input(&stage, req.entry_file)?)?;
    fs::write(stage.join("app.contract.d.ts"), req.contract_dts)?;
    check::types(
        tools.checker(),
        &stage,
        req,
        &source,
        &|c| c.output(),
        None,
        &snapshot.work,
    )?;
    Ok(snapshot)
}

/// Bundle the source methods the web host calls, with a separate chunk for lazy imports.
pub fn bundle_app_sources(
    app: &Path,
    manifest: &Value,
    contract_dts: &str,
    expected_sources: &[String],
    pick_files: bool,
    save_file: bool,
    mut observe: impl FnMut(&Path),
) -> Result<BTreeMap<String, Vec<u8>>, BuildError> {
    let tools = Tools::resolve()?;
    let keys = public_keys(manifest)?;
    let mut types = contract_dts.to_owned();
    types.push_str("\ndeclare global { interface ImportMeta { readonly env: {\n");
    for key in &keys {
        types.push_str(&format!("readonly {key}?: string;\n"));
    }
    types.push_str("} } }\n");
    let req = BuildRequest {
        app_dir: app,
        entry_file: "app.ts",
        contract_dts: &types,
        expected_sources,
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let mut probes = BTreeSet::new();
    let staged = checked_snapshot(&tools, &req, Some(&mut probes));
    if !keys.is_empty() {
        probes.extend([".env.local", ".env"].map(|name| app.join(name)));
    }
    for path in probes {
        observe(&path);
    }
    let snapshot = staged?;
    let stage = snapshot.path().canonicalize()?;
    if crate::local::enabled(&stage) {
        return Err(bundle_error(
            "Use the plain app.ts path for local package calls",
        ));
    }
    let reads = &snapshot.work.env_reads;
    if reads.contains("") {
        return Err(bundle_error(
            "Read each public setting as import.meta.env.NAME",
        ));
    }
    if let Some(key) = reads.difference(&keys).next() {
        return Err(bundle_error(format!("Declare {key} in app.json env")));
    }
    if let Some(key) = keys.difference(reads).next() {
        return Err(bundle_error(format!(
            "Remove unused {key} from app.json env"
        )));
    }

    // An entry point retains all its exports. Re-export just the selected methods.
    let exports = expected_sources
        .iter()
        .map(String::as_str)
        .chain(pick_files.then_some("pickFiles"))
        .chain(save_file.then_some("saveFile"))
        .map(|key| serde_json::json!(key).to_string())
        .collect::<Vec<_>>()
        .join(",");
    fs::write(
        stage.join("__exact_entry.mjs"),
        format!("export {{ {exports} }} from './app.ts'"),
    )?;
    let out = Command::new(tools.bundler())
        .current_dir(&stage)
        .args([
            "./__exact_entry.mjs",
            "--bundle",
            "--splitting",
            "--format=esm",
            "--minify",
            "--platform=browser",
            "--tsconfig-raw={}",
            "--entry-names=index",
            "--chunk-names=chunk-[hash]",
            "--out-extension:.js=.mjs",
            "--log-level=error",
            "--metafile=meta.json",
            "--outdir=__exact_web",
        ])
        .args(public_env(app, keys)?)
        .arg(format!("--target={TARGET_ECMASCRIPT_EDITION}"))
        .env_remove("NODE_PATH")
        .output()?;
    if !out.status.success() {
        return Err(bundle_error(String::from_utf8_lossy(&out.stderr).trim()));
    }
    let meta = crate::checked_metafile(&stage)?;
    let mut files = BTreeMap::new();
    for path in meta.outputs.keys() {
        let name = path
            .strip_prefix("__exact_web/")
            .filter(|s| s.ends_with(".mjs"))
            .ok_or_else(|| bundle_error(format!("Unexpected web output {path}")))?;
        files.insert(name.to_owned(), fs::read(snapshot::input(&stage, path)?)?);
    }
    Ok(files)
}

fn public_keys(manifest: &Value) -> Result<BTreeSet<String>, BuildError> {
    let Some(env) = manifest.get("env") else {
        return Ok(BTreeSet::new());
    };
    let entries = env
        .as_array()
        .ok_or_else(|| bundle_error("List public settings in app.json env"))?;
    let mut keys = BTreeSet::new();
    for entry in entries {
        let name = entry
            .as_str()
            .or_else(|| entry["name"].as_str())
            .ok_or_else(|| bundle_error("Give each app.json env entry a name"))?;
        if !name.starts_with(|c: char| c.is_ascii_uppercase())
            || !name
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            || (entry["launch"] == true && name.starts_with("EXACT_"))
            || !keys.insert(name.to_owned())
        {
            return Err(bundle_error(format!(
                "Invalid or duplicate app.json env name {name:?}"
            )));
        }
    }
    Ok(keys)
}

fn public_env(app: &Path, keys: BTreeSet<String>) -> Result<Vec<String>, BuildError> {
    let mut values = BTreeMap::new();
    for key in &keys {
        if let Ok(value) = std::env::var(key) {
            values.insert(key.as_str(), value);
        }
    }
    for name in [".env.local", ".env"] {
        if values.len() == keys.len() {
            break;
        }
        let path = app.join(name);
        if !path.try_exists()? {
            continue;
        }
        let path = path.canonicalize()?;
        if !path.starts_with(app) || !path.is_file() {
            return Err(bundle_error(format!(
                "Keep {name} inside the app directory"
            )));
        }
        for line in fs::read_to_string(path)?.lines() {
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            if let Some(key) = keys.get(name.trim()) {
                values
                    .entry(key)
                    .or_insert_with(|| value.trim().trim_matches(['"', '\'']).to_owned());
            }
        }
    }
    Ok(keys
        .iter()
        .map(|key| {
            let literal = values
                .get(key.as_str())
                .map_or_else(|| "undefined".into(), |v| serde_json::json!(v).to_string());
            format!("--define:import.meta.env.{key}={literal}")
        })
        .collect())
}
