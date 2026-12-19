#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{
    build::{self, Options},
    ledger::{self, product_link_map, UNOWNED},
    ratchets, root, Result,
};
use std::fs;

const DEVICE_PRODUCTS: &[&str] = &[
    "hello",
    "reference",
    "notes",
    "images",
    "list",
    "navigation",
];

const BYTE_BUILD_LOCK: &str = "byte-build.lock";

enum NotesBuild {
    Contended,
    BeforeBuild,
    Linked,
    BeforeRead,
    Read,
}

fn lock_byte_builds(name: &str, observe: &dyn Fn(NotesBuild)) -> Result<fs::File> {
    // The carrier byte checks also write the device Hello and Notes products.
    let directory = root().join("target/skelios");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(name))
        .map_err(|error| error.to_string())?;
    let lock_error = |error| format!("claim Apple byte product directories: {error}");
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            observe(NotesBuild::Contended);
            file.lock().map_err(lock_error)?;
        }
        Err(fs::TryLockError::Error(error)) => return Err(lock_error(error).into()),
    }
    Ok(file)
}

#[test]
#[ignore = "overlaps two real device Notes builders"]
fn a_competing_notes_build_cannot_enter_an_owned_product_directory() -> Result<()> {
    // The seeded builders share the real products only with each other.
    let _products = lock_byte_builds(BYTE_BUILD_LOCK, &|_| {})?;
    check_notes_overlap(false, false)?;
    for (owner, contender) in [(true, false), (false, true)] {
        let error = check_notes_overlap(owner, contender)
            .unwrap_err()
            .to_string();
        assert!(error.contains(NOTES_OVERLAP), "{error}");
        eprintln!("owner lock removed={owner}, contender lock removed={contender}: {error}");
    }
    Ok(())
}

const NOTES_PROBE_LOCK: &str = "byte-build-overlap.lock";
const NOTES_OVERLAP: &str = "the contender entered the Notes build before the owner's last read";

fn check_notes_overlap(unlocked_owner: bool, unlocked_contender: bool) -> Result<()> {
    use std::{
        cell::Cell,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
    };

    let (ready, wait_for_owner) = mpsc::channel();
    let (advance, wait_for_contender) = mpsc::channel();
    let owner_read = AtomicBool::new(false);
    let entered_before_read = Cell::new(false);
    let overlap = Cell::new(false);
    let contention = Cell::new(false);
    thread::scope(|scope| -> Result<()> {
        let read = &owner_read;
        let owner = scope.spawn(move || {
            check_field_submit_product(
                NOTES_PROBE_LOCK,
                &|stage| match stage {
                    NotesBuild::BeforeRead => {
                        ready.send(()).unwrap();
                        let _ = wait_for_contender.recv();
                    }
                    NotesBuild::Read => read.store(true, Ordering::Release),
                    _ => {}
                },
                unlocked_owner,
            )
        });
        let contender = wait_for_owner.recv().map(|()| {
            check_device_products(
                NOTES_PROBE_LOCK,
                Some(&|stage| match stage {
                    NotesBuild::Contended => {
                        contention.set(true);
                        advance.send(()).unwrap();
                    }
                    NotesBuild::BeforeBuild => {
                        entered_before_read.set(!owner_read.load(Ordering::Acquire));
                    }
                    NotesBuild::Linked if entered_before_read.get() => {
                        overlap.set(true);
                        advance.send(()).unwrap();
                    }
                    _ => {}
                }),
                unlocked_contender,
            )
        });
        drop(advance);
        owner.join().unwrap()?;
        contender.map_err(|_| "the owner never reached its last Notes read")?
    })?;
    if overlap.get() {
        return Err(NOTES_OVERLAP.into());
    }
    assert!(
        owner_read.load(Ordering::Acquire),
        "the owner never read the Notes map"
    );
    assert!(
        contention.get(),
        "the contender never waited on the owner's product lock"
    );
    Ok(())
}

