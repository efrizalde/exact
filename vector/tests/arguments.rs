#[path = "support/oracle.rs"]
mod reference;

use std::collections::{BTreeMap, BTreeSet};

type Arguments = BTreeMap<String, serde_json::Value>;

fn svg_roots(plan: &exact_plan::Plan) -> Vec<u32> {
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            exact_kernel_style::NodeType::from_wire(node.node_type) == Some(exact_kernel_style::NodeType::Svg)
        })
        .map(|(site, _)| site as u32)
        .collect()
}

fn generated(count: usize) -> String {
    let values: Vec<String> = serde_json::from_str(include_str!("arguments/values.json")).unwrap();
    let (_, icon) = include_str!("arguments/app.contract").split_once("component Icon").unwrap();
    let mut source = "component App\n  view\n    row gap=8\n".to_string();
    for value in values.iter().cycle().take(count) {
        source += &format!("      Icon(name={value:?})\n");
    }
    source + "\ncomponent Icon" + icon
}

#[test]
fn unresolved_conditions_name_the_site_and_operand_and_publish_nothing() {
    for (declaration, argument) in [("state choice = \"cart\"", "choice"), ("derive choice = \"cart\"", "choice")] {
        let source = generated(1).replacen("  view", &format!("  {declaration}\n  view"), 1).replacen(
            "name=\"cart\"",
            &format!("name={argument}"),
            1,
        );
        let plan = contract::compile(&source).unwrap();
        let refusal = exact_vector::bake(&plan).unwrap_err();
        assert!(refusal.contains("svg plan node 1"), "{refusal}");
        assert!(refusal.contains("not a constant") && refusal.contains("choice"), "{refusal}");
        assert!(exact_vector::lower::lower_plan(&plan, None).0.is_empty());
        eprintln!("{refusal}");
    }
}

#[test]
fn state_owning_constant_conditions_lower_but_refuse_vector_baking() {
    for condition in ["true", "false", "name == \"cart\"", "name == \"search\""] {
        let source = format!(
            "component App\n  view\n    Icon(name=\"cart\")\n\ncomponent Icon\n  props\n    name: string\n  view\n    svg width=24 height=24 viewBox=\"0 0 24 24\"\n      if {condition}\n        Dot()\n\ncomponent Dot\n  state ink = \"red\"\n  view\n    circle cx=12 cy=12 r=8 fill=ink\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(plan.regions.len(), 1);
        assert!(plan.slots[0].owner.is_some());
        let (records, refused) = exact_vector::lower::lower_plan(&plan, None);
        assert!(records.is_empty());
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].site, 0);
        assert!(refused[0].what.contains("When condition"), "{refused:?}");
        let refusal = exact_vector::bake(&plan).unwrap_err();
        assert!(refusal.contains("svg plan node 0"), "{refusal}");
    }
}

fn dynamic(source: &str) -> String {
    let values: Vec<String> = serde_json::from_str(include_str!("arguments/values.json")).unwrap();
    let mut source = source.to_string();
    for (i, value) in values.iter().enumerate() {
        source = source.replace(&format!("name={value:?}"), &format!("name=arg{i}"));
    }
    let states =
        values.iter().enumerate().map(|(i, value)| format!("  state arg{i} = {value:?}\n")).collect::<String>();
    source.replacen("component App\n", &format!("component App\n{states}"), 1)
}

