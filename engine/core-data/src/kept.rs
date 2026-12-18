//! Declared-source `keep` identity, encoding, and `no-store` detection for `CoreEngine`
//! (`LLP 1162.000` D2, `LLP 1240.002` D4).
//!
//! Pure `#![no_std]` with zero extra crate dependencies so `exact-core-data`, `exact-core-plan`,
//! and `exact-core-engine` keep their strict dependency gate intact.

#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_plan::{Plan, Value};

/// Magic header for `CoreEngine` kept-answer images (`LLP 1240.002` D4).
const MAGIC: &[u8; 4] = b"EXKP";
const VERSION: u16 = 1;
/// Account-scoped `EXKP` image carrying a length-prefixed UTF-8 `account_key` (`LLP 1172.009` step 3).
const VERSION_SCOPED: u16 = 2;
/// Unscoped `EXKP` image with optional per-entry `ETag` / `Last-Modified` validators (`LLP 1240.004` D2).
const VERSION_VALIDATORS: u16 = 3;
/// Account-scoped `EXKP` image with optional per-entry `ETag` / `Last-Modified` validators (`LLP 1240.004` D2).
const VERSION_SCOPED_VALIDATORS: u16 = 4;
/// Maximum encoded bytes for a single kept resource value (`LLP 1162.000` D2).
pub const KEPT_ENTRY_BYTES: usize = 256 * 1024;
/// Maximum encoded bytes for an entire kept image (`LLP 1162.000` D2).
pub const KEPT_IMAGE_BYTES: usize = 512 * 1024;
/// Maximum UTF-8 bytes for an `ETag` or `Last-Modified` validator stored in `EXKP` (`LLP 1240.004` D2).
pub const KEPT_VALIDATOR_BYTES: usize = 512;

/// Whether resource `i` is a root declared-source resource eligible for `keep`.
#[inline]
pub fn kept_declared(plan: &Plan, i: usize) -> bool {
    plan.resources.get(i).is_some_and(|row| {
        row.keep
            && !row.transient
            && row.each.len == 0
            && plan.fetch_named(plan.str(row.source)).is_some()
    })
}

/// Whether `plan` declares any `keep` declared-source resource.
#[inline]
pub fn has_kept_declared(plan: &Plan) -> bool {
    (0..plan.resources.len()).any(|i| kept_declared(plan, i))
}

/// Whether resource `i`'s declared HTTP source interpolates a `{secret:...}` token in any header.
pub fn fetch_uses_secret(plan: &Plan, i: usize) -> bool {
    let Some(row) = plan.resources.get(i) else {
        return false;
    };
    let Some(fetch) = plan.fetch_named(plan.str(row.source)) else {
        return false;
    };
    plan.fetch_parts(fetch.headers)
        .any(|(_, value)| value.contains("{secret:"))
}

/// Canonical SHA-256 identity key for an unauthenticated kept declared resource's request.
/// Refuses secret-bearing resources (returns `None`); those require [`request_key_scoped`]
/// with a non-empty `account_key` (`LLP 1172.009` step 3).
pub fn request_key(plan: &Plan, i: usize, args: &[Value]) -> Option<[u8; 32]> {
    request_key_scoped(plan, i, args, None)
}

