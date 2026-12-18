//! The gate, revision checks and merge queue (LLP 1172.025 B1 to B5).
pub mod checks;
mod gate;
pub mod hourly;
pub use hourly::defects;
mod lease;
mod lock;
pub mod lockfiles;
pub mod measure;
pub mod owners;
pub mod pieces;
mod process;
pub use process::reap_child_groups;
pub mod queue;
mod receipt;
mod tree;
pub mod units;
mod work;

use exact_piece_table::under;
pub use gate::{
    gate, gate_report, AppendLine, Finding, GateOptions, GateReport, Pass, Verdict, BUILD_FILES,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Component, Path};

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| {
            format!("{}: {e}; remove the corrupt cache entry and retry", path.display())
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut file, value).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

const TABLE_SCHEMA: &str = "table-schema:";

const TABLE_EXTENSION: &str =
    "If this field is a deliberate extension of the table, land the parser first, then the tables that use it.";

fn table_error(file: &str, error: toml::de::Error) -> String {
    let extension = ["unknown field ", "unknown variant "]
        .iter()
        .any(|prefix| error.message().starts_with(prefix));
    let diagnostic = format!("{TABLE_SCHEMA} {file}: {error}");
    if extension {
        format!("{}\n{TABLE_EXTENSION}", diagnostic.trim_end())
    } else {
        diagnostic
    }
}

fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty() || Path::new(path).components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(format!("path {path:?} must be a nonempty repository-relative path"));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_environment;

#[cfg(test)]
mod tests;
