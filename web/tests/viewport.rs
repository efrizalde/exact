const _: &str = include_str!("../ratchets/viewport_presence.toml");
const _: &str = include_str!("../ratchets/viewport_style.toml");
const _: &str = include_str!("../ratchets/viewport_data.toml");
const _: &str = include_str!("../ratchets/viewport_helper.toml");
const _: &str = include_str!("../ratchets/viewport_pointer.toml");
const _: &str = include_str!("../ratchets/viewport_pointer_style.toml");
const _: &str = include_str!("../ratchets/viewport_pointer_eight.toml");
const POINTER: &str = include_str!("../../apps/web-fixture/viewport-pointer/app.contract");
const POINTER_STYLE: &str =
    include_str!("../../apps/web-fixture/viewport-pointer/style/app.contract");
const WIDTH_ONLY: &str = "type Window = {\n  width: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    text `${viewport.width}`\n";

fn eight_pointer_reads() -> String {
    POINTER.replace(
        "      text viewport.pointer testId=\"pointer\"\n",
        &"      text viewport.pointer testId=\"pointer\"\n".repeat(8),
    )
}
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use std::path::{Path, PathBuf};
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/viewport")
}
fn publish(
    name: &str,
    source: &str,
    fragment: bool,
    development: bool,
) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    if name.starts_with("pointer") {
        std::fs::write(
            app.join("app.json"),
            include_str!("../../apps/web-fixture/viewport-pointer/app.json"),
        )
        .unwrap();
    } else {
        std::fs::copy(fixture().join("app.json"), app.join("app.json")).unwrap();
    }
    std::fs::write(app.join("app.contract"), source).unwrap();
    if name.starts_with("snapshot-") {
        std::fs::write(app.join("reply.json"), "\"Ready\"").unwrap();
        std::fs::write(app.join("app.json"), r#"{"name":"Viewport","app":{"id":"dev.exact.viewport","name":"Viewport"},"web":{"url_states":["/"],"snapshots":{"https://viewport.example/value":"reply.json"}}}"#).unwrap();
    }
    let result = exact_static_web::build(&exact_static_web::Build {
        app,
        out: temp.path().join(name),
        development,
        fragment: fragment.then(|| "mount".into()),
    });
    (temp, result)
}
#[test]
fn screen_reader_status_is_unknown_in_browser_documents() {
    let source = r#"type Window = { screenReader: string }
component App:
  resource viewport = exactViewport() as shape Window
  view:
    text viewport.screenReader
"#;
    for development in [false, true] {
        let (temp, result) = publish("reader", source, false, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read_to_string(temp.path().join("reader/index.html")).unwrap();
        assert!(html.contains(">unknown<"));
        let wrong = source.replace("screenReader: string", "screenReader: number");
        let (_, result) = publish("reader", &wrong, false, development);
        assert!(result.findings.iter().any(|finding| finding
            .message
            .contains("declare viewport.screenReader as string")
            && finding.range.is_some()));
    }
}

#[test]
fn arrangement_availability_is_false_in_browser_documents() {
    let source = r#"type Window = { arrangementAvailable: bool }
component App:
  resource viewport = exactViewport() as shape Window
  view:
    text (viewport.arrangementAvailable ? "Native panes" : "Authored panes")
"#;
    for development in [false, true] {
        let (temp, result) = publish("panes", source, false, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read_to_string(temp.path().join("panes/index.html")).unwrap();
        assert!(html.contains(">Authored panes<"));
        let wrong = source.replace(": bool", ": number");
        let (_, refusal) = publish("invalid", &wrong, false, development);
        assert_ne!(refusal.exit_code, 0);
    }
}

#[test]
fn viewport_unprovided_fields_and_embedded_mounts_are_refused() {
    let declarations = include_str!("fixtures/viewport/unprovided.contract");
    for field in exact_plan_analysis::viewport::FIELDS.iter().filter(|f| {
        ![
            "width",
            "height",
            "devicePixelRatio",
            "pointer",
            "accessibilityTextSize",
            "arrangementAvailable",
            "screenReader",
            "prefersColorScheme",
            "prefersContrast",
            "prefersReducedMotion",
            "prefersReducedTransparency",
            "displayMode",
            "keyboardHeight",
            "safeAreaTop",
            "safeAreaRight",
            "safeAreaBottom",
            "safeAreaLeft",
        ]
        .contains(f)
            && !TOPOLOGY_FIELDS.iter().any(|(field, ..)| field == *f)
    }) {
        let declaration = declarations
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{field}:")))
            .map(str::to_owned)
            .unwrap_or(format!("  {field}: number,"));
        let source = format!("type Segment = {{ x: number, y: number, width: number, height: number }}\ntype Window = {{\n{declaration}\n}}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    text (viewport.{field} == viewport.{field} ? \"Probe\" : \"Missing\")\n");
        for development in [false, true] {
            let (_, result) = publish("refusal", &source, false, development);
            assert_ne!(result.exit_code, 0, "viewport.{field} must refuse");
            assert!(
                result.findings.iter().any(|finding| finding
                    .message
                    .contains(&format!("viewport.{field}"))
                    && finding.range.is_some()),
                "viewport refusal needs its declaration range"
            );
            let diagnostic = format!("{:?}", result.findings);
            assert!(
                diagnostic.contains(&format!("viewport.{field} is not provided on the web yet")),
                "{diagnostic}"
            );
            assert!(
                diagnostic.contains("width, height or pointer"),
                "remedy: {diagnostic}"
            );
        }
    }
    for (field, ty, _) in [
        ("width", "number", "390"),
        ("height", "number", "844"),
        ("screenReader", "string", "unknown"),
        ("prefersContrast", "string", "no-preference"),
    ]
    .into_iter()
    .chain(TOPOLOGY_FIELDS)
    {
        let source = format!("type Window = {{ {field}: {ty} }}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    text `${{viewport.{field}}}`\n");
        let (_, result) = publish("embedded", &source, true, false);
        assert_ne!(result.exit_code, 0);
        assert!(result
            .findings
            .iter()
            .any(|finding| finding.range.is_some()));
        let diagnostic = format!("{:?}", result.findings);
        assert!(
            diagnostic.contains("an embedded mount does not measure itself yet"),
            "{diagnostic}"
        );
        assert!(diagnostic.contains("standalone document"), "{diagnostic}");
    }
}

fn compressed(bytes: &[u8]) -> usize {
    use std::io::Write;
    let mut output = Vec::new();
    {
        let mut writer = brotli::CompressorWriter::new(&mut output, 4096, 11, 22);
        writer.write_all(bytes).unwrap();
    }
    output.len()
}
#[test]
fn viewport_bytes_and_seeded_growth() {
    let limits: toml::Value = recorded::ratchets();
    let mut failures = vec![];
    let pointer_eight = eight_pointer_reads();
    let pointer = [
        ("pointer", POINTER),
        ("pointer_style", POINTER_STYLE),
        ("pointer_eight", pointer_eight.as_str()),
    ];
    let size = ["presence", "style", "data"].map(|name| {
        (
            name,
            std::fs::read_to_string(fixture().join(format!("{name}.contract"))).unwrap(),
        )
    });
    for (name, source) in size
        .iter()
        .map(|(name, source)| (*name, source.as_str()))
        .chain(pointer)
    {
        let (temp, result) = publish(name, source, false, false);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = std::fs::read(temp.path().join(name).join("index.html")).unwrap();
        let row = &limits[format!("viewport_{name}")];
        let raw = row["raw"].as_integer().unwrap() as usize;
        let brotli = row["brotli"].as_integer().unwrap() as usize;
        let refuses = |bytes: &[u8]| bytes.len() > raw || compressed(bytes) > brotli;
        println!(
            "VIEWPORT_BYTES {name}: raw={} brotli={}",
            html.len(),
            compressed(&html)
        );
        if refuses(&html) {
            failures.push(format!("{name}: measured bytes exceed their row"));
        }
        let raw_seed = vec![b' '; raw + 1];
        let mut random = 0x12345678_u32;
        let compressed_seed = (0..raw)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 17;
                random ^= random << 5;
                b' ' + (random % 95) as u8
            })
            .collect::<Vec<_>>();
        assert!(compressed_seed.len() <= raw && compressed(&compressed_seed) > brotli);
        let acceptance = |check: &dyn Fn(&[u8]) -> bool| {
            !check(&html) && check(&raw_seed) && check(&compressed_seed)
        };
        if !refuses(&html) {
            assert!(
                acceptance(&refuses),
                "both independent growth seeds must refuse"
            );
            assert!(
                !acceptance(&|bytes| bytes.len() > raw),
                "deleting the Brotli leg must fail"
            );
            assert!(
                !acceptance(&|bytes| compressed(bytes) > brotli),
                "deleting the raw leg must fail"
            );
            println!("VIEWPORT_BYTE_SEEDS {name}: raw-only={} Brotli-only={}; deleting either comparison refuses", raw_seed.len(), compressed(&compressed_seed));
        }
        if name == "data" {
            let (width_temp, width_result) = publish("width", WIDTH_ONLY, false, false);
            assert_eq!(width_result.exit_code, 0);
            let width_html = std::fs::read(width_temp.path().join("width/index.html")).unwrap();
            println!(
                "VIEWPORT_WIDTH_DOCUMENT raw={} brotli={}",
                width_html.len(),
                compressed(&width_html)
            );
            let text = std::str::from_utf8(&width_html).unwrap();
            let start = text.find("let platformFrame=").unwrap();
            let marker = "r.addEventListener('exact-retire',platformRetire);";
            let end = text.find(marker).unwrap() + marker.len();
            let helper = &text.as_bytes()[start..end];
            println!(
                "VIEWPORT_HELPER raw={} brotli={}",
                helper.len(),
                compressed(helper)
            );
            let helper_row = &limits["viewport_helper"];
            if helper.len() > helper_row["raw"].as_integer().unwrap() as usize {
                failures.push("viewport helper raw bytes".into());
            }
            if compressed(helper) > helper_row["brotli"].as_integer().unwrap() as usize {
                failures.push("viewport helper Brotli bytes".into());
            }
            assert!(!text.contains("viewportSamples"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("; "));
}

#[test]
#[ignore = "requires a control publisher for the same viewport-free source"]
fn viewport_free_publication_matches_control_in_both_modes() {
    let source = "component App:\n  state count = 0\n  action add:\n    count = count + 1\n  view:\n    button press=add:\n      text \x60\x24{count}\x60\n";
    let control = PathBuf::from(
        std::env::var_os("EXACT_VIEWPORT_CONTROL")
            .expect("set EXACT_VIEWPORT_CONTROL to the control publisher"),
    );
    for (mode, development) in [("release", false), ("dev", true)] {
        let (temp, result) = publish(mode, source, false, development);
        assert_eq!(result.exit_code, 0);
        let expected = temp.path().join("control");
        let mut publish = std::process::Command::new(&control);
        publish.arg(temp.path().join("app")).arg(&expected);
        if development {
            publish.arg("dev");
        }
        let output = publish.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for file in ["index.html", "404.html"] {
            let control = std::fs::read(expected.join(file)).unwrap();
            let same = |bytes: &[u8]| {
                (control == bytes)
                    .then_some(())
                    .ok_or_else(|| format!("{mode}/{file} differs from the control publication"))
            };
            let mut bytes = std::fs::read(temp.path().join(mode).join(file)).unwrap();
            assert_eq!(same(&bytes), Ok(()));
            println!(
                "VIEWPORT_FREE_CONTROL {mode}/{file} {} identical bytes",
                bytes.len()
            );
            bytes[0] ^= 1;
            assert_eq!(
                same(&bytes),
                Err(format!(
                    "{mode}/{file} differs from the control publication"
                ))
            );
        }
    }
}

#[test]
fn viewport_publication() {
    for name in [
        "presence",
        "style",
        "motion",
        "contrast",
        "tints",
        "data",
        "gated",
        "refused",
        "references",
        "paged",
    ] {
        let source = std::fs::read_to_string(fixture().join(format!("{name}.contract"))).unwrap();
        for development in [false, true] {
            emit(
                &format!("{name}{}", if development { "-dev" } else { "" }),
                &source,
                development,
            );
        }
    }
    let keyed = include_str!("fixtures/viewport/keyed-gate.contract").replace(
        "https://viewport.example",
        &std::env::var("EXACT_VIEWPORT_ORIGIN").unwrap_or("https://viewport.example".into()),
    );
    emit("keyed-gate", &keyed, false);
    emit("keyed-gate-dev", &keyed, true);
    emit(
        "keyed-removal",
        r#"type Window = {
  width: number,
}
component App:
  resource viewport = exactViewport() as shape Window
  state shown = true
  action hide:
    shown = false
  view:
    column:
      text `${viewport.width}` testId="measured"
      button press=hide testId="hide":
        text "Hide"
      for id in (shown ? ["a"] : []) key=id:
        text id testId="removable"
"#,
        false,
    );
    let ratio = "type Window = {\n  width: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  derive ratio = 100 / viewport.width\n  view:\n    text `${ratio}` testId=\"ratio\"\n";
    emit("ratio", ratio, false);
    emit("ratio-dev", ratio, true);
    let header = "type Window = {\n  width: number,\n  height: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n";
    let cases = [
        ("paint-fields", format!("{header}  view:\n    column testId=\"content\":\n      text `${{viewport.height}}`\n      text (viewport.width >= 640 ? \"Wide\" : \"Narrow\")\n")),
        ("paint-document", format!("{header}  state count = 0\n  action add:\n    count = count + 1\n  view:\n    column testId=\"content\":\n      if top(nav).name == \"home\":\n        text (viewport.width >= 640 ? \"Wide\" : \"Narrow\")\n      else:\n        text `${{viewport.width}}`\n      button press=add:\n        text \"Add\"\n")),
        ("paint-navigate", include_str!("fixtures/viewport/paint-navigate.contract").to_owned()),
        ("paint-derive", format!("{header}  derive w = viewport.width\n  view:\n    column testId=\"content\":\n      text (w >= 640 ? \"Wide\" : \"Narrow\")\n")),
        ("paint-shared", format!("{header}  state label = \"Idle\"\n  action choose(w: number):\n    if w >= 640:\n      label = \"Wide\"\n  action higher(w: number):\n    if w >= 800:\n      label = \"Huge\"\n  view:\n    column testId=\"content\":\n      if top(nav).name == \"home\":\n        column:\n          button press=choose(0):\n            text label\n          button press=higher(viewport.width):\n            text \"High\"\n      else:\n        button press=choose(viewport.width):\n          text label\n")),
        ("paint-local", format!("{header}  state label = \"Narrow\"\n  action choose:\n    let w = viewport.width\n    if w >= 640:\n      label = \"Wide\"\n  view:\n    column testId=\"content\":\n      button press=choose:\n        text label\n")),
        ("paint-param", format!("{header}  state label = \"Narrow\"\n  action choose(w: number):\n    if w >= 640:\n      label = \"Wide\"\n  view:\n    column testId=\"content\":\n      button press=choose(viewport.width):\n        text label\n")),
    ];
    for (name, source) in cases {
        emit(name, &source, false);
        emit(&format!("{name}-dev"), &source, true);
    }
    for size in [8, 64] {
        let adoption = format!("type Window = {{ width: number }}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    column:\n      text (viewport.width >= 640 ? \"Wide\" : \"Narrow\") testId=\"class\"\n      for i in range({size}) key=i:\n        input aria-label=\"Draft\" testId=\"adopt-row\"\n");
        emit(&format!("adopt-{size}"), &adoption, false);
        emit(&format!("adopt-{size}-dev"), &adoption, true);
        let nested = adoption.replace(
            &format!("      for i in range({size}) key=i:\n        input"),
            &format!(
                "      for i in range(2) key=i:\n        for j in range({}) key=j:\n          input",
                size / 2
            ),
        );
        emit(&format!("adopt-nested-{size}"), &nested, false);
        emit(&format!("adopt-nested-{size}-dev"), &nested, true);

        let source=include_str!("fixtures/viewport/data.contract").replace("      text `${viewport.width},${viewport.height}` testId=\"size\"\n", "")
            .replace("      button press=add:", &format!("      text (viewport.width >= 800 ? \"Large\" : \"Small\") testId=\"second\"\n      for i in range({size}) key=i:\n        text `${{count}}` testId=\"retained\"\n      button press=add:"));
        emit(&format!("work-{size}"), &source, true);
        emit(&format!("work-{size}-release"), &source, false);
        let leaf=source.replace("text `${count}` testId=\"retained\"", "text label testId=\"retained\"").replace("  state count", "  state label = \"Before\"\n  action edit:\n    label = \"After\"\n  state count")
            .replace("      button press=add:", "      text label testId=\"label\"\n      button press=edit testId=\"edit\":\n        text \"Edit\"\n      button press=add:");
        emit(&format!("leaf-{size}"), &leaf, false);
        emit(&format!("leaf-{size}-dev"), &leaf, true);
        let refused=include_str!("fixtures/viewport/refused.contract").replace("      button press=fix:", &format!("      for i in range({size}) key=i:\n        text \"Stable\" testId=\"retained\"\n      button press=fix:"));
        emit(&format!("refused-list-{size}"), &refused, true);
        emit(&format!("refused-list-{size}-release"), &refused, false);
        let repair = refused
            .replace(
                "  state allowed",
                "  state label = \"Before\"\n  state allowed",
            )
            .replace(
                "    allowed = true",
                "    allowed = true\n    label = \"After\"",
            )
            .replace(
                "text \"Stable\" testId=\"retained\"",
                "text label testId=\"retained\"",
            );
        emit(&format!("refused-leaf-{size}"), &repair, false);
        emit(&format!("refused-leaf-{size}-dev"), &repair, true);
    }
}
fn emit(name: &str, source: &str, development: bool) {
    for two in [false, true] {
        let source = format!(
            "routes nav:\n  home \"/\" render=build\n{}{source}",
            if two {
                "  away \"/away\" render=build\n"
            } else {
                ""
            }
        );
        let (temp, result) = publish("site", &source, false, development);
        assert_eq!(
            result.exit_code, 0,
            "{name} two={two}: {:?}",
            result.findings
        );
        if let Some(out) = std::env::var_os("EXACT_VIEWPORT_OUTPUT") {
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(
                Path::new(&out).join(format!("{name}{}.html", if two { "-two" } else { "" })),
                std::fs::read(temp.path().join("site/index.html")).unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn safe_area_bands_are_selected_only_by_live_edge_reads() {
    let edges = [
        "safeAreaTop",
        "safeAreaRight",
        "safeAreaBottom",
        "safeAreaLeft",
    ];
    for development in [false, true] {
        let shape = WIDTH_ONLY.replace(
            "width: number,",
            "width: number, keyboardHeight: number, safeAreaTop: number, safeAreaRight: number, safeAreaBottom: number, safeAreaLeft: number,",
        );
        for field in ["width", "keyboardHeight"].into_iter().chain(edges) {
            let source = shape.replace("viewport.width", &format!("viewport.{field}"));
            let (temp, result) = publish("site", &source, false, development);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
            for edge in edges {
                let side = edge.strip_prefix("safeArea").unwrap().to_lowercase();
                assert_eq!(
                    html.contains(&format!("env(safe-area-inset-{side}")),
                    field == edge,
                    "{field} selects {edge}"
                );
            }
            if edges.contains(&field) {
                let (_, invalid) = publish(
                    "wrong",
                    &source.replace(&format!("{field}: number"), &format!("{field}: string")),
                    false,
                    development,
                );
                assert!(
                    invalid.findings.iter().any(|f| f
                        .message
                        .contains(&format!("declare viewport.{field} as number"))),
                    "{field} must be numeric"
                );
            }
            assert_eq!(
                html.contains("keyboard?.boundingRect"),
                field == "keyboardHeight",
                "{field}"
            );
        }
    }
}

#[test]
fn viewport_without_reads_has_no_helper_or_listener() {
    let plain = "component App:\n  view:\n    text \"Hello\"\n";
    let unused = "type Window = {\n  width: number,\n  prefersContrast: string,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  view:\n    text \"Hello\"\n";
    for roots in [1, 2] {
        let routes = format!(
            "routes nav:\n  home \"/\" render=build\n{}",
            if roots == 2 {
                "  away \"/away\" render=build\n"
            } else {
                ""
            }
        );
        let (plain_temp, plain_result) =
            publish("plain", &format!("{routes}{plain}"), false, false);
        let (unused_temp, unused_result) =
            publish("unused", &format!("{routes}{unused}"), false, false);
        assert_eq!(plain_result.exit_code, 0);
        assert_eq!(unused_result.exit_code, 0);
        let expected = std::fs::read(plain_temp.path().join("plain/index.html")).unwrap();
        let actual = std::fs::read(unused_temp.path().join("unused/index.html")).unwrap();
        assert_eq!(
            actual, expected,
            "an unread viewport costs no publication bytes"
        );
    }
}

#[test]
fn unread_viewport_beside_fetch_costs_nothing_before_admission() {
    let source = "type Window = {\n  width: number,\n}\nsource load() -> string:\n  url \"https://viewport.example/value\"\ncomponent App:\n  resource answer = load() as shape string\n  derive entry = top(nav)\n  view:\n    column:\n      text entry.name\n      text answer\n";
    for snapshot in [true, false] {
        for development in [false, true] {
            for position in ["  resource answer", "  view:"] {
                let plain = if snapshot {
                    format!(
                        "routes nav:\n  home \"/\" render=build\n{}",
                        source
                            .replace("  derive entry = top(nav)\n", "")
                            .replace("      text entry.name\n", "")
                    )
                } else {
                    format!("routes nav:\n  home \"/\" render=build:\n    away \"/away\" render=build\n{}", source.replace("  derive entry = top(nav)\n", "  state count = 0\n  action add:\n    count = count + 1\n").replace("      text entry.name", "      button press=add:\n        text `${count}`"))
                };
                let unused = plain.replace(
                    position,
                    &format!("  resource viewport = exactViewport() as shape Window\n{position}"),
                );
                let name = if snapshot { "snapshot-plain" } else { "plain" };
                let (a, ar) = publish(name, &plain, snapshot, development);
                let (b, br) = publish(name, &unused, snapshot, development);
                assert_eq!(ar.exit_code, 0, "{:?}", ar.findings);
                assert_eq!(br.exit_code, 0, "{:?}", br.findings);
                if development {
                    continue;
                }
                let page = Path::new(name).join("index.html");
                let expected = std::fs::read_to_string(a.path().join(&page)).unwrap();
                let actual = std::fs::read_to_string(b.path().join(page)).unwrap();
                let at = expected
                    .bytes()
                    .zip(actual.bytes())
                    .position(|(a, b)| a != b)
                    .unwrap_or(0);
                assert!(
                    actual == expected,
                    "snapshot={snapshot} dev={development} position={position}: {} != {}",
                    &actual[at.saturating_sub(50)..(at + 180).min(actual.len())],
                    &expected[at.saturating_sub(50)..(at + 180).min(expected.len())]
                );
            }
        }
    }
}

#[test]
fn viewport_publication_pointer() {
    let repeated = eight_pointer_reads();
    let topology = pointer_style_with_topology();
    let compare = POINTER
        .replace("  view:\n", "  derive isCoarse = viewport.pointer == \"coarse\"\n  state answer = \"Unrecorded\"\n  action remember(coarse: bool):\n    answer = coarse ? \"coarse\" : \"other\"\n  view:\n")
        .replace("text viewport.pointer", "text (isCoarse ? \"coarse\" : \"other\")")
        + "      button press=remember(isCoarse) testId=\"pointer-call\":\n        text \"list.addEventListener('change',platformChanged)\"\n      text answer testId=\"pointer-answer\"\n";
    let refused = POINTER.replace(
        "  view:\n",
        "  state armed = false\n  action arm:\n    armed = true\n  derive division = 100 / (armed && viewport.pointer != \"coarse\" ? 0 : 2)\n  view:\n",
    ) + "      button press=arm disabled=armed testId=\"pointer-arm\":\n        text \"Arm\"\n      text `${division}` testId=\"pointer-result\"\n";
    for development in [false, true] {
        let suffix = if development { "-dev" } else { "" };
        for (name, source) in [
            ("pointer", POINTER),
            ("pointer-eight", repeated.as_str()),
            ("pointer-style", POINTER_STYLE),
            ("pointer-style-topology", topology.as_str()),
            ("pointer-compare", compare.as_str()),
            ("pointer-refused", refused.as_str()),
        ] {
            emit(&format!("{name}{suffix}"), source, development);
        }
    }
}

const TOPOLOGY_DECLARATIONS: &str =
    "  devicePosture: string,\n  horizontalViewportSegments: number,\n  verticalViewportSegments: number,\n";

fn pointer_style_with_topology() -> String {
    POINTER_STYLE.replace(
        "  pointer: string,\n",
        &format!("  pointer: string,\n{TOPOLOGY_DECLARATIONS}"),
    )
}

#[test]
fn viewport_pointer_css_refuses_an_empty_placeholder() {
    let source = POINTER_STYLE.replace("as shape Window", "as shape Window else empty()");
    for development in [false, true] {
        let (_, result) = publish("pointer-style", &source, false, development);
        assert_ne!(
            result.exit_code, 0,
            "pointer CSS accepted an empty viewport placeholder"
        );
        assert!(
            result.findings.iter().any(|finding| finding
                .message
                .contains("exactViewport cannot use a placeholder. Remove the else clause")
                && finding.range.is_some()),
            "{:?}",
            result.findings
        );
    }
}

#[test]
fn viewport_pointer_css_ignores_unread_topology() {
    for fields in ["  devicePosture: string,\n", TOPOLOGY_DECLARATIONS] {
        let topology = POINTER_STYLE.replace(
            "  pointer: string,\n",
            &format!("  pointer: string,\n{fields}"),
        );
        // Keep the published source positions fixed when comparing executable bytes.
        let padding = fields.replace(|c: char| c != '\n', " ");
        let aligned = POINTER_STYLE.replace(
            "  pointer: string,\n",
            &format!("  pointer: string,\n{padding}"),
        );
        for development in [false, true] {
            let html = |source| {
                let (temp, result) = publish("pointer-style", source, false, development);
                assert_eq!(result.exit_code, 0, "{:?}", result.findings);
                std::fs::read(temp.path().join("pointer-style/index.html")).unwrap()
            };
            let baseline = html(POINTER_STYLE);
            let extended = html(&topology);
            assert!(
                development || !extended.windows(7).any(|bytes| bytes == b"<script"),
                "an unread topology field adds activation script to pointer CSS"
            );
            assert!(
            extended == html(&aligned),
            "unread topology changes pointer CSS publication (dev={development}): {} vs {} bytes",
            extended.len(),
            baseline.len()
        );
            println!(
                "pointer CSS, {} unread field(s), development={development}: {} -> {} bytes",
                fields.lines().count(),
                baseline.len(),
                extended.len()
            );
        }
    }
}

const TOPOLOGY_FIELDS: [(&str, &str, &str); 3] = [
    ("devicePosture", "string", "continuous"),
    ("horizontalViewportSegments", "number", "1"),
    ("verticalViewportSegments", "number", "1"),
];

fn topology_source(fields: &[usize], size: usize, width: bool) -> String {
    let mut source = String::from("type Window = {\n");
    if width {
        source.push_str("  width: number,\n");
    }
    for (id, (field, ty, _)) in TOPOLOGY_FIELDS.iter().enumerate() {
        if fields.contains(&id) || fields.is_empty() {
            source.push_str(&format!("  {field}: {ty},\n"));
        }
    }
    source.push_str("}\ncomponent App:\n  resource viewport = exactViewport() as shape Window\n  state rowLabel = \"Row\"\n  view:\n    column:\n");
    if width {
        source.push_str("      text `${viewport.width}` testId=\"width\"\n");
    }
    for &id in fields {
        let (field, _, _) = TOPOLOGY_FIELDS[id];
        source.push_str(&format!(
            "      text `${{viewport.{field}}}` testId=\"{field}\"\n"
        ));
    }
    source.push_str(
        "      text \"function platformTopologyChanged(){platformChanged();}\" testId=\"marker\"\n",
    );
    if size != 0 {
        source.push_str(&format!(
            "      for i in range({size}) key=i:\n        text rowLabel testId=\"row\"\n"
        ));
    }
    source
}

fn gated_topology_source(gate: &str, through_derive: bool) -> String {
    let mut source = topology_source(&[], 0, true);
    source.insert_str(0, "type Measured = {\n  width: number,\n}\n");
    let derive = if through_derive {
        "  derive foldGate = viewport.devicePosture == \"folded\"\n"
    } else {
        ""
    };
    source = source.replace(
        "  view:\n",
        &format!(
            "{derive}  resource measured = exactViewport(){gate} as shape Measured\n  view:\n"
        ),
    );
    if through_derive {
        source = source.replace(
            "  view:\n",
            "  derive measuredWidth = measured.width\n  view:\n",
        );
        source.push_str("      text `${measuredWidth}` testId=\"measured\"\n");
    } else {
        source.push_str("      text `${measured.width}` testId=\"measured\"\n");
    }
    source
}

#[test]
fn viewport_gate_without_facts_keeps_the_guard_bytes() {
    let sources = ["", " when rowLabel == \"Row\""].map(|gate| gated_topology_source(gate, false));
    for development in [false, true] {
        let guards = sources.each_ref().map(|source| {
            let (temp, result) = publish("site", source, false, development);
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
            let guards = html
                .split("<script>")
                .filter_map(|script| script.split_once("</script>").map(|(script, _)| script))
                .filter(|script| script.contains("guard.dataset.exactViewportPending"))
                .collect::<Vec<_>>();
            assert_eq!(guards.len(), 1);
            guards[0].to_owned()
        });
        use sha2::{Digest, Sha256};
        const BASE: &str = "a6869702cb78c9d3145751d51da6a66872f869e98c56eb6410ca5576fa90d522";
        let digest = |guard: &str| format!("{:x}", Sha256::digest(guard.as_bytes()));
        for guard in guards {
            assert_eq!(
                digest(&guard),
                BASE,
                "viewport first-paint guard differs from the base publisher"
            );
            assert_ne!(
                digest(&(guard + "\n")),
                BASE,
                "a changed guard must differ from the base publisher"
            );
        }
    }
}

#[test]
fn viewport_topology_comparisons() {
    use exact_plan::Opcode::{self, Eq, Ge, Gt, Le, Lt, Ne};
    use exact_plan_analysis::{
        viewport::{Posture, Viewport},
        viewport_reads::{Comparison, Constant},
    };
    let operators: [(&str, Opcode); 6] = [
        ("<", Lt),
        ("<=", Le),
        (">", Gt),
        (">=", Ge),
        ("==", Eq),
        ("!=", Ne),
    ];
    let baked = Viewport::default();
    let mut cases = Vec::new();
    let mut failures = Vec::new();
    for (axis, (field, ty, _)) in TOPOLOGY_FIELDS.into_iter().enumerate() {
        let mut changed = baked;
        match axis {
            0 => changed.fold.posture = Posture::Folded,
            1 => changed.fold.cols = 2,
            _ => changed.fold.rows = 2,
        }
        let constants = if axis == 0 {
            ["closed", "continuous", "folded", "ready"]
        } else {
            ["0", "1", "2", "3"]
        };
        for (symbol, op) in operators {
            for (constant_id, constant) in constants.into_iter().enumerate() {
                let (literal, constant) = if axis == 0 {
                    (format!(r#""{constant}""#), Constant::Str(constant.into()))
                } else {
                    (constant.into(), Constant::Number(constant.parse().unwrap()))
                };
                let comparison = Comparison {
                    fact: field,
                    op,
                    constant,
                };
                let before = comparison.holds(&baked);
                let after = comparison.holds(&changed);
                let name = format!("comparison-{axis}-{op:?}-{constant_id}");
                for (kind, declarations, retained) in [
                    ("one", &[false][..], 0),
                    ("two", &[false, false][..], 0),
                    ("whole", &[true][..], 0),
                    ("whole-two", &[true, true][..], 0),
                    ("mixed-eight", &[false, false, true, true][..], 8),
                    ("mixed-sixty-four", &[false, false, true, true][..], 64),
                ] {
                    if retained != 0 && !(axis == 1 && op == Lt && [2, 3].contains(&constant_id)) {
                        continue;
                    }
                    let name = format!("{name}-{kind}");
                    let mut source = format!("type Window = {{ {field}: {ty} }}\ncomponent App:\n");
                    if retained != 0 {
                        source.push_str(&format!("  view:\n    column:\n      text \"Comparison\" testId=\"marker\"\n      for i in range({retained}) key=i:\n        Retained()\ncomponent Retained:\n"));
                    }
                    for i in 0..declarations.len() {
                        source.push_str(&format!(
                            "  resource viewport{i} = exactViewport() as shape Window\n"
                        ));
                    }
                    source.push_str(if retained == 0 {
                        "  view:\n    column:\n      text \"Comparison\" testId=\"marker\"\n"
                    } else {
                        "  view:\n    column testId=\"row\":\n"
                    });
                    for (i, whole) in declarations.iter().enumerate() {
                        source.push_str(&format!("      text (viewport{i}.{field} {symbol} {literal} ? \"yes\" : \"no\") testId=\"answer{i}\"\n"));
                        if *whole {
                            source.push_str(&format!(
                                "      text `${{viewport{i}.{field}}}` testId=\"whole{i}\"\n"
                            ));
                        }
                    }
                    cases.push(serde_json::json!({
                        "name": name, "axis": axis, "before": before, "after": after,
                        "whole": declarations, "retained": retained,
                    }));
                    for development in [false, true] {
                        let (temp, result) = publish("site", &source, false, development);
                        let mode = if development { "dev" } else { "release" };
                        if result.exit_code != 0 {
                            failures.push(format!("{name}-{mode}: {:?}", result.findings));
                        } else if let Some(out) = std::env::var_os("EXACT_VIEWPORT_TOPOLOGY_OUTPUT")
                        {
                            std::fs::copy(
                                temp.path().join("site/index.html"),
                                Path::new(&out).join(format!("{name}-{mode}-1.html")),
                            )
                            .unwrap();
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(cases.len(), 292, "generated comparison publication floor");
    if let Some(out) = std::env::var_os("EXACT_VIEWPORT_TOPOLOGY_OUTPUT") {
        std::fs::write(
            Path::new(&out).join("comparisons.json"),
            serde_json::to_vec(&cases).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn viewport_topology_publication() {
    let mut failures = Vec::new();
    for development in [false, true] {
        let mode = if development { "dev" } else { "release" };
        for (case, fields, size) in [
            ("posture", &[0][..], 0),
            ("posture-only", &[0][..], 0),
            ("horizontal", &[1][..], 0),
            ("vertical", &[2][..], 0),
            ("fold-eight", &[0, 1, 2][..], 8),
            ("fold-sixty-four", &[0, 1, 2][..], 64),
            ("width", &[][..], 0),
            ("refused", &[0, 1, 2][..], 0),
            ("presentation", &[0, 1, 2][..], 0),
            ("compare", &[][..], 0),
            ("gated-topology", &[][..], 0),
            ("gated-topology-derived", &[][..], 0),
        ] {
            for two in [false, true] {
                let away = if two {
                    "  away \"/away\" render=build\n"
                } else {
                    ""
                };
                let width = case != "posture-only";
                let mut view = topology_source(fields, size, width);
                match case {
                    "presentation" => view.push_str(concat!(
                        "      if viewport.devicePosture == \"folded\":\n",
                        "        text \"Folded pane\" testId=\"pane\"\n",
                        "      else:\n",
                        "        text \"Flat pane\" testId=\"pane\"\n",
                        "      text \"Topology style\" color=(viewport.horizontalViewportSegments > 1 ? \"red\" : \"blue\") testId=\"topology-style\"\n",
                    )),
                    "compare" => view.push_str(
                        "      text (viewport.horizontalViewportSegments < 3 ? \"Below three\" : \"Three or more\") testId=\"comparison\"\n",
                    ),
                    "gated-topology" => {
                        view = gated_topology_source(" when viewport.devicePosture == \"folded\"", false)
                    }
                    "gated-topology-derived" => view = gated_topology_source(" when foldGate", true),
                    _ => {}
                }
                if case == "refused" {
                    view = view.replace("  view:\n", concat!(
                        "  state allowed = false\n",
                        "  state witness = \"Kept\"\n",
                        "  state attempted = false\n",
                        "  derive ratio = 100 / (!allowed && viewport.devicePosture == \"folded\" ? 0 : 2)\n",
                        "  action fix:\n    allowed = true\n",
                        "  action abort:\n    attempted = true\n    witness = `${100 / (allowed ? 1 : 0)}`\n",
                        "  view:\n",
                    ));
                    view.push_str(concat!(
                        "      text `${ratio}` testId=\"ratio\"\n",
                        "      text witness testId=\"witness\"\n",
                        "      button press=fix testId=\"fix\":\n        text \"Allow\"\n",
                        "      button press=abort testId=\"abort\":\n        text \"Abort\"\n",
                    ));
                }
                let source = format!("routes nav:\n  home \"/\" render=build\n{away}{view}");
                let (temp, result) = publish("site", &source, false, development);
                let name = format!("{case}-{mode}-{}", if two { 2 } else { 1 });
                if result.exit_code != 0 {
                    failures.push(format!("{name}: {:?}", result.findings));
                    continue;
                }
                let read =
                    |path| std::fs::read_to_string(temp.path().join("site").join(path)).unwrap();
                let html = read("index.html");
                let has_baked = |field, expected| {
                    html.contains(&format!("data-testid=\"{field}\">{expected}</"))
                };
                for (field, _, expected) in fields
                    .iter()
                    .map(|i| TOPOLOGY_FIELDS[*i])
                    .chain(width.then_some(("width", "number", "390")))
                {
                    if !has_baked(field, expected) {
                        failures.push(format!("{name}: missing baked {field}={expected}"));
                    }
                }
                if let Some(out) = std::env::var_os("EXACT_VIEWPORT_TOPOLOGY_OUTPUT") {
                    let out = Path::new(&out);
                    std::fs::write(out.join(format!("{name}.html")), html).unwrap();
                    if two {
                        std::fs::write(
                            out.join(format!("{name}-away.html")),
                            read("away/index.html"),
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn viewport_select_classes_can_omit_each_others_styles() {
    let source = r#"type Window = { width: number }

style Compact
  min-height=46 padding="0 12px" border="1px solid #ddd"

style Wide
  text-align="start"

component App
  resource viewport = exactViewport() as shape Window
  state cuisine = ""
  action pick(value: string)
    cuisine = value
  view
    select value=cuisine change=pick aria-label="Cuisine"
      class=(viewport.width < 768 ? Compact : Wide)
      option "All Cuisines" value=""
      option "Pizza" value="pizza"
"#;
    let (temp, result) = publish("select-classes", source, false, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("select-classes/index.html")).unwrap();
    for declaration in [
        "min-height:46px;",
        "padding-left:12px;",
        "text-align:start;",
    ] {
        assert!(html.contains(declaration), "missing {declaration}");
    }
    assert!(!html.contains("min-height:unset;"));
    assert!(!html.contains("text-align:unset;"));
}
