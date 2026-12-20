//! Single-file bundle: a plan, its logic dll, and fonts appended
//! to this executable, so the app is one double-clickable file.
//!
//! Layout, appended after the PE image (the loader ignores it):
//! entries of `name_len u16, name, data_len u64, data`, then a
//! footer: magic, payload length, entry count, FNV-1a of the
//! payload. `scripts/bundle-windows-exe.py` in koko-v2 writes it.
//!
//! On launch the dll and fonts extract once to
//! `%LOCALAPPDATA%\exact-windows\bundle-<hash>` (a loaded dll
//! cannot come from inside the exe); the plan stays in memory.
//! Extraction is content-addressed, so a newer bundle never
//! reuses a stale dll, and an already-extracted file of the
//! right size is left alone (it may be mapped by a running
//! instance).

use std::path::{Path, PathBuf};

const MAGIC: &[u8; 16] = b"EXACTBNDL1\0\0\0\0\0\0";
const FOOTER: usize = 16 + 8 + 4 + 8;

pub struct Bundle {
    pub plan: Vec<u8>,
    pub module: Option<PathBuf>,
    pub fonts: Option<PathBuf>,
}

struct Entry<'a> {
    name: &'a str,
    data: &'a [u8],
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The appended payload, if this executable carries one.
fn payload(exe: &[u8]) -> Option<(&[u8], u64)> {
    let footer = exe.get(exe.len().checked_sub(FOOTER)?..)?;
    if &footer[..16] != MAGIC {
        return None;
    }
    let len = usize::try_from(u64::from_le_bytes(footer[16..24].try_into().ok()?)).ok()?;
    let hash = u64::from_le_bytes(footer[28..36].try_into().ok()?);
    let start = exe.len().checked_sub(FOOTER + len)?;
    let payload = &exe[start..start + len];
    (fnv1a(payload) == hash).then_some((payload, hash))
}

fn entries(payload: &[u8]) -> Result<Vec<Entry<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let bad = || "bundled payload is malformed".to_string();
        let name_len = usize::from(u16::from_le_bytes(
            rest.get(..2)
                .ok_or_else(bad)?
                .try_into()
                .map_err(|_| bad())?,
        ));
        rest = &rest[2..];
        let name = std::str::from_utf8(rest.get(..name_len).ok_or_else(bad)?).map_err(|_| bad())?;
        rest = &rest[name_len..];
        let data_len = usize::try_from(u64::from_le_bytes(
            rest.get(..8)
                .ok_or_else(bad)?
                .try_into()
                .map_err(|_| bad())?,
        ))
        .map_err(|_| bad())?;
        rest = &rest[8..];
        let data = rest.get(..data_len).ok_or_else(bad)?;
        rest = &rest[data_len..];
        // Entry names are ours, but never let one escape the
        // extraction directory.
        if name.is_empty()
            || name.starts_with(['/', '\\'])
            || name.split(['/', '\\']).any(|part| part == "..")
        {
            return Err(format!("bundled entry name {name:?} is not a plain path"));
        }
        out.push(Entry { name, data });
    }
    Ok(out)
}

fn extract_dir(hash: u64) -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("exact-windows")
        .join(format!("bundle-{hash:016x}"))
}

fn write_if_needed(path: &Path, data: &[u8]) -> Result<(), String> {
    if std::fs::metadata(path).is_ok_and(|meta| meta.len() == data.len() as u64) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    // Write beside the target, then rename over it, so a second
    // launch never sees a half-written dll.
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, data).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot place {}: {e}", path.display()))
}

/// Load the bundle appended to the running executable, if any.
/// The plan returns in memory; the dll and fonts extract to a
/// content-addressed directory under LocalAppData.
pub fn load() -> Result<Option<Bundle>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find own exe: {e}"))?;
    let bytes = std::fs::read(&exe).map_err(|e| format!("cannot read {}: {e}", exe.display()))?;
    let Some((payload, hash)) = payload(&bytes) else {
        return Ok(None);
    };
    let dir = extract_dir(hash);
    let mut bundle = Bundle {
        plan: Vec::new(),
        module: None,
        fonts: None,
    };
    for entry in entries(payload)? {
        if entry.name == "app.plan" {
            bundle.plan = entry.data.to_vec();
            continue;
        }
        let path = dir.join(entry.name);
        write_if_needed(&path, entry.data)?;
        if entry.name.ends_with(".dll") {
            bundle.module = Some(path);
        } else if entry.name.starts_with("fonts/") {
            bundle.fonts = Some(dir.join("fonts"));
        }
    }
    if bundle.plan.is_empty() {
        return Err("bundled payload carries no app.plan".into());
    }
    Ok(Some(bundle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packed(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut exe = b"MZ fake pe image".to_vec();
        let mut payload = Vec::new();
        for (name, data) in entries {
            payload.extend_from_slice(&(name.len() as u16).to_le_bytes());
            payload.extend_from_slice(name.as_bytes());
            payload.extend_from_slice(&(data.len() as u64).to_le_bytes());
            payload.extend_from_slice(data);
        }
        exe.extend_from_slice(&payload);
        exe.extend_from_slice(MAGIC);
        exe.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        exe.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        exe.extend_from_slice(&fnv1a(&payload).to_le_bytes());
        exe
    }

    #[test]
    fn bundle_round_trips_and_plain_exes_have_none() {
        assert!(payload(b"MZ plain exe, no bundle").is_none());
        let exe = packed(&[
            ("app.plan", b"plan-bytes"),
            ("koko_logic.dll", b"dll-bytes"),
            ("fonts/Geist-Regular.ttf", b"font"),
        ]);
        let (bytes, _) = payload(&exe).expect("bundle found");
        let entries = entries(bytes).expect("entries parse");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "app.plan");
        assert_eq!(entries[1].data, b"dll-bytes");
        // A corrupted payload fails the hash and reads as no
        // bundle rather than extracting garbage.
        let mut corrupt = exe.clone();
        let at = corrupt.len() - FOOTER - 1;
        corrupt[at] ^= 0xff;
        assert!(payload(&corrupt).is_none());
    }

    #[test]
    fn entry_names_cannot_escape_the_extract_dir() {
        let exe = packed(&[("../evil.dll", b"x")]);
        let (bytes, _) = payload(&exe).expect("bundle found");
        assert!(entries(bytes).is_err());
    }
}
