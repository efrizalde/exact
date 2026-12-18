//! Closed runtime canonical state hashing, exact-equality deduplication, and
//! static/`thread_local!` closure verification (LLP 1196 D1a).
use exact_core_engine::CanonicalCore;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

/// Bit-exact canonical state at a quiescent turn boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalState {
    pub digest: [u8; 32],
    pub bytes: Vec<u8>,
    pub opaque: Vec<&'static str>,
    pub boundary_violations: Vec<&'static str>,
    pub work_items: usize,
    pub work_bytes: usize,
}

impl CanonicalState {
    /// Build a [`CanonicalState`] from an engine's [`CanonicalCore`] plus optional
    /// external stateful-provider state bytes.
    pub fn from_core(
        core: CanonicalCore,
        provider_key: Option<&[u8]>,
        force_hash_collision: bool,
    ) -> Self {
        let mut bytes = core.bytes;
        match provider_key {
            None => bytes.push(0),
            Some(pk) => {
                bytes.push(1);
                bytes.extend_from_slice(&(pk.len() as u64).to_le_bytes());
                bytes.extend_from_slice(pk);
            }
        }
        let digest = if force_hash_collision {
            [0u8; 32]
        } else {
            let hash = Sha256::digest(&bytes);
            let mut out = [0u8; 32];
            out.copy_from_slice(&hash);
            out
        };
        let work_bytes = bytes.len();
        Self {
            digest,
            bytes,
            opaque: core.opaque,
            boundary_violations: core.boundary_violations,
            work_items: core.work_items,
            work_bytes,
        }
    }
}

/// Hash-indexed set of canonical states that confirms every bucket match by exact byte equality.
#[derive(Default)]
pub struct ExactStateIndex {
    buckets: BTreeMap<[u8; 32], Vec<(usize, CanonicalState)>>,
    merges: u64,
    collisions: u64,
}

impl ExactStateIndex {
    /// Returns `Some(existing_index)` iff an identical canonical byte sequence was already seen;
    /// otherwise inserts `(index, state)` and returns `None`.
    pub fn lookup_or_insert(&mut self, state: CanonicalState, index: usize) -> Option<usize> {
        let bucket = self.buckets.entry(state.digest).or_default();
        for (existing_idx, existing) in bucket.iter() {
            if existing.bytes == state.bytes {
                self.merges += 1;
                return Some(*existing_idx);
            }
            self.collisions += 1;
        }
        bucket.push((index, state));
        None
    }

    pub fn merges(&self) -> u64 {
        self.merges
    }

    pub fn collisions(&self) -> u64 {
        self.collisions
    }
}

/// Classification of every non-test `static` and `thread_local!` item in the 5-crate runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticClass {
    /// Transition-invariant configuration, lazy immutable style constants, or `OnceLock` links.
    Fixed,
    /// Cross-session monotonic counter normalized by canonical projection.
    CrossSessionCounter,
    /// Process-global content-addressed intern table whose occupancy/content is projected.
    InternTable,
    /// Scoped evaluation scratch, warning latch, or development diagnostic/work counter.
    Diagnostic,
}