/// Canonical SHA-256 identity key for a kept declared resource's request, optionally scoped to
/// `account_key` (`LLP 1172.009` step 3). Secret-bearing resources strictly require a non-empty
/// `account_key`; otherwise this fails closed with `None`.
pub fn request_key_scoped(
    plan: &Plan,
    i: usize,
    args: &[Value],
    account_key: Option<&str>,
) -> Option<[u8; 32]> {
    if fetch_uses_secret(plan, i) && account_key.is_none_or(str::is_empty) {
        return None;
    }
    let row = plan.resources.get(i)?;
    let fetch = plan.fetch_named(plan.str(row.source))?;
    let text = |s| Value::str(plan.str(s));
    let mut places = vec![0u32; plan.types.len()];
    let mut types = Vec::new();
    for p in plan.sources[fetch.source.0 as usize].params.iter() {
        type_print(
            plan,
            plan.source_params[p.0 as usize].ty,
            &mut places,
            &mut types,
        )?;
    }
    type_print(plan, row.ty, &mut places, &mut types)?;
    let pairs = |range| {
        let parts = plan.fetch_parts(range);
        Value::list(
            parts
                .flat_map(|(n, v)| [Value::str(n), Value::str(v)])
                .collect(),
        )
    };
    let mut items = vec![
        text(row.source),
        text(fetch.method),
        text(fetch.url),
        text(fetch.origin),
        pairs(fetch.params),
        pairs(fetch.headers),
        text(fetch.body),
        text(fetch.document),
        text(fetch.pointer),
        Value::list(types),
        Value::list(args.to_vec()),
    ];
    if let Some(account) = account_key.filter(|k| !k.is_empty()) {
        items.push(Value::str(account));
    }
    let declaration = Value::list(items);
    let mut w = exact_plan::bytes::Writer::default();
    declaration.encode(&mut w);
    Some(exact_core::sha256(&w.into_vec()))
}

fn type_print(
    plan: &Plan,
    ty: exact_plan::TypesId,
    places: &mut [u32],
    out: &mut Vec<Value>,
) -> Option<()> {
    let place = places.get_mut(ty.0 as usize)?;
    if *place != 0 {
        out.push(Value::Number(-f64::from(*place)));
        return Some(());
    }
    *place = out.len() as u32 + 1;
    let row = plan.type_(ty);
    out.push(Value::Number(row.kind as u8 as f64));
    out.push(Value::str(plan.str(row.name)));
    let maximum = plan.list_maximum(ty).map_or(0, |m| m.get());
    out.push(Value::Number(f64::from(maximum)));
    out.push(Value::Bool(row.elem.is_some()));
    if let Some(elem) = row.elem {
        type_print(plan, elem, places, out)?;
    }
    out.push(Value::Number(row.fields.len as f64));
    for f in row.fields.iter() {
        let f = plan.field(f);
        out.push(Value::str(plan.str(f.name)));
        type_print(plan, f.ty, places, out)?;
    }
    Some(())
}

/// One kept resource entry: canonical request identity, typed value, and optional HTTP
/// validators (`ETag` / `Last-Modified`) for conditional `304` relaunch refresh (`LLP 1240.004` D2).
#[derive(Clone, Debug, PartialEq)]
pub struct KeptEntry {
    pub key: [u8; 32],
    pub value: Value,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// Decoded kept entries keyed by resource name.
/// `account_key` is `None` for public (`EXKP` v1/v3) images and `Some(key)` for account-partitioned
/// (`EXKP` v2/v4) images (`LLP 1172.009` step 3, `LLP 1240.004` D2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptImage {
    pub account_key: Option<String>,
    pub entries: BTreeMap<String, KeptEntry>,
}

