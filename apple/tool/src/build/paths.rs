use super::*;

pub fn catalogue_archive(simulator: bool, directory: &str, piece: &str) -> Result<PathBuf> {
    Ok(catalogue::read(simulator)?
        .join(directory)
        .join(catalogue::target(simulator))
        .join("release")
        .join(format!("libexact_apple_{piece}.a")))
}

/// Preserve readable locations without embedding checkout or generated-directory names.
pub(super) fn source_paths(args: &mut Vec<String>, out: &Path, sdk: &str) {
    for (from, to) in [
        (root().display().to_string(), "exact3"),
        (out.display().to_string(), "exact3/generated/apple"),
        (sdk.to_string(), "sdk"),
    ] {
        for flag in ["-file-prefix-map", "-debug-prefix-map"] {
            args.extend([flag.into(), format!("{from}={to}")]);
        }
    }
    args.extend(strings(&["-file-compilation-dir", "exact3"]));
}

pub(super) fn link_paths(args: &mut Vec<String>) {
    args.extend(strings(&["-Xlinker", "-oso_prefix", "-Xlinker"]));
    args.push(format!("{}/", root().display()));
}

/// Runtime availability alone cannot hide UIKit declarations from an older SDK.
pub fn fold_sdk_source(sdk: &str) -> Result<PathBuf> {
    #[derive(serde::Deserialize)]
    struct Settings<'a> {
        #[serde(rename = "Version")]
        version: &'a str,
    }

    let path = Path::new(sdk).join("SDKSettings.json");
    let invalid =
        |e: &dyn std::fmt::Display| Failure::Environment(format!("{}: {e}", path.display()));
    let bytes = fs::read(&path).map_err(|e| invalid(&e))?;
    let settings: Settings = serde_json::from_slice(&bytes).map_err(|e| invalid(&e))?;
    let mut parts = settings.version.split('.');
    let number = |part: &str| part.parse::<u32>().map_err(|e| invalid(&e));
    let major = number(parts.next().unwrap_or_default())?;
    let minor = number(parts.next().unwrap_or("0"))?;
    let source = if (major, minor) >= (27, 1) {
        "FoldHinge.swift"
    } else {
        "FoldContinuous.swift"
    };
    Ok(root().join("apple/swift").join(source))
}

/// The list fixture's answers for its in-process check: each page and the search, from the
/// app's own data, answered at once.
pub(super) fn list_fixtures(app_dir: &Path) -> Result<String> {
    let row = |prefix: &str, file: &str| -> Result<serde_json::Value> {
        let body =
            fs::read_to_string(app_dir.join("data").join(file)).map_err(|e| e.to_string())?;
        Ok(serde_json::json!({"prefix": prefix, "method": "GET", "body": body}))
    };
    let mut rows = (1..=4)
        .map(|n| {
            row(
                &format!("https://list.example/rows/{n}"),
                &format!("page-{n}.json"),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    rows.push(row("https://list.example/search/", "search.json")?);
    Ok(serde_json::Value::Array(rows).to_string())
}

#[doc(hidden)]
pub fn build_scroll_only_automation_seed(app: &str, source: &Path) -> Result<Product> {
    app_product_at(
        Options::release(true),
        (app, source),
        true,
        false,
        None,
        BuildAction::LinkScrollOnlyAutomationSeed,
        None,
    )
}