fn mutated(plan: &exact_plan::Plan, which: &str) -> Vec<u8> {
    let (mut records, refused) = exact_vector::lower::lower_plan(plan, None);
    assert!(refused.is_empty());
    let first = records[0].record.nodes.clone();
    let second = records[1].record.nodes.clone();
    let all = records[..4].iter().flat_map(|r| r.record.nodes.clone()).collect::<Vec<_>>();
    for (i, r) in records.iter_mut().enumerate() {
        match which {
            "first-selection" => r.record.nodes = first.clone(),
            "all-children" => r.record.nodes = all.clone(),
            "drop-child" => {
                r.record.nodes.pop();
            }
            "swapped" if i % 4 == 0 => r.record.nodes = second.clone(),
            "swapped" if i % 4 == 1 => r.record.nodes = first.clone(),
            "fill-to-stroke" => {
                use exact_vector::record::{Dynamic, Paint};
                for node in &mut r.record.nodes {
                    if let Some(shape) = node.shape.as_mut().filter(|shape| matches!(shape.fill, Paint::Row(_))) {
                        assert_eq!(shape.stroke, Paint::None);
                        shape.stroke = std::mem::replace(&mut shape.fill, Paint::None);
                    }
                }
                for row in &mut r.record.rows {
                    if row.what == Dynamic::Fill {
                        row.what = Dynamic::Stroke;
                    }
                }
            }
            "swapped" | "per-instance" | "wrong-alias" | "shifted-site" => {}
            _ => panic!("unknown seed"),
        }
    }
    let mut bytes = (records.len() as u32).to_le_bytes().to_vec();
    let mut shared = std::collections::BTreeMap::new();
    let shift = u32::from(which == "shifted-site");
    let first_site = records[0].site + shift;
    for mut r in records {
        for row in &mut r.record.rows {
            row.site -= r.site;
        }
        let record = exact_vector::record::encode(&r.record);
        let site = r.site + shift;
        bytes.extend(site.to_le_bytes());
        if let Some(site) = shared.get(&record).filter(|_| which != "per-instance") {
            bytes.extend(0u32.to_le_bytes());
            bytes.extend(u32::to_le_bytes(if which == "wrong-alias" { first_site } else { *site }));
        } else {
            bytes.extend((record.len() as u32).to_le_bytes());
            bytes.extend(&record);
            shared.insert(record, site);
        }
    }
    bytes
}

fn catalogue_source(host: &str) -> Result<String, String> {
    let boundary = "final class SceneVectorView: UIView {";
    for anchor in [boundary, "import UIKit", "import ExactVectors"] {
        let count = host.matches(anchor).count();
        if count != 1 {
            return Err(format!("catalogue hook {anchor:?}: expected one anchor, got {count}"));
        }
    }
    Ok(host
        .split_once(boundary)
        .unwrap()
        .0
        .replace("import UIKit", "import Foundation")
        .replace("import ExactVectors", ""))
}

#[test]
fn catalogue_hooks_refuse_missing_and_duplicate_anchors() {
    let host = include_str!("../../apple/vectors/Host.swift");
    assert!(catalogue_source(host).is_ok());
    for anchor in ["final class SceneVectorView: UIView {", "import UIKit", "import ExactVectors"] {
        for seed in [host.replace(anchor, ""), host.replace(anchor, &format!("{anchor}{anchor}"))] {
            assert!(catalogue_source(&seed).unwrap_err().contains("expected one anchor"));
        }
    }
}

fn decoders(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    use std::{fs, process::Command};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let host = fs::read_to_string(root.join("apple/vectors/Host.swift")).unwrap();
    fs::write(dir.join("Catalogue.swift"), catalogue_source(&host).unwrap()).unwrap();
    ["-Onone", "-O"]
        .into_iter()
        .map(|mode| {
            let executable = dir.join(format!("decode{mode}"));
            let output = Command::new("xcrun")
                .args(["swiftc", mode, "-D", "VECTOR_ACCEPTANCE"])
                .arg(root.join("apple/vectors/swift/VectorRecord.swift"))
                .arg(dir.join("Catalogue.swift"))
                .arg(root.join("vector/tests/support/decode.swift"))
                .arg("-o")
                .arg(&executable)
                .output()
                .unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            executable
        })
        .collect()
}

fn geometry_failures(
    decoded: &serde_json::Value,
    expected: &[serde_json::Value],
    sites: &[u32],
    bound: usize,
) -> Vec<String> {
    let mut failures = vec![];
    if decoded["records"].as_u64().unwrap() as usize > bound {
        failures.push("record-count".into());
    }
    let entries = decoded["entries"].as_array().unwrap();
    if entries.len() != expected.len() {
        failures.push("instance-count".into());
    }
    if entries.iter().map(|entry| entry["site"].as_u64()).ne(sites.iter().map(|&site| Some(u64::from(site)))) {
        failures.push("site-keys".into());
    }
    fn equal(a: &serde_json::Value, b: &serde_json::Value) -> bool {
        if let (Some(a), Some(b)) = (a.as_array(), b.as_array()) {
            return a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b));
        }
        (a.as_f64().unwrap() - b.as_f64().unwrap()).abs() < 0.00001
    }
    for (i, (entry, expected)) in entries.iter().zip(expected).enumerate() {
        if !equal(&entry["paths"], expected) {
            failures.push(format!("paths-{i}"));
        }
    }
    failures
}

