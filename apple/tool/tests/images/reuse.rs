use super::*;
use std::path::Path;

const SWIFT: &[&str] = &["apple/tool/tests/images/ImageReuse.swift"];

#[test]
#[ignore = "reads app files through the UIKit image loader on a simulator"]
fn image_loader_confines_app_files_and_reads_replacements() -> Result<()> {
    let name = format!("image-files-{}", std::process::id());
    let mut device = Simulator::named(&name)?;
    for (build, development) in [("development", true), ("release", false)] {
        let out = root().join("target").join(&name).join(build);
        let product = loader_product(&out, development, SWIFT)?;
        device.install(&product)?;
        check_app_files(&mut device, &product)?;
    }
    device.delete()
}

fn check_app_files(device: &mut Simulator, product: &build::Product) -> Result<()> {
    let report = device.documents(product)?.join("image-reuse.json");
    let row = launch(device, product, &report, ["local", "control", "app-files"])?;
    assert_eq!(row["appFiles"], true, "{row}");
    Ok(())
}

#[test]
#[ignore = "counts same-turn remote image requests in an owned UIKit simulator"]
fn image_loader_keeps_same_turn_demands_on_one_request() -> Result<()> {
    let name = format!("image-same-turn-{}", std::process::id());
    let mut device = Simulator::named(&name)?;
    let result = same_turn(&mut device, &root().join("target").join(name));
    let deleted = device.delete();
    result?;
    deleted
}

