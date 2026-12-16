//! Release admission parity audits for Apple embedded worlds (LLP 1225.002 D1-D3).
//!
//! Hostlessly testable on Linux and macOS:
//! - Mechanical export extraction from `apple/world/include/exact_world.h` (`P15`).
//! - Pre-isolation demangled & mangled symbol audit refusing `naga` and development hooks
//!   while permitting only the five `LLP 1183.012 V12` delivery refusal guards.
//! - Object byte scanning for raw WGSL and development command markers outside verified
//!   embedded `.shaders` slices.
//! - Generalized renderer policy resolution, build-owned `.shaders` filenames, and
//!   `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` merging (`'\u{1f}'`).

use crate::Result;
use std::collections::BTreeSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Delivery-mode refusal guards in `exact_game_core::development` (LLP 1183.012 V12)
/// intentionally retained in release worlds to reject `exact.dev/` commands.
const V12_DELIVERY_GUARDS_DEMANGLED: [&str; 5] = [
    "exact_game_core::development::topic_reserved",
    "exact_game_core::development::reserved",
    "exact_game_core::development::capsule_input",
    "exact_game_core::development::delivery",
    "exact_game_core::development::recording",
];

const V12_DELIVERY_GUARDS_MANGLED: [&str; 5] = [
    "15exact_game_core11development14topic_reserved",
    "15exact_game_core11development8reserved",
    "15exact_game_core11development13capsule_input",
    "15exact_game_core11development8delivery",
    "15exact_game_core11development9recording",
];

const FORBIDDEN_SYMBOL_PATTERNS: [&str; 9] = [
    "naga::",
    "4naga",
    "libnaga",
    "::development::",
    "_development::",
    "11development",
    "agent_driver",
    "dev_driver",
    "exact_session::test_driver",
];

const FORBIDDEN_WGSL_MARKERS: [&[u8]; 16] = [
    b"@vertex",
    b"@fragment",
    b"@compute",
    b"@workgroup_size",
    b"fn vs_main",
    b"fn fs_main",
    b"@group(",
    b"@binding(",
    b"var<uniform>",
    b"var<storage",
    b"fn exact_cloud_transmittance",
    b"fn fx_translucency",
    b"fn exact_road_elevation",
    b"fn particle_picture",
    b"fn sdf_box",
    b"lit_payloads[",
];

/// Explicit shader-baking policy declared by or resolved from a world crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorldRendererPolicy {
    /// World renders GPU shaders and MUST bake + verify a Metal shader bundle via `bake_shaders`.
    Baked,
    /// World renders no GPU shaders (e.g. pure HUD/simulation world) and embeds no shader bundle.
    None,
}

/// Maps a supported Apple Rust target triple to `exact-game-bake`'s target name,
/// failing closed on any unsupported target triple (LLP 1225.002 D1).
pub(super) fn bake_target_name(target: &str) -> Result<&'static str> {
    match target {
        "aarch64-apple-ios-sim" => Ok("ios-sim"),
        "aarch64-apple-ios" => Ok("ios"),
        "aarch64-apple-darwin" => Ok("macos"),
        other => Err(format!(
            "unsupported Apple target triple for world baking: {other:?}; supported: aarch64-apple-ios-sim, aarch64-apple-ios, aarch64-apple-darwin"
        )
        .into()),
    }
}

/// Build-owned shader bundle filename strictly decoupled from raw surface strings
/// so hostile labels like `../evil` can never escape the crate directory (LLP 1225.002 D1).
pub(super) fn shader_bundle_filename(index: usize) -> String {
    format!("world-{index}.shaders")
}

/// Build-owned asset bundle filename decoupled from raw surface strings (LLP 1226.001 D3).
pub(super) fn asset_bundle_filename(index: usize) -> String {
    format!("world-{index}.assets")
}

/// Resolves whether a world package opts into build-owned multi-family asset
/// packaging (`[package.metadata.exact.world] assets = true`, LLP 1226.001 D3).
/// Worlds without it add zero asset bytes.
pub(super) fn world_requires_assets(crate_dir: &Path, package: &str) -> Result<bool> {
    let manifest_path = crate_dir.join("Cargo.toml");
    let text = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "cannot read world manifest {} for {package}: {e}",
            manifest_path.display()
        )
    })?;
    let doc: toml::Value = toml::from_str(&text).map_err(|e| {
        format!(
            "cannot parse world manifest {} for {package}: {e}",
            manifest_path.display()
        )
    })?;
    let flag = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("exact"))
        .and_then(|e| e.get("world"))
        .and_then(|w| w.get("assets"));
    match flag {
        None => Ok(false),
        Some(toml::Value::Boolean(b)) => Ok(*b),
        Some(other) => Err(format!(
            "world {package} has invalid [package.metadata.exact.world].assets = {other}; expected boolean"
        )
        .into()),
    }
}

