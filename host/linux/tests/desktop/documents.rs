use exact_linux_api::documents;
use serde_json::json;
use std::fs;

fn settings() -> serde_json::Value {
    json!({
        "adapter": "fieldbook", "version": 1,
        "sources": ["listNotes", "saveNote", "removeNote", "libraryVersion", "checkpointDraft", "discardDraft"]
    })
}

#[test]
fn seeded_document_admission_checks_store_and_each_call() {
    let (source, mut plan) = super::app("fieldbook");
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let store = root.join("store.rs");
    fs::copy(source.join("store.rs"), &store).unwrap();
    let read = |spec| {
        let config = json!({"host": {"linux": {"store": spec}}});
        fs::write(root.join("app.json"), config.to_string()).unwrap();
        documents::read(root, &plan)
    };
    assert!(documents::read(root, &plan).is_err());
    for (field, bad) in [
        ("adapter", json!("other")),
        ("version", json!(2)),
        ("directory", json!("/tmp")),
        ("sources", json!(["writingStats"])),
    ] {
        let mut spec = settings();
        spec[field] = bad;
        assert!(read(spec).is_err(), "accepted {field}");
    }
    for replacement in ["saveNote", "writingStats", "exactPage"] {
        let mut spec = settings();
        spec["sources"][0] = json!(replacement);
        assert!(read(spec).is_err(), "accepted {replacement}");
    }
    let binding = read(settings()).unwrap().unwrap();
    binding.validate(&plan).unwrap();
    fs::write(&store, r#"compile_error!("never compile this source");"#).unwrap();
    assert!(read(settings()).unwrap_err().contains("toolchain"));
    fs::remove_file(store).unwrap();
    assert!(read(settings()).is_err());
    for i in 0..3 {
        let mut other = binding.clone();
        match i {
            0 => other.digest.push('0'),
            1 => other.schema.push('0'),
            _ => other.sources.clear(),
        }
        assert!(other.validate(&plan).is_err());
    }
    let index = |name| {
        plan.sources
            .iter()
            .position(|s| plan.str(s.name) == name)
            .unwrap()
    };
    let save = index("saveNote");
    plan.sources[save].ty = plan.sources[index("listNotes")].ty;
    assert!(binding.validate(&plan).is_err());
}

#[test]
fn seeded_document_packages_recheck_all_seven_calls() {
    use exact_linux_api::{encode, script, Payload, Provider};
    let (root, plan) = super::app("fieldbook");
    let compile = |src| {
        exact_js_ibex_compile::compile_module("app.ts", src)
            .unwrap()
            .bytes
    };
    let module = compile(include_str!("../../../../apps/fieldbook/writing.ts"));
    let app = script::describe(&root, &plan, false, module).unwrap();
    assert!(app.workspace.is_some());
    assert_eq!(app.provider(&plan), Provider::Documents);
    let bytes = encode(&app, &plan).unwrap();
    let open = |raw: &[u8]| script::decode_for(raw, Provider::Documents);
    let (copy, decoded) = open(&bytes).unwrap();
    assert_eq!(encode(&copy, &decoded).unwrap(), bytes);
    assert!(script::decode(&bytes).is_err());
    assert!(exact_linux_api::decode(&bytes).is_err());
    for change in 0..6 {
        let mut altered = app.clone();
        let Some(Payload::Documents(spec, bytes)) = &mut altered.payload else {
            panic!()
        };
        match change {
            0 => spec.version += 1,
            1 => spec.schema.clear(),
            2 => spec.digest.clear(),
            3 => spec.sources[1] = "writingStats".into(),
            4 => *bytes = compile("export function saveNote() { return 1 }"),
            _ => bytes.clear(),
        }
        assert!(
            open(&encode(&altered, &plan).unwrap()).is_err(),
            "accepted change {change}"
        );
    }
}
