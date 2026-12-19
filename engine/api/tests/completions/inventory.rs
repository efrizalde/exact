use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[path = "receivers.rs"]
pub mod receivers;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub configuration: BTreeMap<String, Vec<String>>,
    pub family: BTreeMap<String, usize>,
    pub row: Vec<Row>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub family: String,
    pub kind: String,
    pub protocol: Vec<String>,
    pub configuration: Vec<String>,
    #[serde(default)]
    pub via: Vec<String>,
    pub compares: Compares,
    pub in_turn: String,
    pub status: String,
    pub interim: String,
    pub evidence: String,
    pub scope: String,
    pub finding: Vec<String>,
    #[serde(default)]
    pub explorer: Vec<String>,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compares {
    pub session: bool,
    pub generation: bool,
    pub owner: bool,
}
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
pub fn load() -> Inventory {
    let text = std::fs::read_to_string(root().join("engine/api/tables/completions.toml"))
        .expect("declare every completion family in engine/api/tables/completions.toml");
    toml::from_str(&text).expect("completion table follows its closed schema")
}

pub fn verify(table: &Inventory) -> Vec<String> {
    let flags = ["exact_typography", "exact_native", "exact_canvas_draw"];
    let expected: BTreeMap<_, _> = (0..1 << flags.len())
        .map(|mask| {
            let selected: Vec<_> = flags
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, flag)| flag.to_string())
                .collect();
            let name = if selected.is_empty() {
                "default".into()
            } else {
                selected.join("+")
            };
            (name, selected)
        })
        .collect();
    let paths = receivers::current();
    let configuration = receivers::configuration();
    let known: toml::Value =
        toml::from_str(&std::fs::read_to_string(root().join("explore-engine/known.toml")).unwrap())
            .unwrap();
    let mut errors = vec![];
    if table.configuration != expected {
        errors.push("enumerate combinations of typography, native and Canvas 2D with their actual build flags".into());
    }
    let mut ids = BTreeSet::new();
    let mut covered = BTreeSet::new();
    for row in &table.row {
        let mut require = |ok: bool, why: &str| {
            if !ok {
                errors.push(format!("{}: {why}", row.id));
            }
        };
        require(ids.insert(&row.id), "duplicate row");
        require(table.family.contains_key(&row.family), "unknown family");
        covered.insert(row.family.clone());
        require(
            [
                "one-shot reply",
                "subscription",
                "clock",
                "host fact",
                "input",
                "input policy",
                "update control",
                "durable receiver",
                "executor reply",
                "native view",
                "browser event",
                "browser reply",
            ]
            .contains(&row.kind.as_str()),
            "unknown receiving kind",
        );
        require(
            ["carried", "interface", "refused", "absent"].contains(&row.status.as_str()),
            "unknown status",
        );
        require(
            ["exclusive borrow", "queued", "unavailable"].contains(&row.in_turn.as_str()),
            "state the in-turn contract",
        );
        require(
            !row.evidence.is_empty() && !row.scope.is_empty(),
            "name code evidence and the scope",
        );
        let present = matches!(row.status.as_str(), "carried" | "interface");
        require(
            present == !(row.protocol.is_empty() && row.via.is_empty()),
            "present protocols need paths; absent protocols must not claim one",
        );
        require(
            !row.configuration.is_empty(),
            "name the row's configurations",
        );
        let unique: BTreeSet<_> = row.configuration.iter().collect();
        require(
            unique.len() == row.configuration.len(),
            "duplicate configuration",
        );
        for name in &row.configuration {
            require(
                table.configuration.contains_key(name),
                &format!("unknown configuration {name}"),
            );
        }
        for finding in &row.explorer {
            let regression = root()
                .join("explore-engine/tests/regression")
                .join(format!("{finding}.schedule"));
            require(
                regression.is_file()
                    || known["finding"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|r| r["name"].as_str() == Some(finding)),
                "name an existing explorer finding or regression",
            );
        }
        require(
            !row.interim.is_empty(),
            "name the interim engine's coverage",
        );
        require(
            row.status != "refused" || row.scope.contains("M3"),
            "a named refusal needs its milestone",
        );
        require(
            present || !(row.compares.session || row.compares.generation || row.compares.owner),
            "an absent protocol compares no identity",
        );
    }
    errors.extend(receivers::compare(table, configuration, &paths));
    let expected: BTreeSet<_> = [
        "Q", "A", "M", "C", "F", "B", "E", "D", "Y", "X", "N", "V", "J",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if covered != expected || table.family.keys().cloned().collect::<BTreeSet<_>>() != expected {
        errors.push("cover exactly the thirteen inventoried families".into());
    }
    if table.family.values().sum::<usize>() != 2379 {
        errors.push("inventory must total 2379 sites".into());
    }
    let source =
        std::fs::read_to_string(root().join("llp/1177.008-the-budget-for-the-edges.research.md"))
            .unwrap();
    let total = source
        .lines()
        .find(|line| line.starts_with("| **Total** |"))
        .expect("the inventory publishes per-family totals");
    let columns: Vec<_> = total.split('|').map(str::trim).collect();
    for (i, family) in [
        "Q", "A", "M", "C", "F", "B", "E", "D", "Y", "X", "N", "V", "J",
    ]
    .iter()
    .enumerate()
    {
        if table.family.get(*family).copied() != columns[i + 2].parse().ok() {
            errors.push(format!(
                "{family}: sites differ from the inventory's own total"
            ));
        }
        // Mixed kinds are explicit in §3.1 and its qualifications. Removing just a stream
        // or presence row must fail even when the family still has a one-shot row.
        let kinds: &[&str] = match *family {
            "Q" => &["one-shot reply", "subscription"],
            "A" => &["subscription"],
            "M" => &["subscription", "one-shot reply", "native view"],
            "C" => &["clock"],
            "F" => &["host fact"],
            "B" => &["subscription", "input"],
            "E" => &["input"],
            "D" => &["update control"],
            "Y" => &["durable receiver"],
            "X" => &["executor reply", "subscription"],
            "N" => &["native view"],
            "V" => &["browser event", "subscription"],
            "J" => &["browser reply"],
            _ => unreachable!(),
        };
        for kind in kinds {
            if !table
                .row
                .iter()
                .any(|r| r.family == *family && r.kind == *kind)
            {
                errors.push(format!("{family}: missing receiving kind {kind}"));
            }
        }
    }
    errors
}