/// Validates minimal `EXASBND1` asset bundle framing before `include_bytes!`.
pub(super) fn verify_asset_bundle_magic(bytes: &[u8], package: &str, path: &Path) -> Result<()> {
    if bytes.len() < 13 || !bytes.starts_with(b"EXASBND1") || bytes[8] == 0 {
        return Err(format!(
            "pre-embed asset bundle verification failed for {package} at {} (expected EXASBND1)",
            path.display()
        )
        .into());
    }
    Ok(())
}

/// Merges parent `CARGO_ENCODED_RUSTFLAGS` or plain `RUSTFLAGS` with `extra` flags
/// using Cargo's required `'\u{1f}'` unit separator (LLP 1225.002 D1).
pub(super) fn merged_encoded_rustflags(
    encoded_env: Option<&str>,
    rustflags_env: Option<&str>,
    extra: &[&str],
) -> String {
    const SEP: char = '\u{1f}';
    let mut parts: Vec<&str> = Vec::new();
    if let Some(encoded) = encoded_env.filter(|s| !s.is_empty()) {
        parts.extend(encoded.split(SEP).filter(|s| !s.is_empty()));
    } else if let Some(plain) = rustflags_env.filter(|s| !s.trim().is_empty()) {
        parts.extend(plain.split_ascii_whitespace());
    }
    parts.extend(extra.iter().copied().filter(|s| !s.is_empty()));
    parts.join(&SEP.to_string())
}

/// Resolves whether a world package requires two-phase Metal shader baking (`Baked`)
/// or renders no GPU shaders (`None`), refusing any rendered crate lacking a
/// `bake_shaders` example (LLP 1225.002 D1).
pub(super) fn resolve_renderer_policy(
    crate_dir: &Path,
    package: &str,
) -> Result<WorldRendererPolicy> {
    let manifest_path = crate_dir.join("Cargo.toml");
    let text = fs::read_to_string(&manifest_path).map_err(|e| {
        format!(
            "cannot read world manifest {} for {package}: {e}",
            manifest_path.display()
        )
    })?;
    let doc: toml::Value = toml::from_str(&text).map_err(|e| {
        format!(
            "cannot parse world manifest {} for {package}: {e}",
            manifest_path.display()
        )
    })?;

    let has_bake_example = crate_dir.join("examples/bake_shaders.rs").is_file()
        || doc
            .get("example")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .any(|ex| ex.get("name").and_then(|n| n.as_str()) == Some("bake_shaders"));

    let links_renderer = doc
        .get("dependencies")
        .and_then(|d| d.as_table())
        .is_some_and(|deps| {
            deps.contains_key("exact-game-render-core") || deps.contains_key("exact-game-hosted")
        });

    let explicit = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("exact"))
        .and_then(|e| e.get("world"))
        .and_then(|w| w.get("renderer"))
        .and_then(|r| r.as_str());

    match explicit {
        Some("baked") => {
            if !has_bake_example {
                return Err(format!(
                    "world {package} declares renderer = \"baked\" but has no examples/bake_shaders.rs; fix: add a bake_shaders example using exact-game-bake"
                )
                .into());
            }
            Ok(WorldRendererPolicy::Baked)
        }
        Some("none") => {
            if links_renderer {
                return Err(format!(
                    "world {package} declares renderer = \"none\" but links exact-game-render-core/exact-game-hosted; fix: declare renderer = \"baked\" and provide bake_shaders"
                )
                .into());
            }
            Ok(WorldRendererPolicy::None)
        }
        Some(other) => Err(format!(
            "world {package} has unknown [package.metadata.exact.world].renderer = {other:?}; expected \"baked\" or \"none\""
        )
        .into()),
        None => {
            if has_bake_example {
                Ok(WorldRendererPolicy::Baked)
            } else if links_renderer {
                Err(format!(
                    "world {package} links rendered graphics crates without a shader bake specification; fix: add [package.metadata.exact.world] renderer = \"baked\" and examples/bake_shaders.rs"
                )
                .into())
            } else {
                Ok(WorldRendererPolicy::None)
            }
        }
    }
}

