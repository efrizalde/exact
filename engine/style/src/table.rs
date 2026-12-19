//! The optional style reader owns selection decoding and its generic instantiations.
use exact_style_api::StyleRange;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

struct TokenEntry {
    candidates: Vec<StyleRange>,
    tuples: Vec<[(usize, Vec<StyleRange>); 2]>,
}

fn take_map<K: std::str::FromStr + Ord, V>(
    obj: &mut Map<String, Value>,
    key: &str,
    decode: impl Fn(Value) -> Result<V, String>,
) -> Result<BTreeMap<K, V>, String> {
    let entries = match obj.remove(key) {
        None => return Ok(BTreeMap::new()),
        Some(Value::Object(m)) => m,
        _ => return Err(format!("invalid {key} table; rebuild development sites")),
    };
    let invalid = || format!("invalid {key} key; rebuild development sites");
    entries
        .into_iter()
        .map(|(k, v)| {
            // The wire keys are decimal. Alternate spellings could replace another row.
            if k.starts_with('+') || (k.starts_with('0') && k.len() > 1) {
                return Err(invalid());
            }
            Ok((k.parse().map_err(|_| invalid())?, decode(v)?))
        })
        .collect()
}

fn parse_token(mut value: Value) -> Result<TokenEntry, String> {
    let invalid = || "invalid selected token; rebuild development sites".to_owned();
    let ranges = |obj: &mut Map<String, Value>, key| {
        serde_json::from_value(obj.remove(key).ok_or_else(invalid)?).map_err(|_| invalid())
    };
    let obj = value.as_object_mut().ok_or_else(invalid)?;
    let candidates = ranges(obj, "candidates")?;
    let raw: Vec<[Map<String, Value>; 2]> =
        serde_json::from_value(obj.remove("tuples").ok_or_else(invalid)?).map_err(|_| invalid())?;
    let side = |mut entry: Map<String, Value>| -> Result<_, String> {
        let winner = entry
            .get("winner")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(invalid)?;
        Ok((winner, ranges(&mut entry, "links")?))
    };
    let mut tuples = Vec::with_capacity(raw.len());
    for [light, dark] in raw {
        tuples.push([side(light)?, side(dark)?]);
    }
    Ok(TokenEntry { candidates, tuples })
}

#[derive(Default)]
pub(super) struct Decoded {
    pub(super) omitted: super::omitted::Records,
    rows: BTreeMap<u64, Value>,
    tokens: BTreeMap<usize, TokenEntry>,
    program: Option<Result<Box<exact_plan::Plan>, String>>,
    #[cfg(test)]
    pub(super) seed_scan: bool,
}

