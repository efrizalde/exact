//! The paged list and the debounce on UIKit (`apps/apple-list`): exact3's list asks for each
//! page at the offset a hand-built UITableView asks at, over a scripted drag and fling, and
//! neither asks twice; the debounce's one wake asks once on the machine's clock; closing the
//! search disarms it; an idle app arms no timer and wakes nothing for five seconds.
#[path = "hourly/mod.rs"]
mod hourly;
#[cfg(target_os = "macos")]
#[path = "list/measurement.rs"]
mod measurement;
#[allow(dead_code)]
#[path = "carrier/server.rs"]
mod server;
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use serde_json::{json, Value};
use std::fs;

#[test]
#[ignore = "reads the first list revision on an iOS simulator"]
fn first_list_revision_covers_the_viewport() -> Result<()> {
    let product = build::build_app_core_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "initial-list",
        &root().join("apple/tool/tests/list/initial.contract"),
    )?;
    let mut device = Simulator::named(&format!("initial-list-{}", std::process::id()))?;
    device.install(&product)?;
    let (tree, pid) = device.launch(&product, "initial-list.json", &[])?;
    device.stop(pid)?;
    device.delete()?;
    let session = &tree["sessions"][0];
    assert_eq!(session["revision"], 1);
    let nodes = session["nodes"].as_array().unwrap();
    let has_row = |i: usize| {
        nodes
            .iter()
            .any(|node| node["sceneFrame"] == json!([0, i * 44, 390, 44]))
    };
    for i in 0..844_usize.div_ceil(44) {
        assert!(has_row(i), "missing row {i} at {} pt", i * 44);
    }
    assert!(!has_row(399), "mounted the entire list");
    Ok(())
}

fn release_list_without_the_suite_asks_for_its_first_page() -> Result<()> {
    let mut http = server::Server::new();
    let source = root().join(format!(
        "target/paged-list/live-source-{}",
        std::process::id()
    ));
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    let fixture = root().join("apps/apple-list");
    fs::copy(fixture.join("app.json"), source.join("app.json"))
        .map_err(|error| error.to_string())?;
    if !source.join("data").exists() {
        std::os::unix::fs::symlink(fixture.join("data"), source.join("data"))
            .map_err(|error| error.to_string())?;
    }
    let authored = fs::read_to_string(fixture.join("app.contract")).map_err(|e| e.to_string())?;
    let page = "https://list.example/rows/{n}";
    assert_eq!(authored.matches(page).count(), 1);
    let path = source.join("app.contract");
    fs::write(
        &path,
        authored.replace(page, &format!("{}/rows/{{n}}", http.origin)),
    )
    .map_err(|e| e.to_string())?;
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "apple-list-loopback",
        &path,
    )?;
    let ordinary = build::product_directory("simulator-apple-list-release");
    assert_ne!(
        product.bundle.parent(),
        Some(ordinary.as_path()),
        "the loopback list probe shares the ordinary release directory"
    );
    let mut device = Simulator::named_for_automation(&format!("list-live-{}", std::process::id()))?;
    device.install(&product)?;
    let pid = device.start(&product, &[])?;
    let mut request = http.accept("/rows/1");
    let page = fs::read(fixture.join("data/page-1.json")).map_err(|e| e.to_string())?;
    server::Server::answer(&mut request, 200, &page);
    assert_eq!(http.received.len(), 1);
    assert_eq!(http.received[0]["method"], "GET");
    eprintln!("release list without --list-suite: GET /rows/1");
    device.stop(pid)?;
    device.delete()
}

#[test]
#[ignore = "builds the list fixture and runs it on a dedicated simulator"]
fn the_list_asks_where_a_hand_built_table_asks_and_the_wake_is_one_timer() -> Result<()> {
    hourly::catalogue(true)?;
    release_list_without_the_suite_asks_for_its_first_page()?;
    let options = Options {
        simulator: true,
        development: true,
        reference: false,
    };
    let development = build::build_app(options, "apple-list")?;
    let release = build::build_app(
        Options {
            development: false,
            ..options
        },
        "apple-list",
    )?;
    let mut device = Simulator::named(&format!("paged-list-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        let out = root().join("target/paged-list");
        fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        // Each seed mutates one behaviour the boundary claims; the check must name it.
        for (product, seed, refusal) in [
            (&release, "release-control", ""),
            (&development, "control", ""),
            (&development, "reports-reset-offset", "the edge fired"),
            (&development, "reports-only-at-end", "page 2 asked at"),
            (
                &development,
                "keeps-wake",
                "a wake armed after the search closed",
            ),
        ] {
            if refusal.is_empty() {
                device.install(product)?;
            }
            let report = device.documents(product)?.join("list.json");
            let _ = fs::remove_file(&report);
            let pid = device.start(product, &["--list-suite", "--applier-seed", seed])?;
            let row = device.tree(product, "list.json", pid)?;
            device.stop(pid)?;
            fs::write(
                out.join(format!("{seed}.json")),
                serde_json::to_vec_pretty(&row).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            let failures: Vec<String> = row["failures"]
                .as_array()
                .ok_or("the report has no failures")?
                .iter()
                .map(|f| f.as_str().unwrap_or_default().to_string())
                .collect();
            eprintln!("{seed}: {failures:?}\n  {row}");
            if seed == "keeps-wake" {
                assert_eq!(
                    row["closeWakeArmed"], true,
                    "the Close turn retained the timer"
                );
                assert_eq!(
                    row["closeWakeArmedAfterStall"], false,
                    "the separately posted sample missed the timer"
                );
            }
            if refusal.is_empty() {
                assert!(failures.is_empty(), "control: {failures:#?}");
            } else {
                assert!(
                    failures.iter().any(|f| f.starts_with(refusal)),
                    "seed {seed} escaped: {failures:#?}"
                );
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

#[path = "list/scroll_generation.rs"]
mod scroll_generation;

#[path = "list/window_work.rs"]
mod window_work;

#[path = "list/flick.rs"]
mod flick;

#[path = "list/row_recycle.rs"]
mod row_recycle;
