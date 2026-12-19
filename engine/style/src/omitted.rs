//! Three typed chain records addressed by reader/property key.
use super::SelectionTable;
use exact_style_api::OmittedReader;
use serde_json::Value;
pub(super) type Records = std::collections::BTreeMap<u64, Result<OmittedReader, String>>;

/// Decode once when the development table is installed; keep one representation.
pub(super) fn decode(payload: &mut Value) -> Result<Records, String> {
    let err = |what: &str| format!("invalid {what}; rebuild development sites");
    let obj = payload
        .as_object_mut()
        .ok_or_else(|| err("selection payload"))?;
    let map = match obj.remove("omitted") {
        None | Some(Value::Null) => return Ok(Records::new()),
        Some(Value::Object(map)) => map,
        _ => return Err(err("omitted table")),
    };
    let mut out = Records::new();
    for (key, value) in map {
        let key = key.parse().map_err(|_| err("omitted key"))?;
        let record = if let Some(refused) = value.get("refused") {
            Err(refused
                .as_str()
                .ok_or_else(|| err("omitted refusal"))?
                .into())
        } else {
            serde_json::from_value::<OmittedReader>(value)
                .map_err(|e| err(&format!("omitted chain: {e}")))
                .and_then(|r| {
                    let ok = !r.token.is_empty()
                        && !r.dial.is_empty()
                        && r.kind == "color"
                        && r.value == "inherit"
                        && [&r.applying, &r.alias, &r.declaration]
                            .iter()
                            .all(|s| !s.file.is_empty() && s.start < s.end);
                    ok.then_some(r).ok_or_else(|| err("omitted chain"))
                })
        };
        out.insert(key, record);
    }
    Ok(out)
}
impl SelectionTable {
    pub fn omitted(&self, key: u64) -> Result<Option<OmittedReader>, String> {
        self.omitted_counted(key, &mut 0)
    }
    /// Count applying, alias and dial records; decoding belongs to installation.
    pub fn omitted_counted(
        &self,
        key: u64,
        visits: &mut usize,
    ) -> Result<Option<OmittedReader>, String> {
        *visits += 1;
        let Some(record) = self.1.omitted.get(&key) else {
            return Ok(None);
        };
        #[cfg(test)]
        if self.1.seed_scan {
            *visits += self.1.omitted.len();
        }
        let record = record.as_ref().map_err(Clone::clone)?;
        *visits += 2;
        Ok(Some(record.clone()))
    }
}
#[cfg(test)]
#[path = "omitted_tests.rs"]
mod tests;
