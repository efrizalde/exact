//! The Format-7 compatibility digest ignores prose and tracks core ABI and per-table declarations (`LLP 1248` D4).

#[path = "../build/digest.rs"]
mod format_digest;

fn table() -> serde_json::Value {
    serde_json::from_str(include_str!("../tables/format.json")).unwrap()
}

#[test]
fn opcode_diagnostics_use_the_declared_wire_names() {
    let schema = table();
    let opcodes = schema["opcodes"].as_array().unwrap();
    assert_eq!(opcodes.len(), exact_plan::Opcode::ALL.len());
    for (byte, row) in opcodes.iter().enumerate() {
        let op = exact_plan::Opcode::from_wire(byte as u8).unwrap();
        assert_eq!(
            format!("{op:?}"),
            row["name"].as_str().unwrap(),
            "opcode {byte}"
        );
    }
}

#[test]
fn prose_edits_at_every_depth_preserve_the_generated_digest() {
    let mut value = table();
    assert_eq!(
        format_digest::core_abi_digest(value.clone()),
        exact_plan::FORMAT_DIGEST
    );
    value["_about"] = serde_json::json!({"rewritten": ["prose"]});
    value["tables"][0]["_new_note"] = serde_json::json!("a row description");
    value["tables"][0]["fields"][0]["_comment"] = serde_json::json!("a field description");
    value["header"][3]
        .as_object_mut()
        .unwrap()
        .remove("_comment");
    assert_eq!(
        format_digest::core_abi_digest(value.clone()),
        exact_plan::FORMAT_DIGEST
    );
    for (i, t) in value["tables"].as_array().unwrap().iter().enumerate() {
        assert_eq!(
            format_digest::table_digest(t, &value["opcodes"]),
            exact_plan::table_id::table_digest(i as u8),
            "table {i} digest must ignore prose"
        );
    }
}

#[test]
fn format7_table_masks_partition_tables_and_optional_edits_preserve_core_digest() {
    use exact_plan::table_id;
    assert_eq!(exact_plan::FORMAT_VERSION, 7);
    assert_eq!(table_id::BASE_MASK & table_id::COMPONENT_MASK, 0);
    assert_eq!(table_id::BASE_MASK & table_id::FRAMES_MASK, 0);
    assert_eq!(table_id::COMPONENT_MASK & table_id::FRAMES_MASK, 0);
    assert_eq!(
        table_id::BASE_MASK
            | table_id::COMPONENT_MASK
            | table_id::FRAMES_MASK
            | table_id::PAGINATED_MASK
            | table_id::FAILURE_MASK,
        table_id::ALL_MASK
    );
    assert_eq!(table_id::CORE_MASK & table_id::OPTIONAL_MASK, 0);
    assert_eq!(
        table_id::CORE_MASK | table_id::OPTIONAL_MASK,
        table_id::ALL_MASK
    );
    // An edit to an optional table's field moves that table's per-table digest
    // while leaving the Format-7 core ABI digest untouched.
    let mut value = table();
    let idx = exact_plan::table_id::LIST_MAXIMA as usize;
    value["tables"][idx]["fields"][0]["codec"] = serde_json::json!("u16");
    assert_eq!(
        format_digest::core_abi_digest(value.clone()),
        exact_plan::FORMAT_DIGEST
    );
    assert_ne!(
        format_digest::table_digest(&value["tables"][idx], &value["opcodes"]),
        table_id::table_digest(table_id::LIST_MAXIMA)
    );
}

#[test]
fn a_row_edit_changes_the_digest() {
    let mut value = table();
    value["tables"][0]["fields"][0]["codec"] = serde_json::json!("u16");
    assert_ne!(
        format_digest::core_abi_digest(value),
        exact_plan::FORMAT_DIGEST
    );
}

#[test]
fn paginated_opcodes_negotiate_with_their_table() {
    let mut value = table();
    let opcode = value["opcodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|op| op["name"] == "MoreResource")
        .expect("LLP 1262 must declare MoreResource");
    assert_eq!(opcode["format_extension"], "resource_pages");
    opcode["operands"][0] = serde_json::json!("idx:mutations");
    let id = exact_plan::table_id::RESOURCE_PAGES;
    assert_ne!(
        format_digest::table_digest(&value["tables"][id as usize], &value["opcodes"]),
        exact_plan::table_id::table_digest(id)
    );
    assert_eq!(
        format_digest::core_abi_digest(value.clone()),
        exact_plan::FORMAT_DIGEST
    );
}