#[test]
#[ignore = "links the default device session for a fixed text root"]
fn fixed_text_release_omits_unused_engine_links() -> Result<()> {
    let _builds = lock_byte_builds(BYTE_BUILD_LOCK, &|_| {})?;
    let product = build::build(Options {
        simulator: false,
        development: false,
        reference: false,
    })?;
    let map = product_link_map(&product)?;
    check_collection_window("hello", &product, &map)?;
    let text = build::catalogue_archive(false, "rust", "session")?;
    catalogue_engine(&archive_symbols(&text), TEXT_ENGINE)?;
    for group in [
        "exact_core_regions",
        "exact_core_route",
        "exact_core_fetch",
        "exact_layout",
        "exact_layout_flex",
        "exact_layout_grid",
    ] {
        assert_eq!(
            product.ledger.get(&format!("rust:{group}")),
            None,
            "retained {group}"
        );
    }
    ratchets::check_product("hello", &product)
}

#[test]
#[ignore = "links the current device products and checks their measured bytes"]
fn current_device_products_stay_within_their_ceilings() -> Result<()> {
    check_device_products(BYTE_BUILD_LOCK, None, false)
}

fn check_device_products(
    lock: &str,
    probe: Option<&dyn Fn(NotesBuild)>,
    unlocked: bool,
) -> Result<()> {
    let observe = probe.unwrap_or(&|_| {});
    let _builds = (!unlocked)
        .then(|| lock_byte_builds(lock, observe))
        .transpose()?;
    let mut evidence = serde_json::json!({});
    for (name, reference) in [("hello", false), ("reference", true)] {
        let product = build::build(Options {
            reference,
            simulator: false,
            development: false,
        })?;
        evidence[name] = serde_json::to_value(product).unwrap();
    }
    for (name, app) in [
        ("notes", "notes"),
        ("images", "apple-images"),
        ("list", "apple-list"),
        ("navigation", "apple-navigation"),
    ] {
        if name == "notes" {
            observe(NotesBuild::BeforeBuild);
        }
        evidence[name] = serde_json::to_value(build::build_app(
            Options {
                reference: false,
                simulator: false,
                development: false,
            },
            app,
        )?)
        .unwrap();
        if name == "notes" && probe.is_some() {
            observe(NotesBuild::Linked);
            return Ok(());
        }
    }
    let mut failures = Vec::new();
    for &app in DEVICE_PRODUCTS {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        match product_link_map(&product) {
            Ok(map) => {
                match reachability::require_no_turn_record_readers(app, &map) {
                    Ok(()) => eprintln!("{app}: device release link map has no turn-record reader"),
                    Err(error) => failures.push(error),
                }
                if let Err(error) = check_collection_window(app, &product, &map) {
                    failures.push(error.to_string());
                }
            }
            Err(error) => failures.push(format!("{app}: {error}")),
        }
        let swift = ledger::components(&product.ledger)
            .get("swift")
            .copied()
            .unwrap_or(0);
        eprintln!(
            "{app}: executable {} bytes, bundle {} bytes, Swift {swift} bytes",
            product.executable_bytes, product.bundle_bytes
        );
    }
    if let Err(error) = development_turn_record_control() {
        failures.push(error.to_string());
    }
    match ratchets::check(&mut evidence, DEVICE_PRODUCTS) {
        Ok(()) => {
            if let Err(error) = check_device_growth_seeds(&evidence) {
                failures.push(error.to_string());
            }
        }
        Err(error) => failures.push(error.to_string()),
    }
    fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
    fs::write(
        root().join("target/lane/device-ratchets.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn check_device_growth_seeds(evidence: &serde_json::Value) -> Result<()> {
    let limits: std::collections::BTreeMap<String, ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let mut seed = evidence.clone();
    let hello: build::Product = serde_json::from_value(seed["hello"].clone()).unwrap();
    let copy = hello.executable.with_extension("page-seed");
    let original = fs::copy(&hello.executable, &copy)
        .map_err(|error| format!("prepare the executable growth seed: {error}"))?;
    let page = ratchets::EXECUTABLE_PAGE;
    // Keep the seed over the ceiling after an unrecorded cut of a page or more.
    let before = original.max(limits["hello"]["executable_bytes"] - page + 1);
    let grown = (|| -> std::io::Result<u64> {
        let executable = fs::OpenOptions::new().write(true).open(&copy)?;
        executable.set_len(before + page)?;
        Ok(executable.metadata()?.len())
    })();
    let removed = fs::remove_file(copy);
    let measured = grown.map_err(|error| format!("measure the executable growth seed: {error}"))?;
    removed.map_err(|error| format!("remove the executable growth seed: {error}"))?;
    assert_eq!(measured - before, page);
    let delta = measured - original;
    seed["hello"]["executable_bytes"] = measured.into();
    seed["hello"]["bundle_bytes"] = (hello.bundle_bytes + delta).into();
    seed["hello"]["ledger"][UNOWNED] = (hello.ledger[UNOWNED] + delta).into();
    let refusal = ratchets::check(&mut seed, DEVICE_PRODUCTS)
        .unwrap_err()
        .to_string();
    let expected = format!("hello executable_bytes: measured {measured} bytes exceeds ceiling");
    assert!(refusal.contains(&expected), "{refusal}");
    eprintln!("one executable page refused: {refusal}");

    let mut seed = evidence.clone();
    let notes: build::Product = serde_json::from_value(seed["notes"].clone()).unwrap();
    let swift = ledger::components(&notes.ledger)["swift"];
    let before = swift.max(limits["notes"]["swift"].saturating_sub(ratchets::BUNDLE_PAGE));
    let measured = before + 5 * 1024;
    let delta = measured - swift;
    let transport = &mut seed["notes"]["ledger"]["swift:ExactTransport"];
    *transport = (transport.as_u64().unwrap_or(0) + delta).into();
    // Charge the seeded bytes to Swift first, using the residual to hold totals fixed.
    let residual = notes.ledger[UNOWNED];
    let shifted = residual.min(delta);
    seed["notes"]["ledger"][UNOWNED] = (residual - shifted).into();
    seed["notes"]["executable_bytes"] = (notes.executable_bytes + delta - shifted).into();
    seed["notes"]["bundle_bytes"] = (notes.bundle_bytes + delta - shifted).into();
    let refusal = ratchets::check(&mut seed, DEVICE_PRODUCTS)
        .unwrap_err()
        .to_string();
    let expected = format!("notes swift: measured {measured} bytes exceeds ceiling");
    assert!(refusal.contains(&expected), "{refusal}");
    eprintln!("5 KiB of transport Swift refused: {refusal}");
    Ok(())
}

fn check_collection_window(app: &str, product: &build::Product, map: &[u8]) -> Result<()> {
    // The native reference product has neither a generated registry nor a plan.
    let (selects_lists, has_list) = if app == "reference" {
        (false, false)
    } else {
        let directory = product
            .bundle
            .parent()
            .ok_or("product has no build directory")?;
        let path = directory.join("Links.swift");
        let registry = fs::read_to_string(&path)
            .map_err(|error| format!("read {}: {error}; rebuild the product", path.display()))?;
        let selects_lists = registry
            .lines()
            .any(|line| line.trim() == "exact_links_lists(links)");
        let bytes = fs::read(product.bundle.join("hello.plan"))
            .map_err(|error| format!("{app}: read bundled plan: {error}"))?;
        let plan = exact_plan::Plan::decode(&bytes)
            .map_err(|error| format!("{app}: decode bundled plan: {error}"))?;
        (selects_lists, exact_apple_tool::selection::reports(&plan))
    };
    let windows =
        reachability::collection_window_symbols(map).map_err(|error| format!("{app}: {error}"))?;
    eprintln!(
        "{app}: selects lists entry {selects_lists}, plan has List node {has_list}, {} live collection window symbols",
        windows.len()
    );
    let checked = reachability::require_collection_window_selection(app, selects_lists, &windows);
    // A product named under [collection_window] in the awaited table is known to fail this
    // check. Its row must leave the table in the change that makes it pass.
    let table: toml::Value = toml::from_str(include_str!("../../awaited.toml"))
        .map_err(|error| format!("read apple/awaited.toml: {error}"))?;
    let awaited = table
        .get("collection_window")
        .and_then(|rows| rows.get(app))
        .is_some();
    match (checked, awaited) {
        (Err(error), true) => {
            eprintln!("{app}: awaited: {error}");
            Ok(())
        }
        (Ok(()), true) => Err(format!(
            "{app}: the collection window check passes; remove its row from [collection_window] in apple/awaited.toml"
        )
        .into()),
        (checked, false) => Ok(checked?),
    }
}

fn development_turn_record_control() -> Result<()> {
    let control = build::build_app(
        Options {
            simulator: false,
            development: true,
            reference: false,
        },
        "notes",
    )?;
    let readers = reachability::turn_record_readers(&product_link_map(&control)?)?;
    if !readers.contains(&"_exact_clock_shown_drive") {
        return Err("Notes development link map lacks _exact_clock_shown_drive; restore the turn-record reader control".into());
    }
    eprintln!(
        "notes: device development link map retains {}",
        readers.join(", ")
    );
    Ok(())
}

#[test]
#[ignore = "links a device product with one authored field submit handler"]
fn a_single_field_product_links_its_submit_receiver() -> Result<()> {
    check_field_submit_product(BYTE_BUILD_LOCK, &|_| {}, false)
}

fn check_field_submit_product(
    lock: &str,
    observe: &dyn Fn(NotesBuild),
    unlocked: bool,
) -> Result<()> {
    let _builds = (!unlocked)
        .then(|| lock_byte_builds(lock, observe))
        .transpose()?;
    let source = root().join("target/field-submit-product/app.contract");
    std::fs::create_dir_all(source.parent().unwrap()).map_err(|error| error.to_string())?;
    std::fs::write(&source, include_str!("fields/field_submit.contract"))
        .map_err(|error| error.to_string())?;
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let product = build::build_app_from(options, "field-submit", &source)?;
    let directory = product.bundle.parent().unwrap();
    let symbols = std::fs::read_to_string(directory.join("symbols.txt"))
        .map_err(|error| error.to_string())?;
    for symbol in [
        "_exact_clock_shown_install_field_submit",
        "_exact_clock_shown_submit",
    ] {
        assert!(
            symbols
                .lines()
                .any(|line| line.contains(" T ") && line.ends_with(symbol)),
            "the single-field product must link {symbol}"
        );
    }
    let map = std::fs::read(directory.join("link.map")).map_err(|error| error.to_string())?;
    let notes = build::build_app(options, "notes")?;
    observe(NotesBuild::BeforeRead);
    let notes_map = std::fs::read(notes.bundle.parent().unwrap().join("link.map"))
        .map_err(|error| error.to_string())?;
    observe(NotesBuild::Read);
    let has_return_delegate = |map: &[u8]| -> Result<bool> {
        Ok(ledger::live_symbols(map)?.into_iter().any(|name| {
            String::from_utf8_lossy(name).contains("SessionViewC21textFieldShouldReturn")
        }))
    };
    assert!(
        has_return_delegate(&map)?,
        "the Submit product must link the UIKit delegate"
    );
    assert!(
        !has_return_delegate(&notes_map)?,
        "Notes must omit the UIKit Return delegate"
    );
    eprintln!(
        "field-submit: executable {} bytes",
        product.executable_bytes
    );
    Ok(())
}

#[test]
#[ignore = "the gate row prepares optimized host products before running this check"]
fn hello_links_no_scroll_clock_collection_or_timer() {
    // The row's preparation built these through the device wrapper snapshot. The same
    // commands find them fresh, and Cargo's records say where they are.
    let inputs = build::prebuild_host().unwrap_or_else(|error| panic!("{error}"));
    let output = std::process::Command::new(&inputs.check)
        .arg(&inputs.session)
        .arg(&inputs.development)
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "prepared input check failed: {log}"
    );
    assert_eq!(
        log.matches("unconditional image roots refused:").count(),
        1,
        "the prepared check must run exactly once: {log}"
    );
}

#[path = "ratchet_inputs/reachability.rs"]
mod reachability;

/// Only the input and image catalogues provide the captured scroll and timer entries.
const INPUT_ENTRIES: [&str; 6] = [
    "_exact_clock_shown_create_inputs",
    "_exact_clock_shown_create_styled_inputs",
    "_exact_clock_shown_scrolled",
    "_exact_clock_shown_live_clock",
    "_exact_clock_shown_deadline",
    "_exact_clock_shown_wake",
];

fn archive_symbols(archive: &std::path::Path) -> String {
    let output = std::process::Command::new("xcrun")
        .args(["llvm-nm", "-AjCU"])
        .arg(archive)
        .output()
        .expect("read symbols from the prebuilt catalogue");
    // SDK readers can refuse compiler builtins in newer bitcode. The native object must
    // still provide the link registry.
    String::from_utf8(output.stdout).unwrap()
}

fn input_entries(symbols: &str) -> Vec<&'static str> {
    INPUT_ENTRIES
        .into_iter()
        .filter(|entry| {
            symbols
                .lines()
                .any(|line| line.ends_with(&format!(": {entry}")))
        })
        .collect()
}