/// Strips C `/* ... */` and `// ...` comments so mechanical header parsing reads
/// only live C declarations.
fn strip_c_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let ch = source[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Mechanically derives the exact required Mach-O `_exact_world_*` export set
/// from `apple/world/include/exact_world.h` (LLP 1225.002 D3, P15).
pub(super) fn expected_world_exports(header_source: &str) -> Result<BTreeSet<String>> {
    let clean = strip_c_comments(header_source);
    let mut exports = BTreeSet::new();
    let needle = "exact_world_";
    let mut offset = 0;
    while let Some(rel) = clean[offset..].find(needle) {
        let start = offset + rel;
        let preceded_by_ident = start > 0 && clean.as_bytes()[start - 1].is_ascii_alphanumeric()
            || (start > 0 && clean.as_bytes()[start - 1] == b'_');
        let mut end = start + needle.len();
        while end < clean.len() {
            let b = clean.as_bytes()[end];
            if b.is_ascii_alphanumeric() || b == b'_' {
                end += 1;
            } else {
                break;
            }
        }
        let after = clean[end..].trim_start();
        if !preceded_by_ident && end > start + needle.len() && after.starts_with('(') {
            exports.insert(format!("_{}", &clean[start..end]));
        }
        offset = end;
    }
    if !exports.contains("_exact_world_mount") || !exports.contains("_exact_world_close") {
        return Err(
            "failed to derive exact_world_* exports from apple/world/include/exact_world.h".into(),
        );
    }
    Ok(exports)
}

/// Both isolation methods must expose exactly the selected headers (LLP 1225.002 D3).
pub(super) fn verify_isolated_exports(
    found: &BTreeSet<String>,
    expected: &BTreeSet<String>,
) -> Result<()> {
    if found.is_empty() {
        return Err(
            "isolated world object exported zero global symbols; refusing empty symbol table"
                .into(),
        );
    }
    let missing: Vec<&str> = expected.difference(found).map(String::as_str).collect();
    if !missing.is_empty() {
        return Err(format!(
            "isolated world object is missing required exact_world.h exports: {}",
            missing.join(", ")
        )
        .into());
    }
    let leaked: Vec<&str> = found.difference(expected).map(String::as_str).collect();
    if !leaked.is_empty() {
        return Err(format!(
            "isolated world object exported unexpected global symbols: {}. Check world isolation and the selected headers.",
            leaked.join(", ")
        )
        .into());
    }
    Ok(())
}

fn is_v12_delivery_guard(symbol: &str) -> bool {
    V12_DELIVERY_GUARDS_DEMANGLED
        .iter()
        .any(|guard| symbol.contains(guard))
        || V12_DELIVERY_GUARDS_MANGLED
            .iter()
            .any(|guard| symbol.contains(guard))
}

/// Audits pre-isolation archive symbol output (`llvm-nm --defined-only --demangle`
/// or `nm -U`) requiring at least one defined symbol and refusing `naga` and
/// development hooks while permitting only the five `LLP 1183.012 V12` refusal
/// guards (LLP 1225.002 D2).
pub(super) fn audit_archive_symbols(nm_output: &str) -> Result<usize> {
    let mut parsed_count = 0usize;
    let mut forbidden = Vec::new();
    for line in nm_output.lines() {
        let trimmed = line.trim();
        // Only an archive heading ends in a colon without an address and type.
        let symbol = extract_nm_symbol(trimmed);
        if symbol.is_empty() || (symbol == trimmed && trimmed.ends_with(':')) {
            continue;
        }
        parsed_count += 1;
        if is_v12_delivery_guard(symbol) {
            continue;
        }
        for pat in FORBIDDEN_SYMBOL_PATTERNS {
            if symbol.contains(pat) {
                forbidden.push(format!("{pat} in {symbol}"));
                break;
            }
        }
    }
    if parsed_count == 0 {
        return Err(
            "pre-link world archive symbol audit parsed zero defined symbols; refusing empty or heading-only nm output"
                .into(),
        );
    }
    if !forbidden.is_empty() {
        forbidden.truncate(8);
        return Err(format!(
            "pre-link world archive contains forbidden symbols (LLP 1225.002 D2): {}",
            forbidden.join("; ")
        )
        .into());
    }
    Ok(parsed_count)
}

fn extract_nm_symbol(line: &str) -> &str {
    // Handle `0000000000001234 t exact_game_core::development::event` (preserving spaces inside demangled Rust symbols).
    let mut parts = line.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    if let Some(rest1) = parts.next() {
        let rest1 = rest1.trim_start();
        if first.chars().all(|c| c.is_ascii_hexdigit()) {
            let mut rest_parts = rest1.splitn(2, char::is_whitespace);
            let ty = rest_parts.next().unwrap_or("");
            if ty.len() == 1 && ty.as_bytes()[0].is_ascii_alphabetic() {
                return rest_parts.next().unwrap_or("").trim_start();
            }
        } else if first.len() == 1 && first.as_bytes()[0].is_ascii_alphabetic() {
            return rest1;
        }
    }
    line
}

/// Finds all exact byte ranges of verified embedded `.shaders` blobs inside an
/// object/archive buffer so pre-embed/post-embed WGSL scans never false-positive
/// on verified shader manifest bytes while still checking all other code and rodata.
pub(super) fn find_embedded_ranges(haystack: &[u8], blobs: &[Vec<u8>]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for blob in blobs {
        if blob.is_empty() || blob.len() > haystack.len() {
            continue;
        }
        let mut start = 0;
        while start + blob.len() <= haystack.len() {
            if let Some(rel) = haystack[start..]
                .windows(blob.len())
                .position(|w| w == blob.as_slice())
            {
                let abs = start + rel;
                ranges.push(abs..abs + blob.len());
                start = abs + blob.len();
            } else {
                break;
            }
        }
    }
    ranges
}

fn overlaps_any(range: Range<usize>, excluded: &[Range<usize>]) -> bool {
    excluded
        .iter()
        .any(|ex| range.start < ex.end && ex.start < range.end)
}

/// Scans compiled object/archive bytes (excluding verified embedded `.shaders`
/// byte ranges) for raw WGSL markers and `LLP 1183.012` development command
/// markers (LLP 1225.002 D2).
pub(super) fn audit_object_bytes(
    bytes: &[u8],
    excluded_ranges: &[Range<usize>],
    dev_markers: &[&str],
) -> Result<()> {
    for marker in FORBIDDEN_WGSL_MARKERS {
        let mut offset = 0;
        while offset + marker.len() <= bytes.len() {
            if let Some(rel) = bytes[offset..]
                .windows(marker.len())
                .position(|w| w == marker)
            {
                let abs = offset + rel;
                let hit = abs..abs + marker.len();
                if !overlaps_any(hit, excluded_ranges) {
                    return Err(format!(
                        "release world object contains raw WGSL marker {:?} at byte offset {abs} (LLP 1225.002 D2)",
                        String::from_utf8_lossy(marker)
                    )
                    .into());
                }
                offset = abs + 1;
            } else {
                break;
            }
        }
    }
    for marker in dev_markers {
        let needle = marker.as_bytes();
        if needle.is_empty() {
            continue;
        }
        let mut offset = 0;
        while offset + needle.len() <= bytes.len() {
            if let Some(rel) = bytes[offset..]
                .windows(needle.len())
                .position(|w| w == needle)
            {
                let abs = offset + rel;
                let hit = abs..abs + needle.len();
                if !overlaps_any(hit, excluded_ranges) {
                    return Err(format!(
                        "release world object contains development command marker {marker:?} at byte offset {abs} (LLP 1225.002 D2)"
                    )
                    .into());
                }
                offset = abs + 1;
            } else {
                break;
            }
        }
    }
    Ok(())
}

/// Extracts source-derived `exact.dev/` development command markers from a
/// world package's `src/` tree (if any) so inlined dev command literals are
/// caught alongside symbols (LLP 1225.002 D2).
pub(super) fn derive_world_dev_markers(world_dirs: &[PathBuf]) -> Vec<String> {
    let mut markers = BTreeSet::new();
    for dir in world_dirs {
        let src = dir.join("src");
        collect_dev_markers_in_dir(&src, &mut markers);
    }
    markers.into_iter().collect()
}

fn collect_dev_markers_in_dir(dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dev_markers_in_dir(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            // Find string literals starting with `"exact.dev/` in development-only command definitions.
            let mut offset = 0;
            while let Some(rel) = text[offset..].find("\"exact.dev/") {
                let start = offset + rel + 1;
                if let Some(end_rel) = text[start..].find('"') {
                    let topic = &text[start..start + end_rel];
                    if topic.len() > "exact.dev/".len() && !topic.contains('{') {
                        out.insert(topic.to_string());
                    }
                    offset = start + end_rel + 1;
                } else {
                    break;
                }
            }
        }
    }
}

/// Fails closed when `1225.000`'s shared bundle verifier exits non-zero,
/// preventing unverified shader bundles from reaching `include_bytes!` (LLP 1225.002 D2).
pub(super) fn require_verifier_success(
    ok: bool,
    package: &str,
    bake_target: &str,
    dest: &Path,
) -> Result<()> {
    if ok {
        return Ok(());
    }
    Err(format!(
        "pre-embed Metal shader verification failed for {package} ({bake_target}) at {}",
        dest.display()
    )
    .into())
}

#[cfg(test)]
#[path = "world_audit_tests.rs"]
mod tests;
