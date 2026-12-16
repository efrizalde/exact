//! Human interactive iOS Simulator discovery, selection, persistence, and launch (LLP 1199 D2).
//! Kept separate from `simulator::SimulatorPin` and `session/ios/src/pool.rs` so deterministic
//! test/verification pools and human simulator targets never interfere.

use crate::{build::resident::Publication, simulator, Failure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    path::Path,
    process::{Child, Command, Stdio},
};

const MIN_IOS_MAJOR: u32 = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanSimulator {
    pub udid: String,
    pub name: String,
    pub runtime: String,
    pub state: String,
    pub device_type: String,
}

impl HumanSimulator {
    pub fn is_booted(&self) -> bool {
        self.state == "Booted"
    }

    pub fn is_iphone(&self) -> bool {
        self.device_type.contains("iPhone") || self.name.starts_with("iPhone")
    }

    pub fn os_label(&self) -> String {
        match parse_ios_version(&self.runtime) {
            Some((maj, min, 0)) => format!("iOS {maj}.{min}"),
            Some((maj, min, patch)) => format!("iOS {maj}.{min}.{patch}"),
            None => self.runtime.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Chosen {
        device: HumanSimulator,
        matched_by_substring: bool,
    },
    Ambiguous(Vec<HumanSimulator>),
    NotFound(String),
}

/// Parse `com.apple.CoreSimulator.SimRuntime.iOS-M-N[-P]` into an integer version tuple.
pub fn parse_ios_version(runtime: &str) -> Option<(u32, u32, u32)> {
    let tail = runtime.split("SimRuntime.iOS-").nth(1)?;
    let mut parts = tail.split('-');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

fn version_key(runtime: &str) -> (u32, u32, u32) {
    parse_ios_version(runtime).unwrap_or((0, 0, 0))
}

fn cmp_human(
    a: &HumanSimulator,
    b: &HumanSimulator,
    remembered: Option<&str>,
) -> std::cmp::Ordering {
    b.is_booted()
        .cmp(&a.is_booted())
        .then_with(|| {
            (remembered == Some(b.udid.as_str())).cmp(&(remembered == Some(a.udid.as_str())))
        })
        .then_with(|| version_key(&b.runtime).cmp(&version_key(&a.runtime)))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.udid.cmp(&b.udid))
}

/// Sort candidates for interactive display: booted first, then remembered, then newest iOS, then name.
pub fn sort_candidates(
    candidates: &[HumanSimulator],
    remembered: Option<&str>,
) -> Vec<HumanSimulator> {
    let mut out = candidates.to_vec();
    out.sort_by(|a, b| cmp_human(a, b, remembered));
    out
}

/// Parse `xcrun simctl list devices available -j`, keeping eligible iOS 16+ simulators
/// while excluding pool-owned UDIDs and all `exact3-*` harness/pool devices.
pub fn parse_available_simulators(
    inventory_json: &str,
    pool_udids: &BTreeSet<String>,
) -> Result<Vec<HumanSimulator>> {
    let root: Value = serde_json::from_str(inventory_json)
        .map_err(|e| format!("simctl device inventory is not JSON: {e}"))?;
    let Some(devices) = root["devices"].as_object() else {
        return Err("simctl device inventory has no devices object".into());
    };
    let mut out = Vec::new();
    for (runtime, rows) in devices {
        let Some((major, _, _)) = parse_ios_version(runtime) else {
            continue;
        };
        if major < MIN_IOS_MAJOR {
            continue;
        }
        let Some(rows) = rows.as_array() else {
            continue;
        };
        for row in rows {
            if row.get("isAvailable").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let Some(udid) = row["udid"].as_str() else {
                continue;
            };
            let Some(name) = row["name"].as_str() else {
                continue;
            };
            if pool_udids.contains(udid) || name.starts_with("exact3-") {
                continue;
            }
            let state = row["state"].as_str().unwrap_or("Shutdown").to_string();
            let device_type = row["deviceTypeIdentifier"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            out.push(HumanSimulator {
                udid: udid.to_string(),
                name: name.to_string(),
                runtime: runtime.clone(),
                state,
                device_type,
            });
        }
    }
    out.sort_by(|a, b| cmp_human(a, b, None));
    Ok(out)
}

/// Pure simulator selection following LLP 1199 D2 precedence.
pub fn select_simulator(
    candidates: &[HumanSimulator],
    query: Option<&str>,
    installed_udids: &BTreeSet<String>,
    remembered: Option<&str>,
) -> Selection {
    if candidates.is_empty() {
        return Selection::NotFound(
            "no available iOS 16+ simulator was found; install an iOS simulator runtime in Xcode"
                .into(),
        );
    }
    if let Some(raw) = query.map(str::trim).filter(|q| !q.is_empty()) {
        if let Some(exact) = candidates.iter().find(|d| d.udid == raw) {
            return Selection::Chosen {
                device: exact.clone(),
                matched_by_substring: false,
            };
        }
        let mut exact_name: Vec<HumanSimulator> = candidates
            .iter()
            .filter(|d| d.name == raw)
            .cloned()
            .collect();
        if !exact_name.is_empty() {
            exact_name.sort_by(|a, b| cmp_human(a, b, remembered));
            return Selection::Chosen {
                device: exact_name.remove(0),
                matched_by_substring: false,
            };
        }
        let needle = raw.to_ascii_lowercase();
        let mut sub: Vec<HumanSimulator> = candidates
            .iter()
            .filter(|d| {
                d.name.to_ascii_lowercase().contains(&needle)
                    || d.udid.to_ascii_lowercase().starts_with(&needle)
            })
            .cloned()
            .collect();
        if sub.is_empty() {
            return Selection::NotFound(format!(
                "no available iOS 16+ simulator matches `{raw}`; run `xcrun simctl list devices available`"
            ));
        }
        sub.sort_by(|a, b| cmp_human(a, b, remembered));
        let distinct_names: BTreeSet<&str> = sub.iter().map(|d| d.name.as_str()).collect();
        if distinct_names.len() > 1 {
            return Selection::Ambiguous(sub);
        }
        return Selection::Chosen {
            device: sub.remove(0),
            matched_by_substring: true,
        };
    }

    let iphones: Vec<HumanSimulator> = candidates
        .iter()
        .filter(|d| d.is_iphone())
        .cloned()
        .collect();
    let pool = if iphones.is_empty() {
        candidates.to_vec()
    } else {
        iphones
    };
    let booted: Vec<HumanSimulator> = pool.iter().filter(|d| d.is_booted()).cloned().collect();
    if booted.len() == 1 {
        return Selection::Chosen {
            device: booted[0].clone(),
            matched_by_substring: false,
        };
    }
    if booted.len() > 1 {
        let with_app: Vec<HumanSimulator> = booted
            .iter()
            .filter(|d| installed_udids.contains(&d.udid))
            .cloned()
            .collect();
        if with_app.len() == 1 {
            return Selection::Chosen {
                device: with_app[0].clone(),
                matched_by_substring: false,
            };
        }
        let tie_pool = if with_app.is_empty() {
            &booted
        } else {
            &with_app
        };
        if let Some(last) = remembered {
            if let Some(found) = tie_pool.iter().find(|d| d.udid == last) {
                return Selection::Chosen {
                    device: found.clone(),
                    matched_by_substring: false,
                };
            }
        }
        return Selection::Ambiguous(sort_candidates(&booted, remembered));
    }

    // Zero booted: prefer remembered if eligible, else newest iOS Pro model, else newest available.
    if let Some(last) = remembered {
        if let Some(found) = pool.iter().find(|d| d.udid == last) {
            return Selection::Chosen {
                device: found.clone(),
                matched_by_substring: false,
            };
        }
    }
    let sorted = sort_candidates(&pool, None);
    let best = sorted
        .iter()
        .find(|d| d.device_type.ends_with("-Pro") || d.name.ends_with(" Pro"))
        .unwrap_or(&sorted[0]);
    Selection::Chosen {
        device: best.clone(),
        matched_by_substring: false,
    }
}

/// Read the app's remembered human simulator UDID from `<app>/.exact/simulator`.
pub fn read_remembered(app: &Path) -> Option<String> {
    fs::read_to_string(app.join(".exact/simulator"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Atomically persist the app's chosen human simulator UDID into `<app>/.exact/simulator`.
pub fn write_remembered(app: &Path, udid: &str) -> Result<()> {
    let dir = app.join(".exact");
    fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".simulator.tmp.{}", std::process::id()));
    let dst = dir.join("simulator");
    fs::write(&tmp, format!("{udid}\n")).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &dst).map_err(|e| format!("rename {}: {e}", dst.display()))?;
    Ok(())
}

/// Parse `<bundle-id>: <pid>` from `xcrun simctl launch` stdout.
pub fn parse_launch_pid(stdout: &str) -> Option<u32> {
    stdout.lines().rev().find_map(|line| {
        let (_, right) = line.rsplit_once(':')?;
        let pid: u32 = right.trim().parse().ok()?;
        (pid > 0).then_some(pid)
    })
}

/// Build a PID-scoped simulator log-stream predicate (never filtering on the shared `Hello` binary).
pub fn log_predicate(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => format!("processID == {pid} OR eventMessage BEGINSWITH \"Exact refused\""),
        None => "eventMessage BEGINSWITH \"Exact refused\"".to_string(),
    }
}

/// Read pool-owned simulator UDIDs from the user cache directory (`.cache/exact3/simulator-pool-v1`) if present.
pub fn read_pool_udids() -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let Some(home) = std::env::var_os("HOME") else {
        return ids;
    };
    let root = Path::new(&home).join(".cache/exact3/simulator-pool-v1");
    let Ok(entries) = fs::read_dir(root) else {
        return ids;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(id) = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            ids.insert(id.to_string());
        }
        if let Some(rows) = value.as_array() {
            for row in rows {
                if let Some(id) = row
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    ids.insert(id.to_string());
                }
            }
        }
    }
    ids
}

