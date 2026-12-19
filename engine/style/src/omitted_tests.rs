//! The chain lookup is independent of unrelated accepted reader and dial records.
use super::*;
use std::{fs, time::Instant};

fn encoded(nodes: usize, dials: usize) -> (Vec<u8>, Vec<u8>, u64) {
    let app = tempfile::tempdir().unwrap();
    let mut source = String::from("component App\n  view\n    column\n");
    for i in 0..nodes {
        source.push_str(&format!(
            "      text \"Other {i}\" color=\"control.accent\"\n"
        ));
    }
    source.push_str("      button color=\"control.accent\"\n        text \"Action\"\n");
    let mut design = String::from("forma counts\n\ndials\n  accent: color = inherit\n");
    for i in 0..dials {
        design.push_str(&format!("  spare{i}: color = inherit\n"));
    }
    design.push_str("\ntheme\n  control.accent = accent\n");
    for i in 0..dials {
        design.push_str(&format!("  extra{i} = spare{i}\n"));
    }
    fs::write(app.path().join("app.contract"), source).unwrap();
    fs::write(app.path().join("app.forma"), design).unwrap();
    let (plan, map) = contract::compile_path_mapped(&app.path().join("app.contract")).unwrap();
    let bytes = map.selection_table(&plan.encode(), app.path()).unwrap();
    let key = ((nodes as u64 + 1) << 32) | exact_kernel_style::StyleId::TextColor as u64;
    (bytes, plan.encode(), key)
}
fn table(nodes: usize, dials: usize) -> (SelectionTable, u64) {
    let (bytes, plan, key) = encoded(nodes, dials);
    (SelectionTable::read(&bytes, &plan).unwrap(), key)
}
fn accept(table: &SelectionTable, key: u64) -> Result<usize, String> {
    let mut visits = 0;
    let record = table
        .omitted_counted(key, &mut visits)?
        .ok_or("missing omitted chain")?;
    if record.token != "control.accent" || record.dial != "accent" {
        return Err("wrong omitted chain".into());
    }
    if visits != 3 {
        return Err(format!("chain lookup visits {visits} records; bound is 3"));
    }
    Ok(visits)
}
#[test]
fn omitted_record_lookup_visits_only_the_three_chain_records() {
    let mut accepted = 0;
    for count in [8, 64, 512] {
        for (nodes, dials) in [(count, 0), (0, count)] {
            let (table, key) = table(nodes, dials);
            let start = Instant::now();
            assert_eq!(accept(&table, key).unwrap(), 3);
            eprintln!(
                "omitted table nodes={nodes} dials={dials} visits=3 ns={}",
                start.elapsed().as_nanos()
            );
            accepted += 1;
        }
    }
    assert_eq!(accepted, 6, "6/6 offered compiler inputs accepted");
}
#[test]
fn seeded_scan_once_fails_the_same_record_lookup_bound() {
    let (mut table, key) = table(8, 0);
    accept(&table, key).unwrap();
    table.1.seed_scan = true;
    let e = accept(&table, key).unwrap_err();
    eprintln!("scan seed refused: {e}");
    assert_eq!(e, "chain lookup visits 12 records; bound is 3");
}
fn seed_wire(
    change: impl FnOnce(&mut serde_json::Value, u64),
) -> Result<(SelectionTable, u64), String> {
    use sha2::{Digest, Sha256};
    let (mut bytes, plan, key) = encoded(8, 0);
    accept(&SelectionTable::read(&bytes, &plan).unwrap(), key).unwrap();
    let start = 40 + u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let mut payload: serde_json::Value =
        serde_json::from_slice(&bytes[start..bytes.len() - 32]).unwrap();
    change(&mut payload, key);
    bytes.truncate(start);
    bytes.extend_from_slice(&serde_json::to_vec(&payload).unwrap());
    bytes.extend_from_slice(&Sha256::digest(&bytes));
    SelectionTable::read(&bytes, &plan).map(|table| (table, key))
}
#[test]
fn seeded_missing_alias_range_refuses_instead_of_claiming_a_chain() {
    let (table, key) = seed_wire(|payload, key| {
        payload["omitted"][key.to_string()]
            .as_object_mut()
            .unwrap()
            .remove("alias");
    })
    .unwrap();
    let e = accept(&table, key).unwrap_err();
    eprintln!("missing alias seed refused: {e}");
    assert!(e.contains("missing field `alias`"), "{e}");
}
#[test]
fn seeded_owner_or_colour_in_the_shared_record_is_refused() {
    for field in ["owner", "colour"] {
        let (table, key) = seed_wire(|payload, key| {
            payload["omitted"][key.to_string()][field] = "platform".into();
        })
        .unwrap();
        let e = accept(&table, key).unwrap_err();
        assert!(e.contains(&format!("unknown field `{field}`")), "{e}");
    }
}
#[test]
fn seeded_non_record_payload_refuses_without_panicking() {
    let result = seed_wire(|payload, _| *payload = serde_json::Value::Null);
    assert!(
        matches!(result, Err(e) if e == "invalid selection payload; rebuild development sites")
    );
}

#[test]
fn seeded_selection_keys_cannot_alias_other_declarations() {
    for field in ["rows", "tokens"] {
        let result = seed_wire(|payload, _| {
            let entry = serde_json::json!({"candidates": [], "tuples": []});
            payload[field]["0"] = entry.clone();
            payload[field]["00"] = entry;
        });
        assert!(matches!(result, Err(e) if e.contains("key")), "{field}");
    }
}
