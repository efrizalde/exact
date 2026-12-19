//! Product acceptance starts with the same app build that refuses SVG without its catalogue.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{
    build::{self, Options},
    root, Result,
};
#[test]
fn vector_fixture_compiles() {
    let plan = contract::compile_path(&root().join("apps/apple-vectors/app.contract")).unwrap();
    assert!(exact_apple_tool::selection::native(&plan, "Svg"));
}

fn labelled_icons() -> String {
    let fixture = include_str!("../../../apps/apple-vectors/app.contract");
    let source = fixture.replace(
        r#"aria-label="Next""#,
        r#"aria-label=(pressed ? "Continue" : "Next")"#,
    );
    assert_ne!(fixture, source);
    source
}

#[test]
fn uikit_admits_a_bound_svg_label() {
    let plan = contract::compile(&labelled_icons()).unwrap();
    exact_apple_tool::admit_ios_plan(&plan, &root().join("apps/apple-vectors"), false).unwrap();
}

#[test]
#[ignore = "builds the real iOS fixture with its selected archives"]
fn vector_fixture_builds_without_apple_findings() -> Result<()> {
    build::build_app(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-vectors",
    )?;
    Ok(())
}
#[test]
#[ignore = "presents vector rows, accessibility, colour changes and work counts on an owned simulator"]
fn vectors_match_native_views_and_refuse_mutations() -> Result<()> {
    use exact_apple_tool::simulator::Simulator;
    use std::fs;
    for count in [8, 64] {
        let source = root().join(format!("target/native-vector-rows-{count}"));
        fs::create_dir_all(&source).unwrap();
        let text = fs::read_to_string(root().join("apps/apple-vectors/app.contract")).unwrap();
        assert_eq!(text.matches("range(8)").count(), 1);
        fs::write(
            source.join("app.contract"),
            text.replace("range(8)", &format!("range({count})")),
        )
        .unwrap();
        fs::copy(
            root().join("apps/apple-vectors/app.json"),
            source.join("app.json"),
        )
        .unwrap();
        let product = build::build_app_from(
            Options {
                simulator: true,
                development: true,
                reference: false,
            },
            &format!("apple-vectors-rows-{count}"),
            &source.join("app.contract"),
        )?;
        let mut device =
            Simulator::named(&format!("native-vector-product-{}", std::process::id()))?;
        let result = (|| -> Result<()> {
            device.install(&product)?;
            for seed in [
                "control",
                "alignment",
                "butt",
                "fill",
                "stale-theme",
                "vector-extra-work",
                "vector-name",
                "vector-decorative",
                "vector-record-range",
            ] {
                let report = device.documents(&product)?.join("vectors.json");
                let _ = fs::remove_file(&report);
                let pid = device.start(
                    &product,
                    &[
                        "--vectors-suite",
                        "--vector-rows",
                        &count.to_string(),
                        "--vector-seed",
                        seed,
                        "--applier-seed",
                        seed,
                    ],
                )?;
                let row = device.tree(&product, "vectors.json", pid);
                device.stop(pid)?;
                let row = row?;
                let failures = row["failures"]
                    .as_array()
                    .ok_or("missing vector failures")?;
                if seed == "control" {
                    assert!(failures.is_empty(), "{row}");
                } else {
                    assert!(!failures.is_empty(), "seed {seed} escaped: {row}");
                }
                assert_eq!(row["comparisons"].as_u64(), Some(4 * (count + 4)));
                assert_eq!(row["counts"][0]["records"], 5);
                assert_eq!(row["counts"][0]["layers"], count + 5);
                if seed == "vector-extra-work" {
                    assert!(failures.iter().any(|f| f == "unrelated-turn-vector-work"));
                }
                fs::write(
                    root().join(format!("target/native-vector-readback-{count}-{seed}.json")),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .unwrap();
                eprintln!(
                    "N={count} {seed}: {} comparisons; {} refusals; {}",
                    row["comparisons"],
                    failures.len(),
                    row["counts"]
                );
            }
            Ok(())
        })();
        let deleted = device.delete();
        result?;
        deleted?;
    }
    Ok(())
}

#[test]
#[ignore = "opens the real CLI session, observes a named native image and presses its icon-only button"]
fn resident_show_and_icon_button_press() -> Result<()> {
    use std::{fs, path::Path, process::Command};
    let cli = tools::tool(&root(), "exact", &["-p", "exact-cli", "--bins"]);
    let exact = |app: &Path, words: &[&str]| {
        let result = Command::new(&cli)
            .args(words)
            .arg("--json")
            .current_dir(app)
            .output()
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(result.status.success(), "{words:?}: {value}");
        value
    };
    let open = |app: &Path| {
        exact(app, &["open", "/"]);
        exact(app, &["open", "ios", "/"]);
    };
    struct Closing<'a>(&'a Path, &'a Path);
    impl Drop for Closing<'_> {
        fn drop(&mut self) {
            for args in [vec!["close", "ios", "--json"], vec!["close", "--json"]] {
                let _ = Command::new(self.0).args(args).current_dir(self.1).output();
            }
        }
    }
    let app = root().join(format!(
        "target/native-vector-session-{}",
        std::process::id()
    ));
    fs::create_dir_all(&app).unwrap();
    fs::copy(
        root().join("apps/apple-vectors/app.json"),
        app.join("app.json"),
    )
    .unwrap();
    fs::write(app.join("app.contract"), labelled_icons()).unwrap();
    let _close = Closing(&cli, &app);
    open(&app);
    let label = || exact(&app, &["show", "ios", "filled"])["result"]["texts"].clone();
    assert_eq!(label(), serde_json::json!(["Next"]));
    let shown = exact(&app, &["show", "ios", "search"]);
    assert_eq!(shown["result"]["texts"], serde_json::json!(["Search"]));
    let pressed = exact(&app, &["press", "ios", "icon-button"]);
    let status = exact(&app, &["show", "ios", "status"]);
    assert_eq!(status["result"]["texts"], serde_json::json!(["Pressed"]));
    assert_eq!(label(), serde_json::json!(["Continue"]));
    let value = serde_json::json!({"namedIcon":shown,"press":pressed,"status":status});
    fs::write(
        root().join("target/native-vector-session.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
    eprintln!("Pressing the icon changed Next to Continue and showed Pressed.");
    exact(&app, &["close", "ios"]);
    exact(&app, &["close"]);
    let app = root().join(format!(
        "target/parameterized-vector-session-{}",
        std::process::id()
    ));
    fs::create_dir_all(&app).unwrap();
    for name in ["app.contract", "app.json"] {
        fs::copy(
            root().join("vector/tests/arguments").join(name),
            app.join(name),
        )
        .unwrap();
    }
    let _close = Closing(&cli, &app);
    open(&app);
    for name in ["cart", "search"] {
        let shown = exact(&app, &["show", "ios", name]);
        assert_eq!(shown["result"]["texts"], serde_json::json!([name]));
    }
    eprintln!("The cart and search images showed their literal names.");
    exact(&app, &["close", "ios"]);
    exact(&app, &["close"]);
    Ok(())
}

#[test]
#[ignore = "links the device fixture and its geometry-free control, then attributes the feature bytes"]
fn vector_feature_bytes_are_attributed() -> Result<()> {
    use std::{collections::BTreeMap, fs};
    let source = root().join("target/native-vector-control");
    fs::create_dir_all(&source).unwrap();
    let text = fs::read_to_string(root().join("apps/apple-vectors/app.contract")).unwrap();
    let mut skip = None;
    let mut removed = 0;
    let mut lines = vec![];
    for line in text.lines() {
        let content = line.trim_start();
        let indent = line.len() - content.len();
        if skip.is_some_and(|depth| indent > depth) {
            continue;
        }
        skip = None;
        if content.starts_with("svg ") {
            skip = Some(indent);
            removed += 1;
            let width = if content.contains("width=48") { 48 } else { 24 };
            lines.push(format!(
                "{}view width={width} height={width}",
                " ".repeat(indent)
            ));
        } else {
            lines.push(line.to_string());
        }
    }
    assert_eq!(removed, 5);
    fs::write(source.join("app.contract"), lines.join("\n") + "\n").unwrap();
    fs::copy(
        root().join("apps/apple-vectors/app.json"),
        source.join("app.json"),
    )
    .unwrap();
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let control = build::build_app_from(options, "vectors-control", &source.join("app.contract"))?;
    let product = build::build_app(options, "apple-vectors")?;
    let map_bytes = fs::read(product.bundle.parent().unwrap().join("link.map")).unwrap();
    let map = String::from_utf8_lossy(&map_bytes);
    assert!(map.contains("/rust-vectors/aarch64-apple-ios/release/libexact_apple_images_shown.a("));
    let mut objects = BTreeMap::new();
    let mut section = "";
    let mut text_range = (0, 0);
    let mut text_bytes = 0;
    for line in map.lines() {
        if let Some(header) = line.strip_prefix("# ") {
            if header.ends_with(':') {
                section = header;
            }
            continue;
        }
        if section == "Object files:" {
            if let Some((id, path)) = line.strip_prefix('[').and_then(|s| s.split_once(']')) {
                objects.insert(id.trim().to_string(), path.contains("libExactVectors.a("));
            }
        } else if section == "Sections:" {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() == 4 && fields[2] == "__TEXT" && fields[3] == "__text" {
                let start = u64::from_str_radix(fields[0].trim_start_matches("0x"), 16).unwrap();
                text_range = (
                    start,
                    start + u64::from_str_radix(fields[1].trim_start_matches("0x"), 16).unwrap(),
                );
            }
        } else if section == "Symbols:" {
            let fields: Vec<_> = line.splitn(3, '\t').collect();
            if fields.len() != 3 {
                continue;
            }
            let at = u64::from_str_radix(fields[0].trim_start_matches("0x"), 16).unwrap();
            let own = fields[2]
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .is_some_and(|(id, _)| objects.get(id.trim()) == Some(&true));
            if own && (text_range.0..text_range.1).contains(&at) {
                text_bytes += u64::from_str_radix(fields[1].trim_start_matches("0x"), 16).unwrap();
            }
        }
    }
    assert!(text_bytes > 0);
    assert!(
        vector_only_symbols(&map).is_empty(),
        "{:?}",
        vector_only_symbols(&map)
    );
    let keys: std::collections::BTreeSet<_> =
        product.ledger.keys().chain(control.ledger.keys()).collect();
    let deltas: BTreeMap<_, _> = keys
        .into_iter()
        .map(|k| {
            (
                k,
                i128::from(*product.ledger.get(k).unwrap_or(&0))
                    - i128::from(*control.ledger.get(k).unwrap_or(&0)),
            )
        })
        .collect();
    let evidence = serde_json::json!({"control":control,"product":product,"swift_text_bytes":text_bytes,"deltas":deltas});
    let measured = serde_json::json!({"swift_text_bytes":text_bytes,"executable_delta":product.executable_bytes-control.executable_bytes,"bundle_delta":product.bundle_bytes-control.bundle_bytes});
    let limits: toml::Value = toml::from_str(include_str!("../../vectors/ratchets.toml")).unwrap();
    assert!(
        byte_failures(&measured, &limits["feature"]).is_empty(),
        "{:?}",
        byte_failures(&measured, &limits["feature"])
    );
    fs::write(
        root().join("target/native-vector-feature-bytes.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    eprintln!(
        "vector archive: {text_bytes} text bytes; executable delta {:+}; bundle delta {:+}",
        product.executable_bytes as i128 - control.executable_bytes as i128,
        product.bundle_bytes as i128 - control.bundle_bytes as i128
    );
    Ok(())
}

fn byte_failures(measured: &serde_json::Value, limits: &toml::Value) -> Vec<String> {
    limits
        .as_table()
        .unwrap()
        .iter()
        .filter_map(|(name, ceiling)| {
            let actual = measured[name].as_u64().expect("measured byte count");
            let ceiling = ceiling.as_integer().unwrap() as u64;
            (actual > ceiling).then(|| {
                format!(
                    "{name}: {actual} exceeds {ceiling}; remove the growth or record what it buys"
                )
            })
        })
        .collect()
}
#[test]
fn vector_byte_ceiling_rejects_each_extra_byte_and_accepts_shrinkage() {
    let limits: toml::Value = toml::from_str(include_str!("../../vectors/ratchets.toml")).unwrap();
    let limits = &limits["feature"];
    let measured: serde_json::Value = limits
        .as_table()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::json!(v.as_integer().unwrap())))
        .collect();
    assert!(byte_failures(&measured, limits).is_empty());
    for key in limits.as_table().unwrap().keys() {
        let mut seed = measured.clone();
        seed[key] = (seed[key].as_u64().unwrap() + 1).into();
        assert_eq!(byte_failures(&seed, limits).len(), 1);
        seed[key] = (measured[key].as_u64().unwrap() - 1).into();
        assert!(byte_failures(&seed, limits).is_empty());
    }
}

fn vector_only_symbols(map: &str) -> Vec<&str> {
    map.split("# Dead Stripped Symbols:")
        .next()
        .unwrap()
        .lines()
        .filter(|line| line.contains("apple_symbol_name"))
        .collect()
}
#[test]
fn vector_only_link_check_refuses_the_image_symbol_catalogue() {
    assert!(vector_only_symbols("# Symbols:\nvector decoder").is_empty());
    assert_eq!(
        vector_only_symbols("# Symbols:\napple_symbol_name").len(),
        1
    );
}

#[test]
#[ignore = "links the combined catalogue as the real unwanted-dependency seed"]
fn vector_and_image_catalogue_keeps_image_symbols() -> Result<()> {
    use std::fs;
    let source = root().join("target/parameterized-vector-image");
    fs::create_dir_all(&source).unwrap();
    let mut text = fs::read_to_string(root().join("apps/apple-vectors/app.contract")).unwrap();
    text.push_str("      image \"symbol:sf/star.fill\" width=24 height=24\n");
    fs::write(source.join("app.contract"), text).unwrap();
    fs::copy(
        root().join("apps/apple-vectors/app.json"),
        source.join("app.json"),
    )
    .unwrap();
    let product = build::build_app_from(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "vectors-and-images",
        &source.join("app.contract"),
    )?;
    let map = fs::read(product.bundle.parent().unwrap().join("link.map")).unwrap();
    let map = String::from_utf8_lossy(&map);
    assert!(
        !vector_only_symbols(&map).is_empty(),
        "the real combined catalogue must be refused by the vector-only check"
    );
    eprintln!("vector-only acceptance refuses the real combined catalogue's image symbols");
    Ok(())
}

#[path = "vectors/arguments.rs"]
mod arguments;

#[test]
#[cfg(target_os = "macos")]
fn bound_path_catalogue_and_runtime_records_reach_core_graphics() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app.contract");
    std::fs::write(
        &app,
        r#"component App:
  state d = "M0 0 L100 100"
  state red = true
  state radius = 8
  view:
    svg width=40 height=40 viewBox="0 0 100 100":
      path d=d fill="none" stroke="gray" stroke-width=radius stroke-opacity=(red ? 0.4 : 1)
      circle cx=20 cy=20 r=radius fill=(red ? "red" : "blue")
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&app).unwrap();
    let (drawings, refusals) = exact_vector::lower::lower_plan(&plan, None);
    assert!(refusals.is_empty(), "{refusals:?}");
    std::fs::write(
        dir.path().join("catalogue"),
        exact_vector::record::encode(&drawings[0].record),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("path"),
        exact_vector::lower::path_wire("M0 0 L100 100").unwrap(),
    )
    .unwrap();
    let mut swift =
        std::fs::read_to_string(root().join("apple/vectors/swift/VectorRecord.swift")).unwrap();
    swift.push_str(
        r#"
let catalogue = try Data(contentsOf: URL(fileURLWithPath: "catalogue"))
let (record, end) = try VectorRecord.decode(catalogue)
precondition(end == catalogue.count && record.boundShapes == [0: 0, 1: 0, 2: 0, 4: 1])
precondition(record.rows.map { $0.what } == [3, 5, 6, 0, 4])
let payload = try Data(contentsOf: URL(fileURLWithPath: "path"))
let outline = try VectorRecord.decodeRuntime(payload)
precondition(outline.nodes[0].shape?.path.currentPoint == CGPoint(x: 100, y: 100))
"#,
    );
    std::fs::write(dir.path().join("main.swift"), swift).unwrap();
    assert!(std::process::Command::new("xcrun")
        .args(["swift", "main.swift"])
        .current_dir(dir.path())
        .status()
        .unwrap()
        .success());
    build::compile_app_from(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "bound-path",
        &app,
    )
    .unwrap();
}
