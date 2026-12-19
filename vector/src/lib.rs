//! Build-time vector catalogue. Hosts receive bounded records.
pub mod lower;
pub mod record;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Catalogue {
    Desktop,
    Android,
    Uikit,
}

/// AppKit and GTK need a literal name and fixed geometry.
pub fn bake(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Desktop)
}

/// Android reads the name from the scene and draws fixed geometry.
pub fn bake_android(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Android)
}

/// UIKit also reads bound names and updates retained shape layers from the scene.
pub fn bake_uikit(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    bake_catalogue(plan, Catalogue::Uikit)
}

/// App-owned catalogue: entry count, then (site, byte count, bytes).
/// A zero byte count names an earlier site instead. Paint row sites are relative to the root.
/// Refusals are collected before any bytes are published.
fn bake_catalogue(plan: &exact_plan::Plan, catalogue: Catalogue) -> Result<Vec<u8>, String> {
    let (records, refused) = lower::lower_catalogue(plan, None, catalogue);
    if !refused.is_empty() {
        return Err(refused
            .iter()
            .map(|r| format!("svg plan node {}: {}; {}", r.site, r.what, r.fix))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let count = u32::try_from(records.len())
        .map_err(|_| "vector catalogue has more than u32::MAX records; split the app".to_owned())?;
    let mut bytes = count.to_le_bytes().to_vec();
    let mut shared = std::collections::BTreeMap::new();
    for mut r in records {
        for row in &mut r.record.rows {
            row.site -= r.site;
        }
        let record = record::try_encode(&r.record).map_err(|error| format!("svg plan node {}: {error}", r.site))?;
        bytes.extend(r.site.to_le_bytes());
        if let Some(site) = shared.get(&record) {
            bytes.extend(0u32.to_le_bytes());
            bytes.extend(u32::to_le_bytes(*site));
        } else {
            let len = u32::try_from(record.len()).map_err(|_| {
                format!("svg plan node {}: encoded record exceeds u32::MAX bytes; simplify the svg", r.site)
            })?;
            bytes.extend(len.to_le_bytes());
            bytes.extend(&record);
            shared.insert(record, r.site);
        }
    }
    Ok(bytes)
}
