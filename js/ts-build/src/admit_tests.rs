#[test]
fn seeded_intl_static_global_member_is_a_reference() {
    assert!(
        super::Bundle::new("globalThis.Intl.DateTimeFormat().format(1)")
            .intl()
            .0
    );
    assert!(!super::Bundle::new("const obj = {}; obj.Intl;").intl().0);
}

#[test]
fn formatted_export_range_counts_bytes_and_preserves_alias_order() {
    let prefix = "const café = 3;\nconst scale = 5;\n";
    let clause = "export { scale as zeta, café as alpha };";
    let suffix = "\n/*! licence */\n";
    let bundle = super::format_exports(format!(
        "{prefix}export {{\n  scale as zeta,\n  café as alpha\n}};{suffix}"
    ))
    .unwrap();
    assert_eq!(&*bundle, format!("{prefix}{clause}{suffix}"));
    let export = bundle.export().unwrap();
    assert_eq!(export.range, prefix.len()..prefix.len() + clause.len());
    assert_eq!(
        export.bindings,
        [
            ("zeta".into(), "scale".into()),
            ("alpha".into(), "café".into())
        ]
    );
}

#[test]
fn seeded_export_range_must_name_the_only_real_clause() {
    let clause = "export { f };";
    let source = format!("const f = () => `\n{clause}\n`;\n{clause}\n/*!\n{clause}\n*/");
    let ranges: Vec<_> = source
        .match_indices(clause)
        .map(|(i, s)| i..i + s.len())
        .collect();
    assert!(super::BundleSource::verify(source.clone(), Some(ranges[1].clone())).is_ok());
    for bad in [
        ranges[0].clone(),
        ranges[2].clone(),
        ranges[1].start + 1..ranges[1].end,
        0..source.len() + 1,
    ] {
        let err = super::BundleSource::verify(source.clone(), Some(bad)).unwrap_err();
        assert_eq!(err.code(), "contract-ts-bundle");
        assert!(err.message.contains("must name the parsed export clause"));
    }
}

#[test]
fn admission_refusal_maps_back_to_source_location_and_hints_dynamic_indexing() {
    let bundle = "export function pick(k) {\n  return map[k];\n}\n";
    // Line 0 -> app.ts:1:1, Line 1 -> app.ts:5:10 (source 0, line delta +4 -> line 5, col 10)
    // VLQ: line 0 = AAAA (0,0,0,0); line 1 = AAIA (0,0,+4,0) -> line 5, col 1
    let map = r#"{"version":3,"sources":["app.ts"],"names":[],"mappings":"AAAA;AAIA"}"#;
    let err =
        super::admit_bundle_with_origins(bundle, map, &["app.ts"], Default::default()).unwrap_err();
    assert_eq!(err.code(), "contract-ts-admission");
    let loc = err.location.as_ref().expect("source-mapped location");
    assert_eq!(loc.file, std::path::Path::new("app.ts"));
    assert_eq!(loc.line, 5);
    assert!(
        err.to_string().contains("app.ts:5:1") && err.to_string().contains("Map.get"),
        "{err}"
    );
}

#[test]
fn local_browser_names_are_not_host_access() {
    let map = r#"{"version":3,"sources":["app.ts"],"names":[],"mappings":"AAAA"}"#;
    let admit =
        |src: &str| super::admit_bundle_with_origins(src, map, &["app.ts"], Default::default());
    let local =
        "function label(parent, content) { const self = content; const top = self; return { parent, top }; }";
    assert_eq!(admit(local).unwrap().0, local);
    let mixed = format!("{local} function outside() {{ return parent; }}");
    assert!(admit(&mixed).unwrap_err().message.contains("parent"));
    assert!(admit("function part(parent) { return parent;").is_err());
}

#[path = "sdk_refusals_tests.rs"]
mod sdk;