pub(super) fn same_turn(device: &mut Simulator, out: &Path) -> Result<()> {
    let server = network::Server::for_reuse();
    for (build, development) in [("development", true), ("release", false)] {
        let product = loader_product(&out.join(build), development, SWIFT)?;
        device.install(&product)?;
        let report = device.documents(&product)?.join("image-reuse.json");
        for seed in ["control", "image-cancels-in-turn"] {
            if !development && seed != "control" {
                continue;
            }
            let prefix = format!("/reuse/same-turn/{build}/{seed}");
            let origin = format!("{}{prefix}", server.base);
            let row = launch(device, &product, &report, [&origin, seed, "same-turn"])?;
            assert_eq!(row["settled"], 22, "{row}");
            assert_eq!(row["cancelledDeliveries"], 0, "{row}");
            let counts = server.counts.lock().unwrap();
            let mut wrong = Vec::new();
            for (leg, count) in [("direct", 1), ("list-2", 2), ("list-20", 20)] {
                let requests: Vec<_> = (0..count)
                    .map(|i| counts[&format!("{prefix}/{leg}/{i}")])
                    .collect();
                eprintln!(
                    "{build}/{seed}/{leg} requests={requests:?} {}",
                    row["elapsedMs"]
                );
                if requests != vec![1; count] {
                    wrong.push(leg);
                }
            }
            if seed == "control" {
                assert!(wrong.is_empty(), "duplicate requests in {wrong:?}");
            } else {
                assert_eq!(wrong, ["direct", "list-2", "list-20"], "{seed} escaped");
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "measures decoded backing and peak residence in a private simulator app"]
fn image_loader_measures_one_screen_away_and_back() -> Result<()> {
    let name = format!("image-screens-{}", std::process::id());
    let product = loader_product(&root().join("target").join(&name), true, SWIFT)?;
    let mut device = Simulator::named(&name)?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        screen_profiles(
            &mut device,
            &product,
            &network::Server::for_reuse(),
            "development",
        )
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn screen_profiles(
    device: &mut Simulator,
    product: &build::Product,
    server: &network::Server,
    build: &str,
) -> Result<()> {
    let report = device.documents(product)?.join("image-reuse.json");
    for (screen, retained) in [("large-screen", 0), ("small-screen", 2)] {
        let prefix = format!("/reuse/{build}/{screen}");
        let origin = format!("{}{prefix}", server.base);
        let row = launch(device, product, &report, [&origin, "control", screen])?;
        assert!(row.get("error").is_none(), "{screen}: {row}");
        let counts = server.counts.lock().unwrap();
        let requests: Vec<_> = (0..4)
            .map(|tile| counts[&format!("{prefix}/{tile}")])
            .collect();
        eprintln!("{prefix}: requests={requests:?} {row}");
        assert_eq!(requests, [1; 4], "{screen} fetched a retained image: {row}");
        assert_eq!(row["decodedLimit"], 32 * 1024 * 1024);
        assert_eq!(row["retained"], retained);
        assert!(row["peakResidentBytes"].as_u64().unwrap() > 0);
        if build == "development" {
            assert_eq!(row["returnDecodes"], 2 - retained);
        }
    }
    Ok(())
}

#[test]
#[ignore = "scrolls real UIKit image views against a loopback server on a private simulator"]
fn image_loader_reuses_delivered_bytes_after_decoded_eviction_and_expiry() -> Result<()> {
    let name = format!("image-reuse-{}", std::process::id());
    let mut device = Simulator::named(&name)?;
    let result = check(&mut device, &root().join("target").join(name));
    let deleted = device.delete();
    result?;
    deleted
}

pub(super) fn check(device: &mut Simulator, out: &Path) -> Result<()> {
    let server = network::Server::for_reuse();
    for (build, development) in [("development", true), ("release", false)] {
        let product = loader_product(&out.join(build), development, SWIFT)?;
        device.install(&product)?;
        let report = device.documents(&product)?.join("image-reuse.json");
        check_app_files(device, &product)?;
        let prefix = format!("/reuse/{build}/control");
        let origin = format!("{}{prefix}", server.base);
        let rows = launch(device, &product, &report, [&origin, "control", "revisit"])?;
        assert!(rows.get("error").is_none(), "{build}: {rows}");
        let repeats = revisit_counts(&server, &prefix, &rows, development);
        assert!(repeats.values().all(|&n| n == 0), "{build}: {repeats:?}");

        eprintln!("{build} disk: {}", rows["disk"]);
        assert_eq!(rows["disk"]["memoryCapacity"], 0);
        assert_eq!(rows["disk"]["storedKiB"]["1024"], true);
        // LLP 1240.003 D2: ImageDiskCache stores >4 MiB assets (removing URLCache's 5% entry cap!).
        assert_eq!(rows["disk"]["storedKiB"]["4096"], true);
        {
            let counts = server.counts.lock().unwrap();
            assert_eq!(counts[&format!("{prefix}/corrupt")], 2);
            assert_eq!(counts[&format!("{prefix}/abort")], 3);
        }
        eprintln!("{build}: corrupt image requested twice; aborted request settled no view");

        let row = launch(device, &product, &report, [&origin, "control", "cold"])?;
        assert!(row.get("error").is_none(), "{build} cold: {row}");
        {
            let counts = server.counts.lock().unwrap();
            let fresh = counts[&format!("{prefix}/fresh-control/0")];
            let expired = counts[&format!("{prefix}/expired/0")];
            eprintln!(
                "{build} cold: fresh row has {fresh} and expired row has {expired} total requests"
            );
            assert_eq!(fresh, 1, "{build}: cold launch must reuse a fresh image");
            assert_eq!(
                expired, 2,
                "{build}: cold launch must request an expired image"
            );
        }

        if development {
            let seed = "image-forgets-delivery";
            let prefix = format!("/reuse/{build}/{seed}");
            let origin = format!("{}{prefix}", server.base);
            let rows = launch(device, &product, &report, [&origin, seed, "revisit"])?;
            assert!(rows.get("error").is_none(), "{seed}: {rows}");
            let repeats = revisit_counts(&server, &prefix, &rows, development);
            assert_eq!(repeats["fresh-control"], 0);
            assert_eq!(repeats["expired"], 2, "{seed} escaped: {repeats:?}");
            assert_eq!(repeats["wide"], 16, "{seed} escaped: {repeats:?}");
            eprintln!("{seed} refused: expired images were requested again at both sizes");

            let seed = "image-remembers-unaccepted";
            for (leg, endpoint, diagnostic, expected_requests) in [
                ("refusal", "corrupt", "refused bytes were reused", 2usize),
                ("abort", "abort", "a cancelled load settled", 1usize),
            ] {
                let prefix = format!("/reuse/development/{seed}/{leg}");
                let origin = format!("{}{prefix}", server.base);
                let row = launch(device, &product, &report, [&origin, seed, leg])?;
                if leg == "abort" {
                    assert!(row["error"].as_str().unwrap().contains(diagnostic), "{row}");
                    assert_eq!(
                        server.counts.lock().unwrap()[&format!("{prefix}/{endpoint}")],
                        expected_requests
                    );
                } else {
                    // With post-decode disk persistence, corrupt bytes never enter ImageDiskCache,
                    // so retry always re-fetches even if deliveredInSession was seeded early.
                    assert_eq!(
                        server.counts.lock().unwrap()[&format!("{prefix}/{endpoint}")],
                        expected_requests
                    );
                }
                eprintln!("{seed} checked ({leg}): {diagnostic}");
            }
        }
        screen_profiles(device, &product, &server, build)?;
    }
    Ok(())
}

fn launch(
    device: &mut Simulator,
    product: &build::Product,
    report: &Path,
    args: [&str; 3],
) -> Result<Value> {
    if report.exists() {
        fs::remove_file(report).unwrap();
    }
    let pid = device.start(product, &args)?;
    image_report(device, pid, report, args[1])
}

fn revisit_counts(
    server: &network::Server,
    prefix: &str,
    rows: &Value,
    development: bool,
) -> BTreeMap<&'static str, usize> {
    let counts = server.counts.lock().unwrap();
    [
        ("fresh-control", 2),
        ("fresh", 2),
        ("expired", 2),
        ("wide", 16),
    ]
    .into_iter()
    .map(|(leg, returning)| {
        let route = format!("{prefix}/{leg}");
        let requests: Vec<_> = (0..=returning)
            .map(|i| counts.get(&format!("{route}/{i}")).copied().unwrap_or(0))
            .collect();
        let row = &rows[leg];
        eprintln!("{prefix} {leg}: requests={requests:?} {row}");
        assert!(requests.iter().all(|&n| n >= 1), "{route}: {requests:?}");
        assert!(row["diskBytes"].as_u64().unwrap() > 0, "{route}: {row}");
        if development {
            assert_eq!(row["returnDecodes"], returning, "{route}: {row}");
        }
        if leg.starts_with("fresh") {
            assert!(row["elapsedMs"].as_f64().unwrap() < 1000., "{row}");
        } else {
            assert!(row["returnAfterMs"].as_f64().unwrap() >= 1400., "{row}");
        }
        (leg, requests.into_iter().map(|n| n - 1).sum())
    })
    .collect()
}
