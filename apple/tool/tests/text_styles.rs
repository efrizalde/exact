//! Authored text styles through the resident session and independent UIKit labels.
use exact_apple_tool::{build, root, simulator::Simulator, Result};
use exact_session_host::Record;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::{Duration, Instant},
};
const TEXT: &str = "Minimum WWW 112233";
const WEIGHTS: [u32; 4] = [400, 500, 600, 700];
const ALIGNS: [(&str, u32); 3] = [("start", 4), ("center", 1), ("end", 2)];
// The platform intrinsic-width checks use one 1/64-point layout unit.
const WIDTH_TOLERANCE: f64 = 1.0 / 64.0 + 1e-9;

fn style_mismatches(row: &Value) -> Vec<(&'static str, &Value, &Value)> {
    let mut failures = vec![];
    for (actual, expected, tolerance, name) in [
        ("weight", "expectedWeight", 1e-6, "weight"),
        ("alignment", "expectedAlignment", 0., "alignment"),
        (
            "kernelWidth",
            if row.get("expectedFrameWidth").is_some() {
                "expectedFrameWidth"
            } else {
                "expectedWidth"
            },
            WIDTH_TOLERANCE,
            "measurement",
        ),
        (
            "labelWidth",
            "expectedWidth",
            WIDTH_TOLERANCE,
            "label-measurement",
        ),
    ] {
        if !matches!((row[actual].as_f64(), row[expected].as_f64()), (Some(a), Some(b)) if a.is_finite() && b.is_finite() && (a-b).abs() <= tolerance)
        {
            failures.push((name, &row[actual], &row[expected]));
        }
    }
    if row["text"].as_str().is_none() || row["text"] != row["expectedText"] {
        failures.push(("text", &row["text"], &row["expectedText"]));
    }
    failures
}

fn compare(row: &Value) -> Vec<&'static str> {
    style_mismatches(row)
        .into_iter()
        .map(|(name, ..)| name)
        .collect()
}

#[test]
fn text_style_readback_refuses_five_seeded_failures() {
    let good = json!({"text":TEXT,"expectedText":TEXT,"weight":0.4,"expectedWeight":0.4,
        "alignment":1,"expectedAlignment":1,"kernelWidth":250.,"labelWidth":250.,"expectedWidth":250.});
    assert!(compare(&good).is_empty());
    for (seed, field, value, refusal) in [
        ("dropped-weight", "weight", json!(0.), "weight"),
        ("dropped-alignment", "alignment", json!(4), "alignment"),
        (
            "weighted-label-measured-regular",
            "kernelWidth",
            json!(240.),
            "measurement",
        ),
        ("inherited-weight-lost", "weight", json!(0.), "weight"),
        ("heading-weight-bold", "weight", json!(0.3), "weight"),
    ] {
        let mut row = good.clone();
        row[field] = value;
        assert!(compare(&row).contains(&refusal), "{seed}: {row}");
    }
    let mut missing = good.clone();
    missing.as_object_mut().unwrap().remove("weight");
    assert_eq!(
        style_mismatches(&missing),
        [("weight", &Value::Null, &good["expectedWeight"])]
    );
}

fn fixture(remove: bool) -> String {
    let mut source = String::from("routes nav\n  home \"/\"\nstyle Empty\n  flex-shrink=0\n");
    for (i, weight) in WEIGHTS.iter().enumerate() {
        for (j, (align, _)) in ALIGNS.iter().enumerate() {
            source += &format!(
                "style A{i}{j}\n  font-weight={weight} text-align=\"{align}\"\nstyle B{i}{j}\n  font-weight={} text-align=\"{}\"\n",
                WEIGHTS[3 - i],
                ALIGNS[(j + 1) % 3].0
            );
        }
    }
    source += "component App\n  state stage = 0\n  action advance\n    stage = stage + 1\n  view\n    column align-items=\"start\"\n      button press=advance testId=\"advance\"\n        text \"Next\"\n";
    for i in 0..4 {
        for j in 0..3 {
            let after = if remove {
                "Empty".into()
            } else {
                format!("B{i}{j}")
            };
            source += &format!("      text \"{TEXT}\" font-size=24 testId=\"w{i}{j}\" class=(stage == 0 ? A{i}{j} : {after})\n");
        }
    }
    for j in 0..3 {
        let after = if remove {
            "Empty".into()
        } else {
            format!("B3{j}")
        };
        source += &format!("      column align-items=\"start\" class=(stage == 0 ? A3{j} : {after})\n        text \"{TEXT}\" font-size=24 testId=\"inherited{j}\"\n");
    }
    source += &format!("      text \"{TEXT}\" font-size=24 testId=\"unsaid\"\n");
    source += &format!("      h1 \"{TEXT}\" font-size=24 font-weight=600 testId=\"heading600\"\n");
    for weight in WEIGHTS {
        source += &format!(
            "      text \"{TEXT}\" role=\"heading\" aria-level=2 font-size=24 font-weight={weight} testId=\"role{weight}\"\n"
        );
    }
    source
}

