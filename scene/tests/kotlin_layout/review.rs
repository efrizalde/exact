use super::*;

#[test]
fn android_reader_requires_catalogue_and_explicit_row_root() {
    let (text, fingerprint) = kotlin();
    let mut source = generator::read_table("tables/scene.json");
    source["phases"].as_array_mut().unwrap().swap(2, 3);
    assert_ne!(fingerprint, generator::android_reader_from_source(source, &runtime()).1);
    assert!(text.contains("SCENE_CATALOGUE_FINGERPRINT"), "a schema number is insufficient");
    assert!(text.contains("listRowRoot: Boolean): Int"), "the row root must be supplied");
}

#[test]
fn android_reader_validates_extents_and_preserves_unsigned_values() {
    let (text, _) = kotlin();
    assert!(text.contains("fun generation(range: SceneReader.Range<SceneNode>, index: Int): UInt"));
    assert!(text.contains("fun session(range: SceneReader.Range<SceneHeader>, index: Int): ULong"));
    assert!(text.contains("fun rank(range: SceneReader.Range<ScenePaintOrder>, index: Int): Long"));
    assert!(text.contains("header.limit() == SceneHeader.LENT_EXTENT"));
    assert!(text.contains("bytes.limit() % stride == 0"));
}

#[test]
fn android_reader_emits_tier_changes_for_rows_and_removals() {
    let (text, _) = kotlin();
    assert!(text.contains("fun raisingNodes("));
    assert!(text.contains("SceneEntry.visit(entries, index)"));
    assert!(text.contains("heldEntry(SceneRemoval.key(removals, index))"));
}

#[test]
#[should_panic(expected = "Entry must not raise the Android tier")]
fn android_only_tier_cannot_depend_on_a_row_value() {
    let mut source = generator::read_table("tables/scene.json");
    let entry = source["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["name"] == "Entry")
        .unwrap();
    entry["raises_unless"] = serde_json::json!({"presentation": 0});
    generator::android_reader_from_source(source, &runtime());
}

#[test]
fn focus_wire_refuses_internal_and_tail_padding() {
    let table = generator::read_table("tables/scene.json");
    let focus = &table["focus_extension"];
    generator::assert_focus_layout(focus);
    for (record, location, field, expected) in [
        ("FocusMember", 1, "spare", "FocusMember: focus wire length differs"),
        ("FocusMember", 0, "spare", "focus wire offset differs"),
    ] {
        let mut focus = focus.clone();
        let record = focus["records"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["name"] == record)
            .unwrap();
        record["fields"]
            .as_array_mut()
            .unwrap()
            .insert(location, serde_json::json!([field, "u32"]));
        let refused =
            std::panic::catch_unwind(|| generator::assert_focus_layout(&focus)).unwrap_err();
        let reason = refused.downcast::<String>().unwrap();
        assert!(reason.contains(expected), "{reason}");
        println!("{reason}");
    }
}

fn header_fields(table: &mut serde_json::Value) -> &mut Vec<serde_json::Value> {
    let records = table["records"].as_array_mut().unwrap();
    let header = records.iter_mut().find(|r| r["name"] == "Header").unwrap();
    header["fields"].as_array_mut().unwrap()
}

#[test]
fn header_extent_follows_the_last_declared_field() {
    let mut table = generator::read_table("tables/scene.json");
    let header = RECORD_LAYOUTS.iter().find(|layout| layout.name == "Header").unwrap();
    let last = header.fields.last().unwrap();
    assert_eq!(Header::LENT_EXTENT, last.offset + last.width);
    header_fields(&mut table).push(serde_json::json!(["spare", "u32"]));
    let (kotlin, _) = generator::android_reader_from_source(table, &runtime());
    assert!(kotlin.contains("const val LENT_EXTENT: Int = 52"));
    assert!(kotlin.contains("const val OFFSET_SPARE: Int = 48"));
}

#[test]
fn kotlin_layout_refuses_pointer_width_fields_and_a_fourth_tier() {
    let source = generator::read_table("tables/scene.json");
    let mut fourth = source.clone();
    fourth["tiers"].as_array_mut().unwrap().push("Surface".into());
    let mut seeds = vec![(fourth, "Android requires exactly Nothing, Layer and View tiers")];
    for ty in ["usize", "*const u8"] {
        let mut pointer = source.clone();
        let fields = header_fields(&mut pointer);
        let session = fields.iter_mut().find(|field| field[0] == "session").unwrap();
        session[1] = ty.into();
        seeds.push((pointer, "Header.session"));
    }
    for (mutant, expected) in seeds {
        let refused =
            std::panic::catch_unwind(|| generator::android_reader_from_source(mutant, &runtime()))
                .unwrap_err();
        let diagnostic = refused.downcast::<String>().unwrap();
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}
