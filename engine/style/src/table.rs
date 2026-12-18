//! The optional style reader owns selection decoding and its generic instantiations.
use serde_json::Value;
/// The optional selection decoder owns its payload beside the location-only table.
pub struct SelectionTable(
    contract::DevelopmentTable,
    pub(super) Value,
    pub(super) super::omitted::Records,
);
impl std::ops::Deref for SelectionTable {
    type Target = contract::DevelopmentTable;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl SelectionTable {
    /// Compiler selection programs, keyed by node and style row.
    pub fn selection(&self, key: u64) -> Option<&serde_json::Value> {
        self.1["rows"].get(key.to_string())
    }
    /// Token candidates and selected alias chains for one tuple and colour scheme.
    pub fn token_selection(
        &self,
        token: usize,
        tuple: usize,
        dark: bool,
    ) -> Option<serde_json::Value> {
        let t = self.1["tokens"].get(token.to_string())?;
        let side = t["tuples"].get(tuple)?.get(usize::from(dark))?;
        Some(
            serde_json::json!({"candidates":t["candidates"],"winner":side["winner"],"links":side["links"]}),
        )
    }
    /// The separate development evaluator, never linked into a release app.
    pub fn selection_program(&self) -> Result<Option<exact_plan::Plan>, String> {
        let Some(bytes) = self.1.get("program") else {
            return Ok(None);
        };
        let bytes: Vec<u8> = serde_json::from_value(bytes.clone()).map_err(|e| e.to_string())?;
        exact_plan::Plan::decode(&bytes)
            .map(Some)
            .map_err(|e| e.to_string())
    }
}
impl SelectionTable {
    /// State and resource paths read by a compiler selection, through derives.
    pub fn selection_reads(
        plan: &exact_plan::Plan,
        code: exact_plan::Code,
    ) -> Result<Vec<String>, String> {
        use exact_plan::Opcode;
        let mut todo = vec![code];
        let mut seen = std::collections::BTreeSet::new();
        let mut out = vec![];
        while let Some(code) = todo.pop() {
            for i in exact_plan::bytecode::instructions(&plan.read_code_at(code).0) {
                let i = i.map_err(|e| format!("{e:?}"))?;
                let n = i.args[0] as usize;
                match i.op {
                    Opcode::LoadSlot => {
                        out.extend(plan.slots.get(n).map(|s| plan.str(s.name).to_string()))
                    }
                    Opcode::LoadDerive if seen.insert(n) => {
                        todo.extend(plan.derives.get(n).map(|d| d.body))
                    }
                    Opcode::LoadResource
                    | Opcode::PendingResource
                    | Opcode::FailedResource
                    | Opcode::CurrentResource
                    | Opcode::HasMoreResource
                    | Opcode::CappedResource
                    | Opcode::PendingMoreResource
                    | Opcode::FailedMoreResource
                    | Opcode::FailureMoreResource
                    | Opcode::FailureResource => {
                        out.extend(plan.resources.get(n).map(|r| plan.str(r.name).to_string()))
                    }
                    Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                        out.extend(plan.mutations.get(n).map(|m| plan.str(m.name).to_string()))
                    }
                    _ => {}
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
}

impl SelectionTable {
    /// Validate choices separately from the location-only catalogue reader.
    pub fn read(bytes: &[u8], plan: &[u8]) -> Result<SelectionTable, String> {
        use sha2::{Digest, Sha256};
        let invalid = "development sites: corrupt table; rebuild the development bundle";
        if bytes.get(..4) != Some(b"XST\x02") {
            return contract::SourceMap::read_development_table(bytes, plan)
                .map(|t| SelectionTable(t, Value::Null, Default::default()));
        }
        let end = bytes
            .len()
            .checked_sub(32)
            .filter(|n| *n >= 40)
            .ok_or(invalid)?;
        if bytes[end..] != Sha256::digest(&bytes[..end])[..] {
            return Err(invalid.into());
        }
        let length = u32::from_le_bytes(bytes[36..40].try_into().map_err(|_| invalid)?) as usize;
        let (locations, payload) = bytes[40..end].split_at_checked(length).ok_or(invalid)?;
        let mut original = bytes[..36].to_vec();
        original[3] = 1;
        original.extend_from_slice(locations);
        original.extend_from_slice(&Sha256::digest(&original));
        let locations = contract::SourceMap::read_development_table(&original, plan)?;
        let mut selections = serde_json::from_slice(payload).map_err(|_| invalid)?;
        let omitted = super::omitted::decode(&mut selections)?;
        Ok(SelectionTable(locations, selections, omitted))
    }
}