#[test]
fn text_style_fixture_compiles_with_stateful_set_change_and_remove() {
    let dir = root().join(format!("target/text-style-source-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for remove in [false, true] {
        fs::write(dir.join("app.contract"), fixture(remove)).unwrap();
        let result = contract::compile_path(&dir.join("app.contract"));
        assert!(result.is_ok(), "{result:?}");
    }
    fs::remove_dir_all(dir).unwrap();
}

fn exchange(
    stream: &mut BufReader<UnixStream>,
    record: Record,
    reference: Option<(&Path, Value)>,
) -> Result<Value> {
    let wire = serde_json::to_value(record).unwrap();
    if let Some((path, reference)) = reference {
        fs::write(path, serde_json::to_vec(&reference).unwrap()).map_err(|e| e.to_string())?;
    }
    let mut bytes = serde_json::to_vec(&wire).unwrap();
    bytes.push(b'\n');
    stream
        .get_mut()
        .write_all(&bytes)
        .map_err(|e| e.to_string())?;
    let mut line = String::new();
    stream.read_line(&mut line).map_err(|e| e.to_string())?;
    let answer: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    if answer.get("error").is_some() || answer["result"].get("Err").is_some() {
        return Err(format!("resident session refused {wire}: {answer}").into());
    }
    Ok(answer)
}

fn connect(path: &Path) -> Result<BufReader<UnixStream>> {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        match UnixStream::connect(path) {
            Ok(stream) => {
                stream
                    .set_read_timeout(Some(Duration::from_secs(15)))
                    .map_err(|e| e.to_string())?;
                return Ok(BufReader::new(stream));
            }
            Err(e) if Instant::now() >= until => {
                return Err(
                    format!("resident socket {} did not connect: {e}", path.display()).into(),
                )
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[test]
#[ignore = "creates and deletes its own simulator; reads real UIKit styles and product mutations"]
fn text_styles_presented() -> Result<()> {
    fs::create_dir_all(root().join("target/skelios")).map_err(|e| e.to_string())?;
    build::prebuild_resident()?;
    let name = format!("text-styles-{}", std::process::id());
    let out = root().join("target").join(&name);
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let source = out.join("app.contract");
    let reference = out.join("reference.json");
    fs::copy(root().join("apps/notes/app.json"), out.join("app.json"))
        .map_err(|e| e.to_string())?;
    let mut device = Simulator::named(&name)?;
    let socket = std::path::PathBuf::from(format!("/tmp/ex3-ts-{}.sock", std::process::id()));
    let result = (|| -> Result<Vec<String>> {
        let mut failures = vec![];
        let mut observations = vec![];
        for (scheme, category) in [
            ("light", "large"),
            ("dark", "large"),
            ("light", "extra-extra-extra-large"),
            ("dark", "extra-extra-extra-large"),
        ] {
            for (option, value) in [("appearance", scheme), ("content_size", category)] {
                exact_apple_tool::sdk_tool(
                    "xcrun",
                    &exact_apple_tool::strings(&["simctl", "ui", &device.id, option, value]),
                )?;
            }
            for remove in [false, true] {
                fs::write(&source, fixture(remove)).map_err(|e| e.to_string())?;
                let product = build::build_resident_from(
                    &name,
                    &out.join(if remove { "remove" } else { "change" }),
                    &source,
                )?;
                device.install(&product)?;
                for seed in [
                    "",
                    "dropped-weight",
                    "dropped-alignment",
                    "weighted-label-measured-regular",
                    "inherited-weight-lost",
                    "heading-weight-bold",
                ] {
                    let before = failures.len();
                    let pid = device.start(
                        &product,
                        &[
                            "--applier-seed",
                            seed,
                            "--host-socket",
                            socket.to_str().unwrap(),
                            "--host-witness",
                            out.join("witness").to_str().unwrap(),
                            "--text-reference",
                            reference.to_str().unwrap(),
                        ],
                    )?;
                    let mut stream = connect(&socket)?;
                    exchange(&mut stream, Record::Open("/".into()), None)?;
                    for step in 0..2 {
                        let state = if remove && step == 1 { 2 } else { step };
                        let mut cases = vec![
                            ("unsaid".to_string(), None, 4),
                            ("heading600".to_string(), Some(600), 4),
                        ];
                        cases.extend(WEIGHTS.map(|w| (format!("role{w}"), Some(w), 4)));
                        for i in 0..4 {
                            for j in 0..3 {
                                let weight = (state != 2).then_some(if state == 0 {
                                    WEIGHTS[i]
                                } else {
                                    WEIGHTS[3 - i]
                                });
                                let align = if state == 2 {
                                    4
                                } else {
                                    ALIGNS[(j + state) % 3].1
                                };
                                cases.push((format!("w{i}{j}"), weight, align));
                            }
                        }
                        for j in 0..3 {
                            cases.push((
                                format!("inherited{j}"),
                                (state != 2).then_some(if state == 0 { 700 } else { 400 }),
                                if state == 2 {
                                    4
                                } else {
                                    ALIGNS[(j + state) % 3].1
                                },
                            ));
                        }
                        for (id, weight, alignment) in cases {
                            let answer = exchange(
                                &mut stream,
                                Record::Style {
                                    test_id: id.clone(),
                                    property: "text_color".into(),
                                },
                                Some((
                                    &reference,
                                    json!({"text":TEXT,"size":24,"weight":weight,"alignment":alignment}),
                                )),
                            )?;
                            let row = &answer["textStyle"];
                            let refused = style_mismatches(row);
                            failures.extend(refused.iter().map(|(name, actual, expected)| {
                                (*name, format!("{scheme}/{category} remove={remove} state {state} {id} {name}: actual {actual}, expected {expected}"))
                            }));
                            let names: Vec<_> = refused.iter().map(|(name, ..)| *name).collect();
                            observations.push(json!({"scheme":scheme,"category":category,"seed":seed,"remove":remove,"state":state,"id":id,"readback":row,"failures":names}));
                        }
                        if step == 0 {
                            exchange(&mut stream, Record::Press("advance".into()), None)?;
                        }
                    }
                    drop(stream);
                    device.stop(pid)?;
                    fs::remove_file(&socket).map_err(|e| e.to_string())?;
                    if !seed.is_empty() {
                        let refusals = failures.split_off(before);
                        let required = if seed == "dropped-alignment" {
                            "alignment"
                        } else if seed == "weighted-label-measured-regular" {
                            "measurement"
                        } else {
                            "weight"
                        };
                        assert!(
                            refusals.iter().any(|(name, _)| *name == required),
                            "native mutation {seed} escaped the acceptance"
                        );
                        eprintln!(
                            "native mutation {seed} refused: {} mismatches",
                            refusals.len()
                        );
                    }
                }
            }
        }
        assert_eq!(
            observations.len(),
            4 * 2 * 6 * 2 * (17 + WEIGHTS.len()),
            "every native case must produce a readback"
        );
        fs::write(
            out.join("readback.json"),
            serde_json::to_vec_pretty(&observations).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        Ok(failures.into_iter().map(|(_, detail)| detail).collect())
    })();
    let deleted = device.delete();
    let _ = fs::remove_file(socket);
    deleted?;
    let failures = result?;
    if let Some(first) = failures.first() {
        panic!(
            "text_styles_presented: {first} ({} mismatches, see readback.json)",
            failures.len()
        );
    }
    Ok(())
}

#[test]
fn an_opt_out_alone_needs_no_appearance_presenter() {
    for (style, appearance) in [
        ("", false),
        (r#"user-select="none""#, false),
        (r#"user-select="text""#, true),
        (r##"user-select="none" background-color="#123456""##, true),
    ] {
        for body in [
            format!("column {style}:\n      text \"Caption\""),
            format!("text \"Caption\" {style}"),
        ] {
            let plan =
                contract::compile(&format!("component App:\n  view:\n    {body}\n")).unwrap();
            assert_eq!(
                exact_apple_tool::selection::appearance(&plan),
                appearance,
                "{body}"
            );
        }
    }
}

#[test]
fn hidden_text_alone_does_not_link_appearance() {
    for (style, expected) in [
        ("", false),
        (r#"visibility="hidden""#, false),
        (r##"background-color="#445566""##, true),
    ] {
        let source = format!(
            "component App:\n  view:\n    scroll height=64:\n      text \"Caption\" {style}\n"
        );
        let plan = contract::compile(&source).unwrap();
        assert_eq!(
            exact_apple_tool::selection::appearance(&plan),
            expected,
            "{source}"
        );
    }
}

#[test]
fn selectable_prose_requires_passive_uikit_text_or_a_box() {
    for (content, accepted) in [
        (
            "column user-select=\"text\":\n      text \"One\"\n      text \"Two\"",
            true,
        ),
        (r#"text "One" user-select="text""#, true),
        (r#"text "One" user-select="none""#, true),
        ("column user-select=\"none\":\n      text \"Caption\"", true),
        (
            "column user-select=\"text\":\n      text:\n        text \"One\"\n        text \"Two\" user-select=\"none\"",
            false,
        ),
        (
            "column user-select=\"text\":\n      text user-select=\"none\":\n        text \"One\"\n        text \"Two\"",
            true,
        ),
        (
            "column user-select=\"text\":\n      row user-select=\"none\":\n        text \"Caption\"\n      text \"Body\"",
            true,
        ),
        ("column tabindex=0 user-select=\"none\":\n      text \"Caption\"", false),
        (r#"text "One" user-select="all""#, false),
        (r#"input aria-label="Name" user-select="text""#, false),
    ] {
        let source = format!("component App:\n  view:\n    {content}\n");
        let plan = contract::compile(&source).unwrap();
        if accepted {
            assert_eq!(
                exact_apple_tool::selection::native_hints(&plan),
                content.contains("user-select=\"text\""),
                "the scene must carry the selection row for {content}"
            );
        }
        let refused = exact_apple_tool::selection::style_refusals(&plan);
        assert_eq!(refused.is_empty(), accepted, "{source}\n{refused:?}");
        let stamped = exact_apple_stamp::classify::uikit_style_refusals(&plan);
        assert_eq!(stamped.is_empty(), accepted, "{source}\n{stamped:?}");
        if !accepted {
            assert_eq!(refused[0].1, "user_select");
        }
    }
}

#[test]
fn product_text_fixture_tracks_pending_styles() {
    let source = root().join("apps/apple-text/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let refused = exact_apple_tool::selection::style_refusals(&plan);
    let mut names: Vec<_> = refused.iter().map(|r| r.1).collect();
    names.sort();
    names.dedup();
    assert!(
        names.is_empty(),
        "qualified styles remain refused: {names:?}"
    );
}

#[test]
#[ignore = "runs the Apple build admission against the product fixture"]
fn product_text_build_presents_each_qualified_style() {
    let source = root().join("apps/apple-text/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let refused = exact_apple_tool::selection::style_refusals(&plan);
    assert!(refused.is_empty());
    let product = build::build_app_from(
        build::Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "apple-text",
        &source,
    )
    .expect("qualified styles build their native product");
    assert!(product.executable.is_file());
}

#[path = "typography/line_height.rs"]
mod typography;

#[path = "typography/multiline.rs"]
mod multiline;

#[path = "typography/paragraph.rs"]
mod paragraph;

#[path = "typography/spacing.rs"]
mod spacing;
#[path = "typography/support.rs"]
mod type_support;

#[path = "typography/ink.rs"]
mod ink;

#[path = "typography/recycled_label.rs"]
mod recycled_label;