#[test]
fn vector_witnesses_refuse_shifted_sites_and_wrong_paint_channels() {
    use serde_json::json;
    let paths = [json!([[[0, 1, 2]]])];
    let entry = json!({
        "site": 4,
        "paths": paths[0],
        "rows": [{"site": 2, "what": 0}],
        "rowChannels": [[0, -1]],
    });
    let decoded = |entry| json!({"records": 1, "entries": [entry]});
    assert!(geometry_failures(&decoded(entry.clone()), &paths, &[4], 1).is_empty());
    assert!(paint_failures(&entry, &[(6, 0)]).is_empty());

    let mut shifted = entry.clone();
    shifted["site"] = json!(5);
    let shifted = geometry_failures(&decoded(shifted), &paths, &[4], 1);

    let mut stroke = entry;
    stroke["rows"][0]["what"] = json!(1);
    stroke["rowChannels"] = json!([[-1, 0]]);
    let stroke = paint_failures(&stroke, &[(6, 0)]);
    eprintln!("shifted site: {shifted:?}; fill to stroke: {stroke:?}");
    assert_eq!(shifted, ["site-keys"]);
    assert_eq!(stroke, ["paint-row-0", "paint-channels"]);
}

fn paint_failures(entry: &serde_json::Value, expected: &[(u32, u8)]) -> Vec<String> {
    let mut failures = Vec::new();
    let rows = entry["rows"].as_array().unwrap();
    if rows.len() != expected.len() {
        failures.push("paint-row-count".into());
    }
    let root = entry["site"].as_u64().unwrap();
    let mut channels = Vec::new();
    for (i, &(site, channel)) in expected.iter().enumerate() {
        if rows.get(i).is_none_or(|row| {
            row["site"].as_u64().and_then(|relative| root.checked_add(relative)) != Some(u64::from(site))
                || row["what"].as_u64() != Some(u64::from(channel))
        }) {
            failures.push(format!("paint-row-{i}"));
        }
        let index = i as i64;
        channels.push(if channel == 0 { [index, -1] } else { [-1, index] });
    }
    if entry["rowChannels"] != serde_json::json!(channels) {
        failures.push("paint-channels".into());
    }
    failures
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires macOS CoreGraphics: optimized and unoptimized Swift catalogue and path decoder comparison"
)]
fn baked_arguments_and_combinations_match_engine_and_refuse_seeds() {
    use std::{fs, process::Command};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/vector-bake-arguments");
    fs::create_dir_all(&dir).unwrap();
    let decoders = decoders(&dir);
    for decoder in &decoders {
        for count in [8, 64] {
            let start = std::time::Instant::now();
            let source = generated(count);
            let expected = reference::oracle(&dynamic(&source));
            assert_eq!(expected.len(), count);
            let plan = contract::compile(&source).unwrap();
            let sites = svg_roots(&plan);
            let seeds = [
                "control",
                "first-selection",
                "all-children",
                "drop-child",
                "per-instance",
                "wrong-alias",
                "swapped",
                "shifted-site",
            ];
            let files: Vec<_> = seeds
                .iter()
                .map(|seed| {
                    let file = dir.join(format!("{count}-{seed}.bin"));
                    fs::write(
                        &file,
                        if *seed == "control" { exact_vector::bake(&plan).unwrap() } else { mutated(&plan, seed) },
                    )
                    .unwrap();
                    file
                })
                .collect();
            let output = Command::new(decoder).args(&files).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let decoded: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(decoded.len(), seeds.len(), "every seed reaches the comparison");
            for (seed, result) in seeds.iter().zip(decoded) {
                // The former count-only check accepts a wrong alias and swapped selections.
                if matches!(*seed, "wrong-alias" | "swapped") {
                    assert_eq!(result["records"], 4);
                    eprintln!("former record-count check accepts {seed}");
                }
                let refused = geometry_failures(&result, &expected, &sites, 4);
                if *seed == "control" {
                    assert!(refused.is_empty(), "{refused:?}");
                } else {
                    let reason = match *seed {
                        "per-instance" => "record-count",
                        "shifted-site" => "site-keys",
                        _ => "paths-",
                    };
                    if *seed == "shifted-site" {
                        assert_eq!(refused, ["site-keys"]);
                    }
                    assert!(refused.iter().any(|f| f.starts_with(reason)), "{seed}: {refused:?}");
                }
                eprintln!("N={count} {seed}: {refused:?}");
            }
            eprintln!("N={count} elapsed_ms={:.3}", start.elapsed().as_secs_f64() * 1000.);
        }
    }
    combinations_keep_instance_paint_rows(&decoders);
}