pub fn summary(table: &Inventory) -> String {
    let mut statuses = BTreeMap::<&str, usize>::new();
    let (mut session, mut generation, mut owner) = (0, 0, 0);
    for row in &table.row {
        *statuses.entry(&row.status).or_default() += 1;
        if row.status == "carried" {
            session += usize::from(row.compares.session);
            generation += usize::from(row.compares.generation);
            owner += usize::from(row.compares.owner);
        }
    }
    // Mixed families are indivisible in the source inventory. Never apportion their sites
    // to a supported subset, and never count a family twice when it has several protocols.
    let sites: usize = table
        .family
        .iter()
        .filter(|(f, _)| {
            table.row.iter().filter(|r| &r.family == *f).all(|r| {
                r.status == "carried"
                    && r.compares.session
                    && r.compares.generation
                    && r.compares.owner
            })
        })
        .map(|(_, sites)| sites)
        .sum();
    let findings: usize = table.row.iter().map(|r| r.finding.len()).sum();
    let native_findings: usize = table
        .row
        .iter()
        .filter(|r| r.id.starts_with("e-native-"))
        .map(|r| r.finding.len())
        .sum();
    format!(
        "findings={findings} native={native_findings}; rows={} carried={} interface={} refused={} absent={}; carried compares session={session} generation={generation} owner={owner}; fully compared carried families cover {sites}/2379 sites",
        table.row.len(),
        statuses.get("carried").unwrap_or(&0),
        statuses.get("interface").unwrap_or(&0),
        statuses.get("refused").unwrap_or(&0),
        statuses.get("absent").unwrap_or(&0)
    )
}