/// The text root accepts one literal. Every other archive can run dynamic plans.
const EVERY_LINK_ENGINE: &str = "true, true, true, 4294967295";

const TEXT_ENGINE: &str = "false, false, false, 0";

/// The fixed entry or registry and its engine must come from the same object.
fn catalogue_engine(symbols: &str, engine: &str) -> std::result::Result<(), String> {
    let entry = if engine == TEXT_ENGINE {
        ": _exact_session_create"
    } else {
        ": _exact_links_create"
    };
    let registry: Vec<_> = symbols
        .lines()
        .filter_map(|line| line.strip_suffix(entry))
        .collect();
    let engines = input_check::engines(symbols);
    let elsewhere = symbols.lines().any(|line| {
        line.contains("<exact_core_engine::CoreEngine<")
            && !registry.iter().any(|object| line.starts_with(object))
    });
    if registry.len() == 1 && !elsewhere && engines.iter().eq([&engine]) {
        Ok(())
    } else {
        Err(format!(
            "expected the engine CoreEngine<{engine}> alone in the one link registry object, found {engines:?} beside registries {registry:?}"
        ))
    }
}

#[test]
#[ignore = "the gate row prepares the device catalogues before running this check"]
fn only_a_catalogue_for_lists_and_timers_exports_their_entries() {
    let text = build::catalogue_archive(false, "rust", "session").unwrap();
    let directory = text.ancestors().nth(4).unwrap();
    let triple = text.ancestors().nth(2).unwrap().file_name().unwrap();
    let mut count = 0;
    let mut failures = Vec::new();
    for entry in directory.read_dir().unwrap().map(|entry| entry.unwrap()) {
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        for archive in entry
            .path()
            .join(triple)
            .join("release")
            .read_dir()
            .unwrap()
        {
            let archive = archive.unwrap().path();
            if archive.extension().is_none_or(|extension| extension != "a") {
                continue;
            }
            count += 1;
            let name = archive.file_stem().unwrap().to_str().unwrap();
            let expected = match name {
                "libexact_apple_session" | "libexact_apple_transport" => &INPUT_ENTRIES[..0],
                "libexact_apple_shown" | "libexact_apple_images_shown" => &INPUT_ENTRIES[..3],
                "libexact_apple_images"
                | "libexact_apple_inputs"
                | "libexact_apple_image_reports"
                | "libexact_apple_vectors" => &INPUT_ENTRIES[..],
                _ => {
                    failures.push(format!(
                        "{}: declare the archive's expected roots",
                        archive.display()
                    ));
                    continue;
                }
            };
            let symbols = archive_symbols(&archive);
            let (chosen, other) = if archive == text {
                (TEXT_ENGINE, EVERY_LINK_ENGINE)
            } else {
                (EVERY_LINK_ENGINE, TEXT_ENGINE)
            };
            if let Err(error) = catalogue_engine(&symbols, chosen) {
                failures.push(format!("{}: {error}", archive.display()));
            }
            let roots = input_entries(&symbols);
            if roots != expected {
                failures.push(format!(
                    "{}: expected {expected:?}, found {roots:?}",
                    archive.display()
                ));
            }
            let seed = format!("{symbols}\nseed.o: <exact_core_engine::CoreEngine<{other}>>::open");
            if !catalogue_engine(&seed, chosen).is_err_and(|error| error.contains(other)) {
                failures.push(format!("{} accepted an extra engine", archive.display()));
            }
            if catalogue_engine(&symbols, other).is_ok() {
                failures.push(format!("{} accepted a different engine", archive.display()));
            }
        }
    }
    assert_eq!(count, 50, "{failures:#?}");
    assert!(failures.is_empty(), "{failures:#?}");
    eprintln!(
        "{count} Apple catalogue objects each define the one engine; refused both seeds on each"
    );
}

// input-check runs the catalogue check on Cargo's archives; this crate runs its unit tests.
#[allow(dead_code)]
#[path = "ratchet_inputs/catalogue.rs"]
mod catalogue;

#[path = "ratchet_inputs/check.rs"]
pub mod input_check;

#[path = "ratchet_inputs/requests.rs"]
mod requests;
