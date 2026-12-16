//! Resolve app source ownership before compiling a desktop TypeScript module.
use super::*;

/// Include transitive imports and probes for package resolution in development.
pub fn watch_inputs(dir: &Path) -> BTreeSet<PathBuf> {
    if !dir.join("app.ts").is_file() {
        return BTreeSet::new();
    }
    watch_hoisted_inputs(dir, "app.ts")
}

/// Remove each native source once. An omitted or repeated owner would
/// leave the host and the generated declarations with different routes.
pub fn partition(mut sources: Vec<String>, native: &[String]) -> Result<Vec<String>, String> {
    for name in native {
        let Some(index) = sources.iter().position(|s| s == name) else {
            return Err(format!("contains an unknown or repeated source: {name}"));
        };
        sources.remove(index);
    }
    if !native.is_empty() && sources.is_empty() {
        return Err(
            "must leave at least one source for app.ts. Omit the list for a store-only app.".into(),
        );
    }
    Ok(sources)
}

pub fn compile(
    dir: &Path,
    declarations: &str,
    sources: &[String],
    release: bool,
) -> Result<Vec<u8>, String> {
    let mode = if release {
        BuildMode::Release
    } else {
        BuildMode::Development {
            skip_typecheck: false,
        }
    };
    let app = dir.canonicalize().map_err(|e| e.to_string())?;
    let request = BuildRequest {
        app_dir: &app,
        entry_file: "app.ts",
        contract_dts: declarations,
        expected_sources: sources,
        dep_root: None,
        grants: Default::default(),
        mode,
    };
    build_with_hoisted_packages(&request)
        .and_then(|built| compile_to_ibc(&built))
        .map_err(|e| format!("app.ts [{}]: {e}", e.code()))
}