/// Enumerate eligible human iOS 16+ simulators on this Mac.
pub fn list_available() -> Result<Vec<HumanSimulator>> {
    if !cfg!(target_os = "macos") {
        return Err(Failure::environment(
            "iOS Simulator launches require macOS with Xcode installed",
        ));
    }
    let json = simulator::simctl(&["list", "devices", "available", "-j"])?;
    parse_available_simulators(&json, &read_pool_udids())
}

/// Check which booted candidates currently have `bundle_id` installed.
pub fn installed_on(booted: &[HumanSimulator], bundle_id: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if !cfg!(target_os = "macos") {
        return out;
    }
    for sim in booted {
        if simulator::simctl(&["get_app_container", &sim.udid, bundle_id]).is_ok() {
            out.insert(sim.udid.clone());
        }
    }
    out
}

/// Boot `sim` if shut down and bring Simulator (or Device Hub) forward unless `EXACT_SHOW_SIMULATOR=0`.
pub fn boot_and_raise(sim: &HumanSimulator) -> Result<()> {
    if !sim.is_booted() {
        if let Err(err) = simulator::simctl(&["boot", &sim.udid]) {
            if !err.to_string().contains("current state: Booted") {
                return Err(err);
            }
        }
        simulator::simctl(&["bootstatus", &sim.udid, "-b"])?;
    }
    if std::env::var_os("EXACT_SHOW_SIMULATOR").as_deref() != Some(std::ffi::OsStr::new("0")) {
        let opened = Command::new("open")
            .args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", &sim.udid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !opened {
            let _ = Command::new("open")
                .arg(format!("devices://device/open?id={}", sim.udid))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    Ok(())
}

/// Install `publication` onto `sim` and launch it in interactive live-clock mode, returning the PID.
pub fn launch_interactive(
    sim: &HumanSimulator,
    publication: &Publication,
    url: &str,
) -> Result<Option<u32>> {
    let bundle = publication
        .bundle
        .to_str()
        .ok_or("stamped bundle path is not UTF-8")?;
    simulator::simctl(&["install", &sim.udid, bundle])?;
    let stdout = simulator::simctl(&[
        "launch",
        "--terminate-running-process",
        &sim.udid,
        &publication.identifier,
        "--interactive",
        "--url",
        url,
    ])?;
    Ok(parse_launch_pid(&stdout))
}

/// Spawn a PID-scoped simulator log stream forwarding lines to stderr.
pub fn spawn_log_stream(udid: &str, pid: Option<u32>) -> Result<Child> {
    let predicate = log_predicate(pid);
    crate::tool_command("xcrun")
        .args([
            "simctl",
            "spawn",
            udid,
            "log",
            "stream",
            "--style",
            "compact",
            "--predicate",
            &predicate,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::io::stderr()))
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| Failure::environment(format!("cannot start simulator log stream: {e}")))
}