/// Validate a single HTTP validator header value (`ETag` / `Last-Modified`) fail-closed (`P13`):
/// non-empty, `<= KEPT_VALIDATOR_BYTES`, and free of ASCII control characters (`CR`/`LF`/`NUL`/CTL).
pub fn valid_validator(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > KEPT_VALIDATOR_BYTES
        || !trimmed.bytes().all(|b| b >= 0x20 && b != 0x7f)
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Extract validated `(etag, last_modified)` headers from an HTTP response.
pub fn extract_validators(headers: &[(String, String)]) -> (Option<String>, Option<String>) {
    let mut etag = None;
    let mut last_modified = None;
    for (name, value) in headers {
        if etag.is_none() && name.eq_ignore_ascii_case("etag") {
            etag = valid_validator(value);
        } else if last_modified.is_none() && name.eq_ignore_ascii_case("last-modified") {
            last_modified = valid_validator(value);
        }
    }
    (etag, last_modified)
}

impl KeptImage {
    /// Construct an empty kept image scoped to `account_key`.
    pub fn for_account(account_key: String) -> Self {
        Self {
            account_key: (!account_key.is_empty()).then_some(account_key),
            entries: BTreeMap::new(),
        }
    }

    /// Look up a kept value for resource `i` whose evaluated launch arguments match `args`
    /// under this image's `account_key` scope.
    pub fn match_resource(&self, plan: &Plan, i: usize, args: &[Value]) -> Option<Value> {
        self.match_entry(plan, i, args).map(|e| e.value.clone())
    }

    /// Look up the full `KeptEntry` for resource `i` whose evaluated arguments match `args`.
    pub fn match_entry(&self, plan: &Plan, i: usize, args: &[Value]) -> Option<&KeptEntry> {
        if !kept_declared(plan, i) {
            return None;
        }
        let name = plan.str(plan.resources[i].name);
        let entry = self.entries.get(name)?;
        let expected_key = request_key_scoped(plan, i, args, self.account_key.as_deref())?;
        if entry.key == expected_key && entry.value.conforms(plan, plan.resources[i].ty) {
            Some(entry)
        } else {
            None
        }
    }

    /// Look up a kept entry for resource `i` directly by its precomputed `request_key`.
    pub fn entry_by_key(
        &self,
        plan: &Plan,
        i: usize,
        expected_key: [u8; 32],
    ) -> Option<&KeptEntry> {
        if !kept_declared(plan, i) {
            return None;
        }
        let name = plan.str(plan.resources[i].name);
        let entry = self.entries.get(name)?;
        (entry.key == expected_key && entry.value.conforms(plan, plan.resources[i].ty))
            .then_some(entry)
    }

    /// Remove any stored entry for resource `i`. Returns `true` iff an entry was removed.
    pub fn remove_resource(&mut self, plan: &Plan, i: usize) -> bool {
        let Some(row) = plan.resources.get(i) else {
            return false;
        };
        self.entries.remove(plan.str(row.name)).is_some()
    }

    /// Update validators on an existing kept entry after a `304 Not Modified`.
    /// Returns `true` iff the stored validators changed (`P1`: zero dirty write on identical `304`).
    pub fn update_validators(
        &mut self,
        plan: &Plan,
        i: usize,
        expected_key: [u8; 32],
        headers: &[(String, String)],
    ) -> bool {
        let Some(row) = plan.resources.get(i) else {
            return false;
        };
        let Some(entry) = self.entries.get_mut(plan.str(row.name)) else {
            return false;
        };
        if entry.key != expected_key {
            return false;
        }
        let (new_etag, new_lm) = extract_validators(headers);
        let mut changed = false;
        if let Some(etag) = new_etag {
            if entry.etag.as_deref() != Some(etag.as_str()) {
                entry.etag = Some(etag);
                changed = true;
            }
        }
        if let Some(lm) = new_lm {
            if entry.last_modified.as_deref() != Some(lm.as_str()) {
                entry.last_modified = Some(lm);
                changed = true;
            }
        }
        changed
    }

    /// Record or replace a kept answer for resource `i` with `request_key` and no validators.
    pub fn record(&mut self, plan: &Plan, i: usize, key: [u8; 32], value: Value) -> bool {
        self.record_with_validators(plan, i, key, value, None, None)
    }

    /// Record or replace a kept answer for resource `i` with `request_key` and optional validators.
    /// Returns `true` iff the stored image changed (enabling zero-work `take_kept()` on unchanged turns).
    pub fn record_with_validators(
        &mut self,
        plan: &Plan,
        i: usize,
        key: [u8; 32],
        value: Value,
        etag: Option<String>,
        last_modified: Option<String>,
    ) -> bool {
        if !kept_declared(plan, i) {
            return false;
        }
        if fetch_uses_secret(plan, i) && self.account_key.as_deref().is_none_or(str::is_empty) {
            return false;
        }
        let encoded_len = value.to_bytes().len();
        if encoded_len > KEPT_ENTRY_BYTES {
            return false;
        }
        let etag = etag.and_then(|v| valid_validator(&v));
        let last_modified = last_modified.and_then(|v| valid_validator(&v));
        let name = plan.str(plan.resources[i].name).to_owned();
        let next = KeptEntry {
            key,
            value,
            etag,
            last_modified,
        };
        if self.entries.get(&name) == Some(&next) {
            return false;
        }
        self.entries.insert(name, next);
        true
    }

    /// Encode this image in `EXKP` v3 (unscoped) or `EXKP` v4 (account-scoped) format, bounded by
    /// `KEPT_IMAGE_BYTES`. Entries whose encoded value exceeds `KEPT_ENTRY_BYTES` or
    /// would overflow `KEPT_IMAGE_BYTES` are skipped cleanly.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        if let Some(account) = self.account_key.as_deref().filter(|k| !k.is_empty()) {
            let Ok(alen) = u16::try_from(account.len()) else {
                return Vec::new();
            };
            out.extend_from_slice(&VERSION_SCOPED_VALIDATORS.to_le_bytes());
            out.extend_from_slice(&alen.to_le_bytes());
            out.extend_from_slice(account.as_bytes());
        } else {
            out.extend_from_slice(&VERSION_VALIDATORS.to_le_bytes());
        }
        let count_pos = out.len();
        out.extend_from_slice(&0u16.to_le_bytes());
        let mut written = 0u16;
        for (name, entry) in &self.entries {
            let Ok(name_len) = u16::try_from(name.len()) else {
                continue;
            };
            let val_bytes = entry.value.to_bytes();
            if val_bytes.len() > KEPT_ENTRY_BYTES {
                continue;
            }
            let Ok(val_len) = u32::try_from(val_bytes.len()) else {
                continue;
            };
            let etag = entry.etag.as_deref().unwrap_or("");
            let lm = entry.last_modified.as_deref().unwrap_or("");
            let (Ok(etag_len), Ok(lm_len)) = (u16::try_from(etag.len()), u16::try_from(lm.len()))
            else {
                continue;
            };
            let entry_size =
                2 + name.len() + 32 + 2 + etag.len() + 2 + lm.len() + 4 + val_bytes.len();
            if out.len().saturating_add(entry_size) > KEPT_IMAGE_BYTES {
                continue;
            }
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&entry.key);
            out.extend_from_slice(&etag_len.to_le_bytes());
            out.extend_from_slice(etag.as_bytes());
            out.extend_from_slice(&lm_len.to_le_bytes());
            out.extend_from_slice(lm.as_bytes());
            out.extend_from_slice(&val_len.to_le_bytes());
            out.extend_from_slice(&val_bytes);
            written = written.saturating_add(1);
        }
        out[count_pos..count_pos + 2].copy_from_slice(&written.to_le_bytes());
        out
    }

    /// Fail-closed decode of an unauthenticated `EXKP` v1/v3 image against `plan`.
    /// Refuses v2/v4 account-scoped images and refuses any secret-bearing resource entry.
    pub fn decode(plan: &Plan, bytes: &[u8]) -> Option<Self> {
        Self::decode_for_account(plan, bytes, None)
    }

    /// Fail-closed decode of an `EXKP` image against `plan` and `expected_account`.
    /// - `expected_account == None`: accepts only v1/v3 images containing zero secret-bearing entries.
    /// - `expected_account == Some(key)`: requires non-empty `key`, accepts only v2/v4 images whose
    ///   embedded `account_key` exactly equals `key`.
    pub fn decode_for_account(
        plan: &Plan,
        bytes: &[u8],
        expected_account: Option<&str>,
    ) -> Option<Self> {
        if bytes.len() < 8 || bytes.len() > KEPT_IMAGE_BYTES || &bytes[0..4] != MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        let (account_key, has_validators, mut pos) = match (version, expected_account) {
            (VERSION, None) => (None, false, 6usize),
            (VERSION_VALIDATORS, None) => (None, true, 6usize),
            (VERSION_SCOPED | VERSION_SCOPED_VALIDATORS, Some(expected))
                if !expected.is_empty() =>
            {
                let alen = u16::from_le_bytes(bytes.get(6..8)?.try_into().ok()?) as usize;
                let encoded_account = core::str::from_utf8(bytes.get(8..8 + alen)?).ok()?;
                if encoded_account != expected {
                    return None;
                }
                (
                    Some(expected.to_owned()),
                    version == VERSION_SCOPED_VALIDATORS,
                    8 + alen,
                )
            }
            _ => return None,
        };
        let count = u16::from_le_bytes(bytes.get(pos..pos + 2)?.try_into().ok()?) as usize;
        pos += 2;
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let nlen = u16::from_le_bytes(bytes.get(pos..pos + 2)?.try_into().ok()?) as usize;
            pos += 2;
            let name = core::str::from_utf8(bytes.get(pos..pos + nlen)?).ok()?;
            pos += nlen;
            let key: [u8; 32] = bytes.get(pos..pos + 32)?.try_into().ok()?;
            pos += 32;
            let (etag, last_modified) = if has_validators {
                let elen = u16::from_le_bytes(bytes.get(pos..pos + 2)?.try_into().ok()?) as usize;
                pos += 2;
                let etag_raw = core::str::from_utf8(bytes.get(pos..pos + elen)?).ok()?;
                pos += elen;
                let etag = if elen == 0 {
                    None
                } else {
                    Some(valid_validator(etag_raw)?)
                };
                let llen = u16::from_le_bytes(bytes.get(pos..pos + 2)?.try_into().ok()?) as usize;
                pos += 2;
                let lm_raw = core::str::from_utf8(bytes.get(pos..pos + llen)?).ok()?;
                pos += llen;
                let last_modified = if llen == 0 {
                    None
                } else {
                    Some(valid_validator(lm_raw)?)
                };
                (etag, last_modified)
            } else {
                (None, None)
            };
            let vlen = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
            pos += 4;
            if vlen > KEPT_ENTRY_BYTES {
                return None;
            }
            let vbytes = bytes.get(pos..pos + vlen)?;
            pos += vlen;
            let res_idx = (0..plan.resources.len())
                .find(|&i| kept_declared(plan, i) && plan.str(plan.resources[i].name) == name)?;
            if account_key.is_none() && fetch_uses_secret(plan, res_idx) {
                return None;
            }
            let value = Value::from_bytes(vbytes).ok()?;
            if !value.conforms(plan, plan.resources[res_idx].ty) {
                return None;
            }
            let entry = KeptEntry {
                key,
                value,
                etag,
                last_modified,
            };
            if entries.insert(name.to_owned(), entry).is_some() {
                return None;
            }
        }
        if pos != bytes.len() {
            return None;
        }
        Some(Self {
            account_key,
            entries,
        })
    }
}

/// Returns `true` if any `Cache-Control` response header contains the `no-store` directive
/// (RFC 9111 §5.2.2.5, case-insensitive).
pub fn says_no_store(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("cache-control")
            && value.split(',').any(|part| {
                let directive = part.trim().split('=').next().unwrap_or("").trim();
                directive.eq_ignore_ascii_case("no-store")
            })
    })
}

/// Returns `true` if any `Vary` response header contains `*` (RFC 9111 §4.1).
pub fn says_vary_star(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("vary") && value.split(',').any(|part| part.trim() == "*")
    })
}

/// Returns `true` if HTTP response headers forbid keeping the representation (`no-store` or `Vary: *`).
pub fn forbids_keep(headers: &[(String, String)]) -> bool {
    says_no_store(headers) || says_vary_star(headers)
}