/// Closed inventory of every non-test `static` and `thread_local!` item across
/// the Core runtime crates, `scene/src`, and `kernel/style/src`.
pub const CLOSED_STATICS: &[(&str, &str, StaticClass)] = &[
    // engine/core-*
    ("engine/core-engine/src/routing.rs", "LAST_ROUTER_REFUSAL", StaticClass::Diagnostic),
    ("engine/core-link/src/development.rs", "ACCOUNT_SOURCES", StaticClass::Fixed),
    ("engine/core-link/src/math.rs", "SEGMENTS_LINKED", StaticClass::Fixed),
    ("engine/core-link/src/math.rs", "TABLE", StaticClass::InternTable),
    ("engine/core-link/src/theme_batch.rs", "ACTIVE", StaticClass::Diagnostic),
    // plan/kernel-helpers
    ("plan/kernel-helpers/src/bridge.rs", "EDITS", StaticClass::Diagnostic),
    ("plan/kernel-helpers/src/bridge.rs", "THEME_TABLE", StaticClass::Diagnostic),
    ("plan/kernel-helpers/src/bridge.rs", "TUPLE", StaticClass::Diagnostic),
    // kernel/style/src
    ("kernel/style/src/corner.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/gradient.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/backdrop.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/calc/mod.rs", "TABLE", StaticClass::InternTable),
    ("kernel/style/src/style/effects.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/env.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/env.rs", "STRICT", StaticClass::Fixed),
    ("kernel/style/src/style/env.rs", "WARNED", StaticClass::Diagnostic),
    ("kernel/style/src/style/grid.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/metrics.rs", "COLUMN", StaticClass::Diagnostic),
    ("kernel/style/src/style/profiled.rs", "DECLARED", StaticClass::Diagnostic),
    ("kernel/style/src/style/profiled.rs", "PROFILED", StaticClass::InternTable),
    ("kernel/style/src/style/roles.rs", "AUTHORED", StaticClass::Diagnostic),
    ("kernel/style/src/style/roles.rs", "GENERATION", StaticClass::CrossSessionCounter),
    ("kernel/style/src/style/roles.rs", "ID", StaticClass::Fixed),
    ("kernel/style/src/style/roles.rs", "LIVE_PROPERTIES", StaticClass::Diagnostic),
    ("kernel/style/src/style/roles.rs", "NEUTRAL", StaticClass::Fixed),
    ("kernel/style/src/style/roles.rs", "PLATFORM", StaticClass::InternTable),
    ("kernel/style/src/style/roles.rs", "REPORTED", StaticClass::Fixed),
    ("kernel/style/src/style/roles/session.rs", "BOUND", StaticClass::Diagnostic),
    ("kernel/style/src/style/roles/session.rs", "HELD", StaticClass::Diagnostic),
    ("kernel/style/src/style/roles/session.rs", "INSTALLED", StaticClass::Diagnostic),
    ("kernel/style/src/style/roles/session.rs", "ROLES_MADE", StaticClass::CrossSessionCounter),
    ("kernel/style/src/style/roles/session.rs", "SEEN", StaticClass::Diagnostic),
    ("kernel/style/src/style/shadow.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/space.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/stroke.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/symbols.rs", "LINKED", StaticClass::Fixed),
    ("kernel/style/src/style/theme.rs", "ENTRIES", StaticClass::Diagnostic),
    ("kernel/style/src/style/theme.rs", "INSIDE", StaticClass::Diagnostic),
    ("kernel/style/src/style/theme.rs", "NAMED", StaticClass::Diagnostic),
    ("kernel/style/src/style/theme.rs", "RECORD", StaticClass::Diagnostic),
    ("kernel/style/src/style/wide.rs", "AVAILABLE", StaticClass::Fixed),
    ("kernel/style/src/style/wide/marks.rs", "COLOURED", StaticClass::Fixed),
    ("kernel/style/src/style/wide/reclaim.rs", "SEEN", StaticClass::Diagnostic),
    ("kernel/style/src/style/wide/reclaim.rs", "TABLE", StaticClass::InternTable),
    ("kernel/style/src/style/wide/reclaim.rs", "THREAD", StaticClass::Diagnostic),
    ("kernel/style/src/style_tree.rs", "HEADER_START", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "TAB_BAR_START", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "SEGMENTED_START", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "TEXT_STYLE_STARTS", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "NEUTRAL_CONTROL_STARTS", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "WEB_CONTROL_START", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "WEB_BUTTON_START", StaticClass::Fixed),
    ("kernel/style/src/style_tree.rs", "WEB_PROJECTED_BUTTON_START", StaticClass::Fixed),
    ("kernel/style/src/timeline.rs", "LINKED", StaticClass::Fixed),
];

