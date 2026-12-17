//! Resolve a live module without invoking Cargo or evaluating project code.
use super::*;
use syn::{punctuated::Punctuated, Item, Token};

#[derive(PartialEq, Eq)]
pub(super) struct Selection {
    pub sdk: PathBuf,
    pub data: PathBuf,
    pub package: String,
    pub constructor: String,
    pub drawing: bool,
}

fn path(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = root.join(name);
    let real = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if real != path {
        return Err(format!("use a local module file for {name}"));
    }
    Ok(real)
}

fn manifest(root: &Path) -> Result<toml::Table, String> {
    let file = path(root, "Cargo.toml")?;
    let cargo = fs::read_to_string(&file)
        .map_err(|e| e.to_string())?
        .parse::<toml::Table>()
        .map_err(|e| e.to_string())?;
    if !cargo
        .keys()
        .all(|k| matches!(k.as_str(), "package" | "lib" | "dependencies" | "lints"))
        || cargo.get("package").is_none_or(|p| {
            p.get("build").is_some() || p.get("name").and_then(|v| v.as_str()).is_none()
        })
        || root.join("build.rs").exists()
        || cargo.get("lib").is_some_and(|v| {
            v.get("path").is_some()
                || v.get("proc-macro").is_some()
                || v.get("name").is_some_and(|n| {
                    n.as_str()
                        != Some(&cargo["package"]["name"].as_str().unwrap().replace('-', "_"))
                })
        })
    {
        return Err(format!(
            "expected one local library with a default entry at {}",
            file.display()
        ));
    }
    path(root, "src/lib.rs")?;
    Ok(cargo)
}

fn dependency<'a>(cargo: &'a toml::Table, name: &str) -> Result<&'a str, String> {
    cargo
        .get("dependencies")
        .and_then(|v| v.get(name))
        .and_then(|v| v.as_table())
        .filter(|d| d.len() == 1)
        .and_then(|d| d.get("path"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("declare {name} as a direct path dependency"))
}

fn constructor(text: &str, package: &str) -> Result<(String, bool), String> {
    let file = syn::parse_file(text).map_err(|e| e.to_string())?;
    let err = "expected one unconditional exact_logic_abi::export! of the data constructor";
    if file.shebang.is_some() || !file.attrs.iter().all(|a| a.path().is_ident("doc")) {
        return Err(err.into());
    }
    let mut query = None;
    let mut drawing = None;
    for item in file.items {
        let Item::Macro(m) = item else {
            return Err(err.into());
        };
        let mac = m.mac;
        if !m.attrs.is_empty()
            || m.ident.is_some()
            || mac.path.segments.len() != 2
            || mac.path.segments[0].ident != "exact_logic_abi"
        {
            return Err(err.into());
        }
        let args = mac
            .parse_body_with(Punctuated::<syn::Path, Token![,]>::parse_terminated)
            .map_err(|_| err)?;
        let ty = args
            .first()
            .filter(|ty| {
                ty.leading_colon.is_none()
                    && ty.segments.len() == 2
                    && ty.segments[0].ident == package.replace('-', "_")
                    && ty.segments.iter().all(|s| s.arguments.is_none())
            })
            .ok_or(err)?;
        let unit = ty.segments[1].ident.to_string();
        if !unit.is_ascii() || unit.starts_with("r#") {
            return Err(err.into());
        }
        match mac.path.segments[1].ident.to_string().as_str() {
            "export" if args.len() == 2 && args[1] == *ty && query.is_none() => query = Some(unit),
            "export_draw" if args.len() == 1 && drawing.is_none() => drawing = Some(unit),
            _ => return Err(err.into()),
        }
    }
    query
        .filter(|q| drawing.as_ref().is_none_or(|d| d == q))
        .map(|unit| (unit, drawing.is_some()))
        .ok_or(err.into())
}

pub(super) fn selection(root: &Path, name: &str) -> Result<Selection, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    if root.join("rust").exists() {
        return Err("choose either a live Rust module or a snapshot".into());
    }
    let logic = path(&root, "logic")?;
    let data = path(&root, "data")?;
    let entry = manifest(&logic)?;
    let library = manifest(&data)?;
    let package = library["package"]["name"].as_str().unwrap().to_owned();
    if entry["package"]["name"].as_str() != Some(name)
        || entry
            .get("dependencies")
            .and_then(|v| v.as_table())
            .map(|d| d.len())
            != Some(2)
        || entry
            .get("lib")
            .and_then(|v| v.get("crate-type"))
            .and_then(|v| v.as_array())
            .is_none_or(|t| t.len() != 1 || t[0].as_str() != Some("cdylib"))
        || dependency(&entry, &package)? != "../data"
        || library
            .get("dependencies")
            .and_then(|v| v.as_table())
            .map(|d| d.len())
            != Some(1)
    {
        return Err("live Rust module must export its sibling data crate".into());
    }
    let abi = dependency(&entry, "exact-logic-abi")?.strip_suffix("logic/abi");
    let seam = dependency(&library, "exact-data-seam")?.strip_suffix("data/seam");
    // The manifests live in sibling directories. A relative SDK path
    // must leave both of them before the same spelling means one SDK.
    let prefix = abi
        .filter(|p| Some(*p) == seam && p.ends_with('/'))
        .filter(|p| Path::new(p).is_absolute() || p.starts_with("../"))
        .ok_or("declare logic/abi and data/seam from one Rust SDK")?;
    let sdk = logic.join(prefix);
    let text = fs::read_to_string(logic.join("src/lib.rs")).map_err(|e| e.to_string())?;
    let (constructor, drawing) = constructor(&text, &package)?;
    Ok(Selection {
        sdk,
        data,
        package,
        constructor,
        drawing,
    })
}

pub(super) fn build(root: &Path, app: &api::App) -> Result<Option<PathBuf>, String> {
    let Some(receipt) = api::live::receipt(app) else {
        return Ok(None);
    };
    let input = selection(root, &receipt.package)?;
    let cache = input.data.parent().unwrap().join(".exact/linux-queries");
    let exe = exact_engine_carrier::built_queries(
        &input.data,
        &input.package,
        &input.constructor,
        &input.sdk,
        &cache,
    )?;
    Ok(Some(exe))
}