const COMBINATIONS: &str = include_str!("arguments/combinations.contract");

fn parameters() -> BTreeMap<String, Vec<serde_json::Value>> {
    serde_json::from_str(include_str!("arguments/combinations.json")).unwrap()
}

fn generated_combinations(parameters: &BTreeMap<String, Vec<serde_json::Value>>) -> Vec<Arguments> {
    let declared: Vec<_> = COMBINATIONS
        .split("  props:\n")
        .nth(1)
        .unwrap()
        .split("  state")
        .next()
        .unwrap()
        .lines()
        .map(|l| l.trim().split(':').next().unwrap())
        .collect();
    assert_eq!(declared.len(), parameters.len());
    assert!(declared.iter().all(|name| parameters.contains_key(*name)));
    let mut combinations = vec![std::collections::BTreeMap::new()];
    for (name, values) in parameters {
        combinations = combinations
            .into_iter()
            .flat_map(|row| {
                values.iter().map(move |value| {
                    let mut row = row.clone();
                    row.insert(name.clone(), value.clone());
                    row
                })
            })
            .collect();
    }
    combinations
}

fn written_arguments(pair: &Arguments) -> String {
    pair.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(", ")
}

fn accepted_pairs(pairs: &[Arguments]) -> Vec<String> {
    pairs
        .iter()
        .map(|pair| {
            let args = written_arguments(pair);
            let source = format!("component App\n  view\n    Icon({args})\n\n{COMBINATIONS}");
            let plan = contract::compile(&source).unwrap();
            exact_vector::bake(&plan).unwrap_or_else(|error| panic!("generated pair {args}: {error}"));
            args
        })
        .collect()
}

#[test]
fn generated_pair_witness_refuses_four_pairs_repeated_twice() {
    let parameters = parameters();
    let generated = generated_combinations(&parameters);
    let declared: BTreeSet<_> = parameters["name"]
        .iter()
        .flat_map(|name| parameters["detail"].iter().map(move |detail| format!("detail={detail}, name={name}")))
        .collect();
    let covers = |pairs: &[String]| pairs.iter().cloned().collect::<BTreeSet<_>>() == declared;
    let accepted = accepted_pairs(&generated);
    assert_eq!(declared.len(), 8);
    assert!(covers(&accepted), "{accepted:?}");
    let repeated: Vec<_> = generated.iter().filter(|pair| pair["detail"] == false).cycle().take(8).cloned().collect();
    let repeated = accepted_pairs(&repeated);
    assert_eq!(repeated.len(), 8, "the total-count floor accepts the seed");
    assert_eq!(repeated.iter().collect::<BTreeSet<_>>().len(), 4);
    assert!(!covers(&repeated), "all declared pairs are required");
    eprintln!("product: {} accepted distinct pairs, repeated-pair seed has 4 of 8", accepted.len());
}