#[cfg(test)]
mod interactive_tests {
    use super::*;
    use serde_json::json;

    fn sample_inventory() -> String {
        json!({
            "devices": {
                "com.apple.CoreSimulator.SimRuntime.iOS-15-5": [
                    {"udid": "OLD-15", "name": "iPhone 13", "state": "Shutdown", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-13"}
                ],
                "com.apple.CoreSimulator.SimRuntime.iOS-17-9": [
                    {"udid": "U-17-9", "name": "iPhone 16 Pro", "state": "Shutdown", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro"}
                ],
                "com.apple.CoreSimulator.SimRuntime.iOS-17-10": [
                    {"udid": "U-17-10", "name": "iPhone 16 Pro", "state": "Shutdown", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-16-Pro"}
                ],
                "com.apple.CoreSimulator.SimRuntime.iOS-26-5": [
                    {"udid": "POOL-1", "name": "exact3-session-pool-v1-a", "state": "Booted", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"},
                    {"udid": "TOOL-1", "name": "exact3-applier-42", "state": "Booted", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"},
                    {"udid": "OWNED-RENAMED", "name": "Custom Name", "state": "Booted", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"},
                    {"udid": "U-PRO", "name": "iPhone 17 Pro", "state": "Booted", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro"},
                    {"udid": "U-AIR", "name": "iPhone 17 Air", "state": "Shutdown", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Air"}
                ],
                "com.apple.CoreSimulator.SimRuntime.tvOS-26-5": [
                    {"udid": "TV-1", "name": "Apple TV 4K", "state": "Booted", "isAvailable": true, "deviceTypeIdentifier": "com.apple.CoreSimulator.SimDeviceType.Apple-TV-4K"}
                ]
            }
        })
        .to_string()
    }

    #[test]
    fn interactive_filters_out_pool_exact3_old_ios_and_non_ios_devices() {
        let mut pool_ids = BTreeSet::new();
        pool_ids.insert("OWNED-RENAMED".to_string());
        let sims = parse_available_simulators(&sample_inventory(), &pool_ids).unwrap();
        let ids: Vec<&str> = sims.iter().map(|d| d.udid.as_str()).collect();
        assert_eq!(ids, vec!["U-PRO", "U-AIR", "U-17-10", "U-17-9"]);
    }

    #[test]
    fn interactive_selects_exact_substring_and_refuses_ambiguity() {
        let pool_ids = BTreeSet::from(["OWNED-RENAMED".to_string()]);
        let sims = parse_available_simulators(&sample_inventory(), &pool_ids).unwrap();
        let none = BTreeSet::new();

        // Exact UDID wins.
        assert_eq!(
            select_simulator(&sims, Some("U-17-9"), &none, None),
            Selection::Chosen {
                device: sims.iter().find(|d| d.udid == "U-17-9").unwrap().clone(),
                matched_by_substring: false
            }
        );
        // Substring unique match.
        assert_eq!(
            select_simulator(&sims, Some("air"), &none, None),
            Selection::Chosen {
                device: sims.iter().find(|d| d.udid == "U-AIR").unwrap().clone(),
                matched_by_substring: true
            }
        );
        // Same-name duplicate across 17.9 and 17.10 picks 17.10 (tuple ordering).
        assert_eq!(
            select_simulator(&sims, Some("16 pro"), &none, None),
            Selection::Chosen {
                device: sims.iter().find(|d| d.udid == "U-17-10").unwrap().clone(),
                matched_by_substring: true
            }
        );
        // Distinct names matching substring return Ambiguous.
        match select_simulator(&sims, Some("17"), &none, None) {
            Selection::Ambiguous(list) => assert_eq!(list.len(), 2),
            other => panic!("expected Ambiguous, got {other:?}"),
        }
        // Single booted iPhone chosen by default.
        assert_eq!(
            select_simulator(&sims, None, &none, None),
            Selection::Chosen {
                device: sims.iter().find(|d| d.udid == "U-PRO").unwrap().clone(),
                matched_by_substring: false
            }
        );
    }

    #[test]
    fn interactive_multi_booted_breaks_ties_by_install_then_remembered_else_ambiguous() {
        let sims = vec![
            HumanSimulator {
                udid: "A".into(),
                name: "iPhone 17 Pro".into(),
                runtime: "com.apple.CoreSimulator.SimRuntime.iOS-26-5".into(),
                state: "Booted".into(),
                device_type: "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro".into(),
            },
            HumanSimulator {
                udid: "B".into(),
                name: "iPhone 17 Air".into(),
                runtime: "com.apple.CoreSimulator.SimRuntime.iOS-26-5".into(),
                state: "Booted".into(),
                device_type: "com.apple.CoreSimulator.SimDeviceType.iPhone-17-Air".into(),
            },
        ];
        let empty = BTreeSet::new();
        assert!(matches!(
            select_simulator(&sims, None, &empty, None),
            Selection::Ambiguous(_)
        ));
        assert_eq!(
            select_simulator(&sims, None, &empty, Some("B")),
            Selection::Chosen {
                device: sims[1].clone(),
                matched_by_substring: false
            }
        );
        let on_a = BTreeSet::from(["A".to_string()]);
        assert_eq!(
            select_simulator(&sims, None, &on_a, Some("B")),
            Selection::Chosen {
                device: sims[0].clone(),
                matched_by_substring: false
            }
        );
    }

    #[test]
    fn interactive_persists_remembered_and_parses_launch_pid() {
        let dir = std::env::temp_dir().join(format!("exact3-sim-rem-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_remembered(&dir), None);
        write_remembered(&dir, "UDID-42").unwrap();
        assert_eq!(read_remembered(&dir).as_deref(), Some("UDID-42"));
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(
            parse_launch_pid("org.exact.skeleton.demo.development.dev-interactive: 9876\n"),
            Some(9876)
        );
        assert_eq!(parse_launch_pid("no pid"), None);
        assert_eq!(
            log_predicate(Some(9876)),
            "processID == 9876 OR eventMessage BEGINSWITH \"Exact refused\""
        );
    }
}