/// The optional selection decoder owns its payload beside the location-only table.
pub struct SelectionTable(contract::DevelopmentTable, pub(super) Decoded);
impl std::ops::Deref for SelectionTable {
    type Target = contract::DevelopmentTable;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl SelectionTable {
    /// Compiler selection programs, keyed by node and style row.
    pub fn selection(&self, key: u64) -> Option<&Value> {
        self.1.rows.get(&key)
    }
    /// Borrow pre-decoded token candidates, winner and alias links without JSON cloning.
    pub(super) fn token_selection_ref(
        &self,
        token: usize,
        tuple: usize,
        dark: bool,
    ) -> Option<(&[StyleRange], usize, &[StyleRange])> {
        let entry = self.1.tokens.get(&token)?;
        let (winner, links) = &entry.tuples.get(tuple)?[usize::from(dark)];
        Some((&entry.candidates, *winner, links))
    }
    /// Token candidates and selected alias chains for one tuple and colour scheme.
    pub fn token_selection(&self, token: usize, tuple: usize, dark: bool) -> Option<Value> {
        let (candidates, winner, links) = self.token_selection_ref(token, tuple, dark)?;
        Some(serde_json::json!({"candidates": candidates, "winner": winner, "links": links}))
    }
    pub(super) fn selection_program_ref(&self) -> Result<Option<&exact_plan::Plan>, String> {
        self.1
            .program
            .as_ref()
            .map(|r| r.as_deref().map_err(Clone::clone))
            .transpose()
    }
    /// The separate development evaluator, never linked into a release app.
    pub fn selection_program(&self) -> Result<Option<exact_plan::Plan>, String> {
        self.selection_program_ref().map(|p| p.cloned())
    }
    /// State and resource paths read by a compiler selection, through derives.
    pub fn selection_reads(
        plan: &exact_plan::Plan,
        code: exact_plan::Code,
    ) -> Result<Vec<String>, String> {
        let (mut todo, mut seen, mut out) =
            (Vec::new(), std::collections::BTreeSet::new(), Vec::new());
        let mut current = Some(code);
        while let Some(code) = current {
            for i in exact_plan::bytecode::instructions(&plan.read_code_at(code).0) {
                let i = i.map_err(|e| format!("{e:?}"))?;
                let n = i.args[0] as usize;
                let name = {
                    use exact_plan::Opcode::*;
                    match i.op {
                        LoadSlot => plan.slots.get(n).map(|s| plan.str(s.name)),
                        LoadDerive if seen.insert(n) => {
                            todo.extend(plan.derives.get(n).map(|d| d.body));
                            Option::None
                        }
                        LoadResource | PendingResource | FailedResource | CurrentResource
                        | HasMoreResource | CappedResource | PendingMoreResource
                        | FailedMoreResource | FailureMoreResource | FailureResource => {
                            plan.resources.get(n).map(|r| plan.str(r.name))
                        }
                        PendingMutation | FailedMutation | FailureMutation => {
                            plan.mutations.get(n).map(|m| plan.str(m.name))
                        }
                        _ => Option::None,
                    }
                };
                out.extend(name.map(str::to_owned));
            }
            current = todo.pop();
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
    /// Validate choices separately from the location-only catalogue reader.
    pub fn read(bytes: &[u8], plan: &[u8]) -> Result<SelectionTable, String> {
        use sha2::{Digest, Sha256};
        let invalid = "development sites: corrupt table; rebuild the development bundle";
        if bytes.get(..4) != Some(b"XST\x02") {
            let t = contract::SourceMap::read_development_table(bytes, plan)?;
            return Ok(SelectionTable(t, Decoded::default()));
        }
        let end = bytes
            .len()
            .checked_sub(32)
            .filter(|&n| n >= 40)
            .ok_or(invalid)?;
        if bytes[end..] != Sha256::digest(&bytes[..end])[..] {
            return Err(invalid.into());
        }
        let length = u32::from_le_bytes(bytes[36..40].try_into().map_err(|_| invalid)?) as usize;
        let (locations, payload) = bytes[40..end].split_at_checked(length).ok_or(invalid)?;
        let mut original = Vec::with_capacity(36 + locations.len() + 32);
        original.extend_from_slice(&bytes[..36]);
        original[3] = 1;
        original.extend_from_slice(locations);
        original.extend_from_slice(&Sha256::digest(&original));
        let locations = contract::SourceMap::read_development_table(&original, plan)?;
        let mut selections = serde_json::from_slice(payload).map_err(|_| invalid)?;
        let omitted = super::omitted::decode(&mut selections)?;
        let obj = selections.as_object_mut().ok_or(invalid)?;
        let decoded = Decoded {
            omitted,
            rows: take_map(obj, "rows", Ok)?,
            tokens: take_map(obj, "tokens", parse_token)?,
            program: obj.remove("program").map(|raw| {
                let bytes: Vec<u8> = serde_json::from_value(raw).map_err(|e| e.to_string())?;
                exact_plan::Plan::decode(&bytes)
                    .map(Box::new)
                    .map_err(|e| e.to_string())
            }),
            #[cfg(test)]
            seed_scan: false,
        };
        Ok(SelectionTable(locations, decoded))
    }
}