fn combinations_keep_instance_paint_rows(decoders: &[std::path::PathBuf]) {
    use std::{fs, process::Command};
    let combinations = generated_combinations(&parameters());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/vector-bake-combinations");
    fs::create_dir_all(&dir).unwrap();
    for count in [8, 64] {
        let mut source = "component App\n  view\n    row\n".to_string();
        let mut dynamic = "component App\n".to_string();
        for (i, pair) in combinations.iter().cycle().take(count).enumerate() {
            for (name, value) in pair {
                dynamic += &format!("  state {name}{i} = {value}\n");
            }
        }
        dynamic += "  view\n    row\n";
        for (i, pair) in combinations.iter().cycle().take(count).enumerate() {
            source += &format!("      Icon({})\n", written_arguments(pair));
            dynamic +=
                &format!("      Icon({})\n", pair.keys().map(|k| format!("{k}={k}{i}")).collect::<Vec<_>>().join(", "));
        }
        source += &format!("\n{COMBINATIONS}");
        dynamic += &format!("\n{COMBINATIONS}");
        let plan = contract::compile(&source).unwrap();
        let control = dir.join(format!("{count}.bin"));
        let seed = dir.join(format!("{count}-fill-to-stroke.bin"));
        fs::write(&control, exact_vector::bake(&plan).unwrap()).unwrap();
        fs::write(&seed, mutated(&plan, "fill-to-stroke")).unwrap();
        let root_sites = svg_roots(&plan);
        let paths = reference::oracle(&dynamic);
        let actual = reference::paint_sites(&source);
        let expected = reference::paint_sites(&dynamic);
        assert_eq!((actual.len(), expected.len(), paths.len(), root_sites.len()), (count, count, count, count));
        let mut colors = BTreeSet::new();
        let rows: Vec<Vec<_>> = actual
            .iter()
            .zip(&expected)
            .map(|(actual, expected)| {
                assert_eq!(actual.len(), expected.len());
                actual
                    .iter()
                    .zip(expected)
                    .map(|((site, channel, paint), (_, expected_channel, expected_paint))| {
                        assert_eq!((channel, paint), (expected_channel, expected_paint));
                        colors.insert(paint);
                        (*site, *expected_channel)
                    })
                    .collect()
            })
            .collect();
        assert!(colors.len() >= 3, "descendant paint bindings remain per instance");
        assert!(rows.iter().flatten().any(|row| row.1 == 0));
        assert!(rows.iter().flatten().any(|row| row.1 == 1));
        for decoder in decoders {
            let output = Command::new(decoder).args([&control, &seed]).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            let decoded: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(decoded.len(), 2, "the seed reaches comparison");
            for (seeded, decoded) in [false, true].into_iter().zip(decoded) {
                let geometry = geometry_failures(&decoded, &paths, &root_sites, 4);
                assert!(geometry.is_empty(), "{geometry:?}");
                assert_eq!(decoded["records"], 4, "paint bindings share geometry");
                for (entry, rows) in decoded["entries"].as_array().unwrap().iter().zip(&rows) {
                    let refused = paint_failures(entry, rows);
                    if seeded && rows[0].1 == 0 {
                        assert_eq!(refused, ["paint-row-0", "paint-channels"]);
                    } else {
                        assert!(refused.is_empty(), "{refused:?}");
                    }
                }
                eprintln!(
                    "N={count} records=4 paint_rows={} colors={} fill-to-stroke={seeded}",
                    rows.iter().map(Vec::len).sum::<usize>(),
                    colors.len()
                );
            }
        }
    }
}

