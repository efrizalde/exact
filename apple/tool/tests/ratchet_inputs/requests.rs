use super::*;
use std::collections::BTreeMap;

/// The registry entries a plan's requests and sequences select.
const ENTRIES: [&str; 2] = ["_exact_links_requests", "_exact_links_transport"];
/// The URLSession module, which the registry's request entry brings.
const MODULE: &str = "swift:ExactTransport";
/// Neither fixed text session needs the engine's request crates.
const ENGINE: [&str; 2] = ["rust:exact_core_fetch", "rust:exact_core_http"];

/// The request and transport parts a product holds: each registry entry its link map keeps
/// live, counted once, and the bytes its ledger gives the module and the engine's crates.
fn parts(live: &[&[u8]], measured: &ledger::Ledger) -> BTreeMap<&'static str, u64> {
    let entries = ENTRIES
        .into_iter()
        .filter(|entry| live.contains(&entry.as_bytes()))
        .map(|entry| (entry, 1));
    let groups = ENGINE
        .into_iter()
        .chain([MODULE])
        .filter_map(|group| Some((group, *measured.get(group).filter(|&&bytes| bytes > 0)?)));
    entries.chain(groups).collect()
}

fn product_parts(product: &build::Product) -> Result<BTreeMap<&'static str, u64>> {
    let map = product_link_map(product)?;
    Ok(parts(&ledger::live_symbols(&map)?, &product.ledger))
}

/// Refuse the parts a plan without requests must not hold: `engine` adds the engine's crates.
fn no_requests(
    held: &BTreeMap<&'static str, u64>,
    engine: bool,
) -> std::result::Result<(), String> {
    let reached: Vec<_> = held
        .iter()
        .filter(|(name, _)| engine || !ENGINE.contains(name))
        .collect();
    if reached.is_empty() {
        Ok(())
    } else {
        Err(format!("hello retains request/transport parts: {reached:?}; select them only for plans that declare them"))
    }
}

#[test]
#[ignore = "prepare the device catalogues with exact-apple-tool prebuild device"]
fn hello_device_links_no_request_or_transport() -> Result<()> {
    let options = || Options {
        reference: false,
        simulator: false,
        development: false,
    };
    let source = root().join("apps/hello/app.contract");
    let hello = product_parts(&build::build_app_from(
        options(),
        "hello-request-control",
        &source,
    )?)?;
    let recorded = product_parts(&build::build_app_core_from(
        options(),
        "hello-request-record",
        &source,
    )?)?;
    eprintln!("hello: {hello:?}; on its plan's record: {recorded:?}");

    let out = root().join("target/request-ratchet/request-seed");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    std::fs::copy(root().join("apps/hello/app.json"), out.join("app.json"))
        .map_err(|e| e.to_string())?;
    let source = out.join("app.contract");
    std::fs::write(
        &source,
        "component Hello:\n  view:\n    box:\n      text \"Nested\"\n",
    )
    .map_err(|e| e.to_string())?;
    let nested = product_parts(&build::build_app_from(
        options(),
        "nested-text-request-control",
        &source,
    )?)?;
    no_requests(&nested, false)?;
    eprintln!("nested text on the general session: {nested:?}");

    std::fs::write(
        &source,
        "type Reply = {\n  value: string,\n}\n\nsource declared() -> Reply:\n  url \"https://example.test/value\"\n\ncomponent Hello:\n  resource value = declared() as shape Reply else empty()\n  view:\n    text \"Hello world\"\n",
    )
    .map_err(|e| e.to_string())?;
    let request = product_parts(&build::build_app_from(
        options(),
        "hello-request-seed",
        &source,
    )?)?;
    for selected in ["_exact_links_requests", MODULE, ENGINE[0]] {
        assert!(
            request.contains_key(selected),
            "request control is missing {selected}: {request:?}"
        );
    }
    for engine in [false, true] {
        let refusal = no_requests(&request, engine)
            .expect_err("declaring a request must retain the request part");
        assert!(refusal.contains("_exact_links_requests"), "{refusal}");
        assert_eq!(refusal.contains(ENGINE[0]), engine, "{refusal}");
    }
    eprintln!("declared-request root linked into Hello and refused: {request:?}");

    std::fs::write(
        &source,
        "component Hello\n  state playing = false\n  action start\n    playing = true\n  sequence tune when playing\n    play([], bpm=120)\n  view\n    button \"Play\" press=start\n",
    )
    .map_err(|e| e.to_string())?;
    // The iOS core engine admits no sequence, so no product selects the transport entry. A
    // plan it admits must come back here as the control for `_exact_links_transport`.
    let refusal = build::build_app_from(options(), "hello-sequence-control", &source)
        .map(|product| product.executable_bytes)
        .map_err(|error| error.to_string());
    assert!(
        refusal
            .as_ref()
            .is_err_and(|error| error.contains("sequences")),
        "a sequence product must retain the transport part; require its entry here: {refusal:?}"
    );
    eprintln!("declared sequence refused: {refusal:?}");

    no_requests(&hello, true)?;
    no_requests(&recorded, true).map_err(Into::into)
}

#[test]
fn request_parts_are_refused_by_entry_module_and_crate() {
    let live =
        |names: &[&'static str]| names.iter().map(|name| name.as_bytes()).collect::<Vec<_>>();
    let measured = |groups: &[(&str, u64)]| -> ledger::Ledger {
        groups
            .iter()
            .map(|&(group, bytes)| (group.into(), bytes))
            .collect()
    };
    let plain = parts(
        &live(&["_main"]),
        &measured(&[("rust:exact_core", 9), (MODULE, 0)]),
    );
    assert_eq!(no_requests(&plain, true), Ok(()));
    for entry in ENTRIES {
        let held = parts(&live(&["_main", entry]), &measured(&[]));
        assert!(no_requests(&held, false).unwrap_err().contains(entry));
    }
    let module = parts(&live(&["_main"]), &measured(&[(MODULE, 7)]));
    assert!(no_requests(&module, false)
        .unwrap_err()
        .contains("ExactTransport\", 7"));
    for group in ENGINE {
        let held = parts(&live(&["_main"]), &measured(&[(group, 3)]));
        assert_eq!(no_requests(&held, false), Ok(()));
        assert!(no_requests(&held, true).unwrap_err().contains(group));
    }
}