#[test]
fn completion_inventory() {
    let table = load();
    let errors = verify(&table);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn completion_inventory_compiles_each_selected_configuration() {
    let table = load();
    let source = std::fs::read_to_string(root().join("engine/api/src/lib.rs")).unwrap();
    let configurations = receivers::configured(&table, &source, "inventory");
    let mut union = BTreeSet::new();
    for (name, found) in &configurations {
        let errors = receivers::compare(&table, name, found);
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        union.extend(found.iter().cloned());
        println!(
            "{name}: {} receivers, each with exactly one row",
            found.len()
        );
    }
    for row in table.row.iter().filter(|row| {
        row.configuration
            .iter()
            .any(|name| configurations.contains_key(name))
    }) {
        for receiver in row.protocol.iter().chain(&row.via) {
            assert!(
                union.contains(receiver),
                "{}: {receiver} exists in no host configuration",
                row.id
            );
        }
    }
    println!("{}", summary(&table));
    for row in &table.row {
        println!(
            "{} {} {}: {:?}; S/G/O={}/{}/{}; interim={}; findings={:?}",
            row.id,
            row.family,
            row.status,
            row.protocol,
            row.compares.session,
            row.compares.generation,
            row.compares.owner,
            row.interim,
            row.finding
        );
    }
}

#[test]
fn seeded_missing_family_and_renamed_protocol_are_refused() {
    let table = load();
    let mut missing = table.clone();
    missing.row.retain(|r| r.family != "Y");
    assert!(verify(&missing).iter().any(|e| e.contains("thirteen")));
    let mut mixed = table.clone();
    mixed.row.retain(|r| r.id != "q-stream");
    assert!(
        verify(&mixed)
            .iter()
            .any(|e| e.contains("missing receiving kind subscription"))
    );
    let mut renamed = table.clone();
    renamed
        .row
        .iter_mut()
        .find(|r| !r.protocol.is_empty())
        .unwrap()
        .protocol[0]
        .push_str("Renamed");
    assert!(
        verify(&renamed)
            .iter()
            .any(|e| e.contains("unresolved Rust protocol"))
    );
    let mut total = table.clone();
    *total.family.get_mut("Q").unwrap() += 1;
    assert!(verify(&total).iter().any(|e| e.contains("2379")));
}

#[test]
fn seeded_removed_back_receiver_is_refused() {
    let mut table = load();
    table
        .row
        .iter_mut()
        .find(|r| r.id == "e-input")
        .unwrap()
        .protocol
        .retain(|p| p != "exact_engine_api::Event::Back");
    let errors = verify(&table);
    assert!(
        errors
            .iter()
            .any(|e| e.contains("Event::Back") && e.contains(receivers::configuration())),
        "receiver omission passed: {errors:?}"
    );
}

#[test]
fn seeded_new_receiving_variant_is_refused_in_each_configuration() {
    let table = load();
    let source = std::fs::read_to_string(root().join("engine/api/src/lib.rs")).unwrap();
    let anchor = "pub enum Event {";
    assert_eq!(source.matches(anchor).count(), 1);
    let seeded = source.replace(anchor, "pub enum Event {\n    InventorySeed,");
    for (name, receivers) in receivers::configured(&table, &seeded, "new-variant") {
        let errors = receivers::compare(&table, &name, &receivers);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("Event::InventorySeed") && e.contains(&name)),
            "{errors:?}"
        );
        println!("seeded {name}: Event::InventorySeed refused");
    }
}

#[test]
fn seeded_missing_native_receiver_is_refused() {
    let mut table = load();
    for row in &mut table.row {
        row.protocol.retain(|p| !p.contains("::Native"));
        row.via.retain(|p| !p.contains("::Native"));
    }
    let source = std::fs::read_to_string(root().join("engine/api/src/lib.rs")).unwrap();
    table
        .configuration
        .retain(|_, flags| flags.iter().any(|f| f == "exact_native"));
    for (name, receivers) in receivers::configured(&table, &source, "native-omission") {
        let errors = receivers::compare(&table, &name, &receivers);
        assert!(
            errors
                .iter()
                .any(|e| e.contains("Event::Native") && e.contains(&name)),
            "{errors:?}"
        );
        println!("seeded {name}: Event::Native refused");
    }
}

#[test]
fn completion_summary_counts_rows_status_and_identity_findings() {
    assert_eq!(
        summary(&load()),
        "findings=4 native=0; rows=39 carried=19 interface=8 refused=0 absent=12; carried compares session=17 generation=18 owner=18; fully compared carried families cover 128/2379 sites"
    );
}

#[test]
fn seeded_duplicate_receiver_and_wrong_configuration_are_refused() {
    let table = load();
    let mut duplicate = table.clone();
    duplicate
        .row
        .iter_mut()
        .find(|r| r.id == "b-shown")
        .unwrap()
        .protocol
        .push("exact_engine_api::Event::Back".into());
    assert!(
        verify(&duplicate)
            .iter()
            .any(|e| e.contains("Event::Back") && e.contains("2 rows"))
    );
    let mut wrong = table.clone();
    wrong
        .row
        .iter_mut()
        .find(|r| r.id == "e-input")
        .unwrap()
        .configuration
        .clear();
    assert!(
        verify(&wrong)
            .iter()
            .any(|e| e.contains("Event::Back") && e.contains("0 rows"))
    );
    let mut unknown = table.clone();
    unknown.row[0].configuration.push("unbuilt".into());
    assert!(
        verify(&unknown)
            .iter()
            .any(|e| e.contains("unknown configuration unbuilt"))
    );
    let mut missing = table;
    missing.configuration.remove("exact_native");
    assert!(
        verify(&missing)
            .iter()
            .any(|e| e.contains("actual build flags"))
    );
}

#[cfg(exact_canvas_draw)]
#[test]
fn seeded_missing_draw_protocol_is_refused() {
    let mut table = load();
    table.row.retain(|row| row.id != "x-draw");
    let errors = verify(&table);
    for receiver in ["Reply::Drawn", "Draws::take_draws"] {
        assert!(
            errors
                .iter()
                .any(|error| error.contains(receiver) && error.contains("0 rows")),
            "{receiver}: {errors:?}"
        );
    }
}