#[test]
fn unknown_conditions_are_distinct_from_named_budget_limits_and_runtime_reads() {
    // Keep these conditions inside a group. A direct child can select whole drawings (LLP 1254.001 D2).
    let mut calls = "fn f0() -> bool = true\n".to_string();
    for i in 1..=17 {
        calls += &format!("fn f{i}() -> bool = f{}()\n", i - 1);
    }
    for (functions, condition, reason) in [
        ("", "\"a\" < \"b\"", "constancy unknown"),
        (calls.as_str(), "f17()", "spent depth"),
        ("", "choice", "not a constant"),
    ] {
        let source = format!(
            "{functions}component App\n  state choice = true\n  view\n    svg\n      g\n        if {condition}\n          circle r=1\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(plan.regions.len(), 1);
        let error = exact_vector::bake(&plan).unwrap_err();
        assert!(error.contains(reason), "{condition}: {error}");
        eprintln!("{condition}: {error}");
    }
}

#[test]
fn expansion_substitutes_a_child_derive_before_svg_folding() {
    let source = "component App\n  view\n    Icon(name=\"cart\")\n\ncomponent Icon\n  props\n    name: string\n  derive cart = name == \"cart\"\n  view\n    svg\n      if cart\n        circle r=1\n      else\n        circle r=2\n";
    let plan = contract::compile(source).unwrap();
    assert!(plan.regions.is_empty());
    assert!(exact_vector::bake(&plan).is_ok());
}

#[test]
fn row_operands_are_not_constants() {
    let source = "component App\n  view\n    row\n      for i in range(2) key=i\n        svg\n          if i == 0\n            circle r=1\n";
    let plan = contract::compile(source).unwrap();
    // A direct condition chooses the drawing for each row. Its operand remains live.
    let site = svg_roots(&plan)[0];
    let arm = plan.node(exact_plan::NodesId(site)).arm.unwrap();
    let region = plan.region(plan.arm(arm).region);
    assert_eq!(region.kind, exact_plan::RegionKind::When);
    assert!(region.arm.is_some());
    assert!(exact_vector::bake(&plan).is_ok());

    // A nested condition stays inside the drawing, so the baker must still refuse it.
    let grouped = source.replace("if i == 0\n            circle", "g\n            if i == 0\n              circle");
    let plan = contract::compile(&grouped).unwrap();
    let refusal = exact_vector::bake(&plan).unwrap_err();
    assert!(refusal.contains("not a constant: LoadItem"), "{refusal}");
}

#[test]
fn kept_svg_runtime_conditions_do_not_claim_constancy() {
    let mut failures = Vec::new();
    for (declaration, condition) in
        [("", "performanceNow() > 0"), ("  mutation saved as shape string\n", "pending(saved)")]
    {
        let app = format!(
            "component App\n{declaration}  view\n    svg\n      g\n        if {condition}\n          circle r=1\n"
        );
        let plan = contract::compile(&app).unwrap();
        assert_eq!(plan.regions.len(), 1, "{condition}");
        let refusal = exact_vector::bake(&plan).unwrap_err();
        if !refusal.contains("svg plan node 1")
            || !(refusal.contains("constancy unknown") || refusal.contains("expression not folded"))
            || refusal.contains("constant but not decided")
        {
            failures.push(format!("{condition}: {refusal}"));
        }
        eprintln!("{condition}: {refusal}");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn drawing_a_shape_for_each_row_names_the_unsupported_loop() {
    let source =
        "component App:\n  view:\n    svg width=24 height=24:\n      for k in range(2) key=k:\n        circle r=4\n";
    let plan = contract::compile(source).unwrap();
    let error = exact_vector::bake(&plan).unwrap_err();
    assert!(error.contains("`for` loop inside an SVG"), "{error}");
}

#[test]
fn only_uikit_offers_an_overlay_for_an_independent_path() {
    let chart = r#"component App:
  view:
    svg width=24 height=24:
      for k in range(2) key=k:
        path d="M0 0L10 10"
"#;
    let plan = contract::compile(chart).unwrap();
    let hint = "stable series ID";
    assert!(exact_vector::bake_uikit(&plan).unwrap_err().contains(hint));
    assert!(!exact_vector::bake(&plan).unwrap_err().contains(hint));
    for (before, after) in [
        ("svg ", "svg opacity=0.5 "),
        ("svg ", r#"svg clip-path="inset(2px)" "#),
        ("path ", r#"path mix-blend-mode="multiply" "#),
        ("path ", "g opacity=0.5:\n          path "),
        ("path ", "circle r=4\n        path "),
        ("path ", "if k == 0:\n          circle r=4\n        path "),
        ("for ", "circle r=4\n      for "),
    ] {
        let plan = contract::compile(&chart.replace(before, after)).unwrap();
        let error = exact_vector::bake_uikit(&plan).unwrap_err();
        assert!(error.contains("`for` loop inside an SVG") && !error.contains(hint), "{after}: {error}");
    }
}