/// Extract non-test `static IDENT:` declarations from a Rust source string.
pub fn scan_rust_statics_in_source(rel_path: &str, source: &str) -> Vec<(String, usize, String)> {
    let mut found = Vec::new();
    let mut pending_cfg_test = false;
    let mut skip_depth: Option<i32> = None;
    let mut brace_depth: i32 = 0;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = strip_line_comment(raw_line).trim();

        if let Some(target_depth) = skip_depth {
            brace_depth += count_braces(line);
            if brace_depth <= target_depth {
                skip_depth = None;
            }
            continue;
        }

        if line.starts_with("#[cfg(test)]") {
            pending_cfg_test = true;
            brace_depth += count_braces(line);
            continue;
        }
        if pending_cfg_test {
            if line.starts_with('#') || line.is_empty() {
                brace_depth += count_braces(line);
                continue;
            }
            let delta = count_braces(line);
            if delta > 0 {
                skip_depth = Some(brace_depth);
                brace_depth += delta;
                pending_cfg_test = false;
                continue;
            }
            if line.ends_with(';') {
                pending_cfg_test = false;
                continue;
            }
            pending_cfg_test = false;
        }

        if let Some(name) = parse_static_decl(line) {
            found.push((rel_path.to_string(), line_no, name));
        }
        brace_depth += count_braces(line);
    }
    found
}

/// Verify that every non-test `static` and `thread_local!` item in the runtime crates
/// is present in [`CLOSED_STATICS`]. Returns `Err(unlisted)` if any item is missing.
pub fn verify_closed_statics_inventory(repo_root: &Path) -> Result<usize, Vec<String>> {
    const ROOTS: [&str; 11] = [
        "engine/core/src",
        "engine/core-eval/src",
        "engine/core-data/src",
        "engine/core-plan/src",
        "engine/core-layout/src",
        "engine/core-route/src",
        "engine/core-regions/src",
        "engine/core-engine/src",
        "engine/core-link/src",
        "scene/src",
        "kernel/style/src",
    ];
    let mut files = Vec::new();
    for rel in ROOTS {
        collect_rs_files(&repo_root.join(rel), repo_root, &mut files);
    }
    files.sort();
    let mut total = 0usize;
    let mut unlisted = Vec::new();
    for (rel, full) in files {
        let file_name = full.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if file_name == "tests.rs" || file_name.ends_with("_tests.rs") || rel.contains("_tests/") {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&full) else {
            unlisted.push(format!("unreadable file: {rel}"));
            continue;
        };
        for (path, line, name) in scan_rust_statics_in_source(&rel, &src) {
            total += 1;
            if !CLOSED_STATICS.iter().any(|(p, n, _)| *p == path && *n == name) {
                unlisted.push(format!("{path}:{line}: unlisted static `{name}`"));
            }
        }
    }
    if unlisted.is_empty() {
        Ok(total)
    } else {
        Err(unlisted)
    }
}

fn collect_rs_files(dir: &Path, root: &Path, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, root, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some("rs") {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            out.push((rel, path));
        }
    }
}

fn strip_line_comment(line: &str) -> &str {
    match line.find("//") {
        Some(pos) => &line[..pos],
        None => line,
    }
}

fn count_braces(line: &str) -> i32 {
    let mut delta = 0i32;
    let mut in_str = false;
    let mut escape = false;
    for ch in line.chars() {
        if in_str {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn parse_static_decl(line: &str) -> Option<String> {
    let mut rest = line;
    for prefix in ["pub(crate) ", "pub(super) ", "pub(self) ", "pub "] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after.trim_start();
            break;
        }
    }
    let after_static = rest.strip_prefix("static ")?.trim_start();
    let after_mut = after_static.strip_prefix("mut ").unwrap_or(after_static).trim_start();
    let colon = after_mut.find(':')?;
    let name = after_mut[..colon].trim();
    if name.is_empty()
        || !name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        || !name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
    {
        return None;
    }
    Some(name.to_string())
}
