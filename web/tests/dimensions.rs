use contract_lower::{style_names::STYLE_NAMES, tags::AttrTarget};
use exact_kernel_style::{
    style::Rect,
    style_tree::{StyleOp as Op, StyleTree},
    Dimension, Env, NodeType, RowValue, StyleId, StyleProps, StyleValue,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

#[path = "dimensions/regressions.rs"]
mod regressions;
#[path = "dimensions/writers.rs"]
mod writers;

const FORMS: &[(&str, &str)] = &[
    ("gutter", "max(0px, calc((100% - 480px) / 2))"),
    (
        "safe",
        "calc(env(-exact-safe-area-corners-inset-top) + 8px)",
    ),
    ("local", "calc(var(--exact-safe-area-inset-left) + 8px)"),
    (
        "readable",
        "max(calc(env(-exact-safe-area-corners-inset-left) + 16px), env(-exact-readable-content-corners-inset-left))",
    ),
    (
        "margins",
        "max(0px, calc(env(-exact-readable-content-corners-inset-left) - env(-exact-layout-margins-corners-inset-left)))",
    ),
    ("segment", "env(viewport-segment-left 1 0)"),
    (
        "fallback",
        "calc(env(viewport-segment-left 1 0, env(-exact-layout-margins-inset-left)) + 5px)",
    ),
    ("fallback-local", "env(viewport-segment-left 1 0, var(--exact-safe-area-inset-left))"),
    ("fallback-number", "env(viewport-segment-left 1 0, 41px)"),
    ("percent", "25%"),
    (
        "nested",
        "clamp(3px, min(calc((10vw + 18px) / 2), 100px), 200px)",
    ),
    ("signed", "calc(8px - 2vw)"),
    ("absolute", "1in"),
    ("bad-unit", "calc(1qu + 2px)"),
    ("bad-text", "not a length"),
    ("bad-env", "calc(env(-exact-unknown-inset-left) + 5px)"),
];
const BASIS: f32 = 600.;
const MANIFEST: &str = r#"{"name":"Dimension comparison","app":{"id":"dev.exact.dimensions","name":"Dimension comparison"}}"#;
const SHEET: &str = include_str!("dimensions/sheet-stop.contract");
const SHEET_NODE: &str = r#"column id="note-sheet" testId="note-sheet" height=sheetPx"#;
const SHEET_ASSIGNMENT: &str = "sheetPx = sheetStop(height + velocity * 0.15)";

#[test]
fn finite_sheet_stops_publish_in_both_modes() {
    let mut failures = Vec::new();
    let (function, component) = SHEET.split_once("\n\n").unwrap();
    let imported = format!(
        "use sheetStop as stop from \"./stops.contract\"\n\n{}",
        component.replace("sheetStop(", "stop(")
    );
    for (mode, development) in [("release", false), ("development", true)] {
        let mut cases = vec![
            (
                "200".into(),
                SHEET.replace("state sheetPx = 400", "state sheetPx = 200"),
            ),
            (
                "350".into(),
                SHEET.replace("state sheetPx = 400", "state sheetPx = 350"),
            ),
            ("400".into(), SHEET.into()),
            (
                "wrong-stop".into(),
                SHEET.replace("? 200 : 400", "? 240 : 400"),
            ),
            ("limit".into(), sheet_with_alternatives(16)),
            ("continuous".into(), sheet_with_alternatives(17)),
            (
                "computed".into(),
                SHEET.replace(SHEET_ASSIGNMENT, "sheetPx = height + velocity * 0.15"),
            ),
            ("imported".into(), imported.clone()),
        ];
        for shell in ["standalone", "scroller", "one-route", "two-routes"] {
            for size in [8, 64] {
                cases.push((format!("{shell}-{size}"), sheet_with_rows(shell, size)));
            }
        }
        for (case, source) in cases {
            let imports = [("stops.contract", function)];
            let imports = if case == "imported" {
                &imports[..]
            } else {
                &[]
            };
            let (dir, result) = publish_with_sources(&source, development, imports);
            if result.exit_code != 0 {
                failures.extend(
                    result
                        .findings
                        .iter()
                        .flat_map(exact_op::every)
                        .map(|d| format!("{mode} {case}: {} {:?}", d.message, d.range)),
                );
                continue;
            }
            let document = html(dir.path());
            let bytes = document.as_bytes();
            if case == "400" {
                let files = result.result["files"].as_array().unwrap();
                let document = files.iter().find(|f| f["file"] == "index.html").unwrap();
                let total = |key: &str| files.iter().map(|f| f[key].as_u64().unwrap()).sum::<u64>();
                assert_eq!(document["raw"].as_u64().unwrap(), bytes.len() as u64);
                println!(
                    "SHEET_BYTES {mode}: index.html raw={} Brotli={}; {} files raw={} Brotli={}",
                    document["raw"],
                    document["brotli"],
                    files.len(),
                    total("raw"),
                    total("brotli")
                );
            }
            if let Some(path) = std::env::var_os("EXACT_DIMENSION_SHEET") {
                fs::write(Path::new(&path).join(format!("{mode}-{case}.html")), bytes).unwrap();
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn sheet_with_rows(shell: &str, size: usize) -> String {
    let routes = match shell {
        "one-route" => "routes nav:\n  home \"/\" render=build\n",
        "two-routes" => "routes nav:\n  home \"/\" render=build\n  other \"/other\" render=build\n",
        _ => "",
    };
    let rows = (0..size)
        .map(|i| format!("      text \"Row\" testId=\"retained-{i}\"\n"))
        .collect::<String>();
    let sheet = if shell == "scroller" {
        SHEET
            .replace(
                r#"column testId="holder""#,
                r#"column height=1600 overflow-y="auto" testId="holder""#,
            )
            .replace("height=sheetPx", "height=sheetPx flex-shrink=0")
    } else {
        SHEET.into()
    };
    format!("{routes}{sheet}{rows}")
}

#[test]
fn finite_stops_still_bound_padding() {
    let writer = "value needs finite constant alternatives; assign the result of a pure function with two constant numeric arms";
    let mut cases = [
        "height + velocity * 0.15",
        "height",
        "turns",
        "height < 300 ? 200 : 400",
    ]
    .into_iter()
    .map(|rhs| {
        (
            rhs,
            SHEET.replace(SHEET_ASSIGNMENT, &format!("sheetPx = {rhs}")),
            writer,
        )
    })
    .collect::<Vec<_>>();
    cases.extend([
        (
            "second writer",
            SHEET.replace("turns = turns + 1", "sheetPx = sheetPx + 1"),
            writer,
        ),
        (
            "unbound writer",
            SHEET.replace("  view:", "  action unbound:\n    sheetPx = 300\n  view:"),
            writer,
        ),
        (
            "open function arm",
            SHEET.replace("? 200 : 400", "? projected : 400"),
            "value needs finite constant alternatives; make both arms of the writer's conditional function constant numbers",
        ),
        (
            "resource delivery",
            format!("source load() -> number:\n  url \"https://dimensions.example/reply\"\ncomponent Sheet:\n  resource sheetPx = load() as shape number else empty()\n  view:\n    column:\n      {SHEET_NODE}\n"),
            "value needs finite constant alternatives; resource delivery can supply an unbounded length",
        ),
        (
            "persisted state",
            SHEET.replace("state sheetPx = 400", "state sheetPx = 400 persist"),
            "value needs finite constant alternatives; remove persist from the length's state slot",
        ),
        (
            "instance state",
            SHEET.replace("component Sheet:", "component Root:\n  view:\n    column:\n      for row in [0] key=row:\n        Sheet()\n\ncomponent Sheet:"),
            "value needs finite constant alternatives; use a root-owned state slot for the length",
        ),
        (
            "alternative limit",
            sheet_with_alternatives(17),
            "value needs finite constant alternatives; use at most 16 distinct numeric values for the length",
        ),
    ]);
    let mut failures = Vec::new();
    for development in [false, true] {
        for (case, source, expected) in &cases {
            let padding = SHEET_NODE.replace("height=", "padding-top=");
            let source = source.replace(SHEET_NODE, &padding);
            let (app, result) = publish(&source, development);
            let at = source
                .find("padding-top=")
                .expect("the length site is present");
            let file = format!(
                "{}/app.contract",
                app.path().file_name().unwrap().to_str().unwrap()
            );
            let range = exact_diag::Range::in_text(file, &source, at, at + "padding-top".len());
            let diagnostics = result
                .findings
                .iter()
                .flat_map(exact_op::every)
                .collect::<Vec<_>>();
            if result.exit_code == 0
                || app.path().join("site").exists()
                || !diagnostics.iter().any(|d| {
                    d.id == "web.static-required"
                        && d.message == *expected
                        && d.range.as_ref() == Some(&range)
                })
            {
                failures.push(format!("development={development} {case}: expected {expected:?} at {range:?}, got {diagnostics:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn sheet_with_alternatives(count: usize) -> String {
    let mut declarations = String::new();
    let mut stores = String::new();
    for index in 0..count - 2 {
        declarations.push_str(&format!(
            "fn stop{index}(height: number) -> number = height < 300 ? {} : 400\n",
            201 + index
        ));
        stores.push_str(&format!("\n    sheetPx = stop{index}(height)"));
    }
    format!("{declarations}{SHEET}")
        .replace(SHEET_ASSIGNMENT, &format!("{SHEET_ASSIGNMENT}{stores}"))
}

fn publish(source: &str, development: bool) -> (tempfile::TempDir, exact_op::Envelope) {
    publish_with_sources(source, development, &[])
}

fn publish_with_sources(
    source: &str,
    development: bool,
    imports: &[(&str, &str)],
) -> (tempfile::TempDir, exact_op::Envelope) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("app.json"), MANIFEST).unwrap();
    fs::write(dir.path().join("app.contract"), source).unwrap();
    for (name, text) in imports {
        fs::write(dir.path().join(name), text).unwrap();
    }
    let envelope = build(dir.path(), &dir.path().join("site"), development);
    (dir, envelope)
}

fn build(app: &Path, out: &Path, development: bool) -> exact_op::Envelope {
    exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    })
}

fn html(dir: &Path) -> String {
    fs::read_to_string(dir.join("site/index.html")).unwrap()
}

fn env(segmented: bool) -> Env {
    let env = Env {
        viewport_width: 1000.,
        viewport_height: 800.,
        ..Default::default()
    }
    .with_insets(11., 13., 17., 19.);
    if !segmented {
        return env;
    }
    env.with_segments(
        2,
        1,
        vec![
            Rect {
                x: 0.,
                y: 0.,
                width: 480.,
                height: 800.,
            },
            Rect {
                x: 520.,
                y: 0.,
                width: 480.,
                height: 800.,
            },
        ],
    )
}

fn dimension_style(row: StyleId, value: &str) -> Result<StyleProps, String> {
    let mut style = StyleProps::default();
    style
        .set_dynamic(row, &StyleValue::Text(value.into()))
        .map_err(|err| format!("{err:?}"))?;
    Ok(style)
}

fn kernel_length(mut env: Env, style: StyleProps, nested: bool) -> (Env, f32) {
    env.viewport_width = 1000.;
    env.viewport_height = 800.;
    let mut tree = StyleTree::new();
    tree.set_env(env);
    let resolved_env = tree.env_with_root_insets();
    let tested = if nested { 2 } else { 1 };
    let mut ops = (1..=tested)
        .map(|id| Op::CreateView {
            id,
            node_type: NodeType::View,
        })
        .collect::<Vec<_>>();
    if nested {
        let mut holder = dimension_style(StyleId::Height, "600px").unwrap();
        holder
            .set_dynamic(StyleId::Width, &StyleValue::Number(600.))
            .unwrap();
        ops.extend([
            Op::SetStyle {
                id: 1,
                patch: Box::new(holder),
            },
            Op::SetChildren {
                id: 1,
                children: vec![tested],
            },
        ]);
    }
    ops.extend([
        Op::SetStyle {
            id: tested,
            patch: Box::new(style),
        },
        Op::AttachRoot { id: 1 },
    ]);
    tree.apply(&ops).unwrap();
    let mut frames = std::collections::HashMap::new();
    contract::testing::compute_layout(&tree, 1, 1000., 800., &mut frames).unwrap();
    let height = frames.get(&tested).map_or(0.0, |f| f.height);
    (resolved_env, height)
}

fn expected(row: StyleId, text: &str, env: &Env) -> Result<(f32, bool), String> {
    let mut style = dimension_style(row, text)?;
    let RowValue::Dimension(value) = style.get(row) else {
        panic!("{} changed codec", row.name())
    };
    assert!(!matches!(value, Dimension::Auto));
    let (local, _) = kernel_length(env.clone(), style.clone(), true);
    let defaults = style.env_resolved(&local);
    let RowValue::Dimension(value) = defaults.get(row) else {
        panic!(
            "{} changed codec after resolving the environment",
            row.name()
        )
    };
    let initial = matches!(defaults, std::borrow::Cow::Owned(_));
    if initial {
        assert_eq!(
            RowValue::Dimension(value.clone()),
            StyleProps::default().get(row)
        );
    }
    let resolved = value.at_basis(&local, BASIS);
    let admits_negative = style.set_dynamic(row, &StyleValue::Number(-1.)).is_ok();
    let pixels = if admits_negative {
        resolved
    } else {
        resolved.max(0.)
    };
    Ok((pixels, initial))
}

fn excluded(field: &str) -> Option<&'static str> {
    if field.starts_with("hit_slop_") {
        Some("host hit testing has no CSS property")
    } else if field.starts_with("local_inset_") {
        Some("custom properties use the separate inherited owner test")
    } else if field == "baseline_shift" {
        Some("inline atoms need the paragraph atom projection")
    } else if field == "contain_intrinsic_height" {
        Some("authored grammar requires `none` or `auto <n>px`, not bare lengths")
    } else {
        None
    }
}

fn property(row: StyleId) -> &'static str {
    STYLE_NAMES
        .iter()
        .find_map(|(name, origin, target)| match target {
            AttrTarget::Styles([id]) if *id == row && origin.starts_with("css ") => Some(*name),
            _ => None,
        })
        .unwrap_or_else(|| panic!("dimension {} has no CSS probe", row.name()))
}

fn svg_tag(row: StyleId) -> Option<&'static str> {
    use StyleId::*;
    match row {
        Cx | Cy | R => Some("circle"),
        X | Y | Rx | Ry => Some("rect"),
        _ => None,
    }
}

fn node(row: StyleId, declaration: &str, id: &str) -> String {
    if let Some(tag) = svg_tag(row) {
        format!("      svg width=600 height=600:\n        {tag} testId=\"{id}\" {declaration}\n")
    } else {
        format!("      box testId=\"{id}\" {declaration}\n")
    }
}

fn fixture_start() -> String {
    "component Dimensions:\n  view:\n    column width=600 height=600 testId=\"holder\":\n".into()
}

fn dimension_rows() -> Vec<StyleId> {
    let schema: Value =
        serde_json::from_str(include_str!("../../kernel/tables/schema.json")).unwrap();
    schema["styles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["codec"] == "dimension")
        .map(|row| StyleId::from_bit(row["bit"].as_u64().unwrap() as u32).unwrap())
        .collect()
}

#[test]
fn dimensions_from_the_schema() {
    if std::env::var("EXACT_STRICT_LOCAL_INSETS").as_deref() != Ok("1") {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "dimensions_from_the_schema", "--nocapture"])
            .env("EXACT_STRICT_LOCAL_INSETS", "1")
            .status()
            .unwrap();
        assert!(
            status.success(),
            "schema dimension oracle under strict local insets"
        );
        return;
    }
    exact_kernel_style::style::link_segments();
    let rows = dimension_rows();
    let environment = env(true);
    let mut failures = Vec::new();
    let mut browser = BTreeMap::<String, Vec<Value>>::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let (mut accepted, mut refused, mut omitted) = (0, 0, 0);
        for (form, value, segmented) in FORMS.iter().flat_map(|&(form, value)| {
            [true, false]
                .into_iter()
                .map(move |segmented| (form, value, segmented))
        }) {
            let environment = if segmented {
                environment.clone()
            } else {
                env(false)
            };
            let mut source = fixture_start();
            let mut probes = Vec::new();
            for &row in &rows {
                if let Some(reason) = excluded(row.name()) {
                    if development && segmented && form == FORMS[0].0 {
                        println!("DIMENSION_OMITTED {}: {reason}", row.name());
                    }
                    omitted += 1;
                    continue;
                }
                let css = property(row);
                let id = format!("{}-{form}", row.name());
                let declaration = format!("{css}={}", json!(value));
                match expected(row, value, &environment) {
                    Ok((pixels, initial)) => {
                        source.push_str(&node(row, &declaration, &id));
                        probes.push(
                            json!({"id": id, "css": css, "pixels": pixels, "initial": initial}),
                        );
                    }
                    Err(reason) => {
                        let mut invalid = fixture_start();
                        invalid.push_str(&node(row, &declaration, &id));
                        let (dir, result) = publish(&invalid, development);
                        if dir.path().join("site").exists()
                            || result.exit_code != 1
                            || !result.findings.iter().any(|d| {
                                d.message.contains(css)
                                    && !d.fixes.is_empty()
                                    && (form != "bad-env"
                                        || d.message.contains("-exact-unknown-inset-left"))
                            })
                        {
                            failures.push(format!(
                                "{mode} {id}: expected {reason}, got {:?}",
                                result.findings
                            ));
                        } else {
                            refused += 1;
                        }
                    }
                }
            }
            if probes.is_empty() {
                continue;
            }
            let (dir, result) = publish(&source, development);
            if result.exit_code == 0 {
                accepted += probes.len();
                browser
                    .entry(mode.into())
                    .or_default()
                    .push(json!({"form": form, "segmented": segmented, "html": html(dir.path()), "probes": probes}));
            } else {
                failures.push(format!(
                    "{mode} {form}: {}",
                    serde_json::to_string(&result.findings).unwrap()
                ));
            }
        }
        println!(
            "DIMENSION_MATRIX {mode} rows={} accepted={accepted} refused={refused} omitted={omitted}",
            rows.len()
        );
        if accepted < 1050 || refused < 270 {
            failures.push(format!(
                "{mode}: need at least 1050 accepted and 270 refused cases"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_MATRIX") {
        fs::write(path, serde_json::to_vec(&browser).unwrap()).unwrap();
    }
}

fn live_fixture(count: usize, selected: bool, shell: &str) -> String {
    let rows = (0..count)
        .map(|id| format!("DimensionRow(id={id})"))
        .collect::<Vec<_>>()
        .join(", ");
    let routes = match shell {
        "one-route" => "routes nav:\n  home \"/\" render=build\n",
        "two-routes" => "routes nav:\n  home \"/\" render=build\n  other \"/other\" render=build\n",
        _ => "",
    };
    let scroll = if shell == "scroller" {
        r#"height=120 overflow-y="auto""#
    } else {
        "height=600"
    };
    format!(
        r#"{routes}type DimensionRow = {{ id: number }}
component Dimensions:
  state selected = {selected}
  state stretched = false
  state turns = 0
  derive selectedLength = selected ? "max(0px, calc((100% - 480px) / 2))" : "calc(env(-exact-safe-area-corners-inset-left) + 8px)"
  derive interpolated = `min(100px, ${{selectedLength}})`
  derive kept = turns >= 0 ? "calc(env(-exact-layout-margins-inset-left) + 10px)" : "10px"
  derive span = stretched ? "240px" : "200px"
  action toggle:
    selected = !selected
  action stretch:
    stretched = !stretched
  action quiet:
    turns = turns + 1
  action refuse(divisor: number):
    selected = !selected
    turns = turns / divisor
  view:
    column width=600 {scroll} testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
      button press=stretch testId="stretch":
        text "Stretch"
      button press=quiet testId="quiet":
        text "Quiet"
      button press=refuse(0) testId="refuse":
        text "Refuse"
      text `${{turns}}` testId="turns"
      text "authored env( and calc(" testId="marker"
      for row in [{rows}] key=row.id:
        column testId=`row-${{row.id}}` padding-left=(row.id == 0 ? interpolated : kept) width=(row.id == 0 ? span : "200px") height=20 flex-shrink=0
"#
    )
}

const BOUND_VALUES: [&str; 2] = [
    "min(100px, env(viewport-segment-left 1 0))",
    "min(100px, calc(env(-exact-readable-content-inset-left) + 13px))",
];

fn bound_schema_fixture(selected: bool) -> (String, [Vec<Value>; 2]) {
    let mut source = format!(
        r#"component Dimensions:
  state selected = {selected}
  derive length = selected ? "calc(env(-exact-readable-content-inset-left) + 13px)" : "env(viewport-segment-left 1 0)"
  derive interpolated = `min(100px, ${{length}})`
  action toggle:
    selected = !selected
  view:
    column width=600 height=600 testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
"#
    );
    let mut probes = [Vec::new(), Vec::new()];
    let environment = env(true);
    for row in dimension_rows()
        .into_iter()
        .filter(|row| excluded(row.name()).is_none())
    {
        let css = property(row);
        let id = row.name();
        source.push_str(&node(row, &format!("{css}=interpolated"), id));
        for (probes, value) in probes.iter_mut().zip(BOUND_VALUES) {
            let (pixels, initial) = expected(row, value, &environment).unwrap();
            assert!(!initial);
            probes.push(json!({"id": id, "css": css, "pixels": pixels}));
        }
    }
    (source, probes)
}

fn hidden_fixture(open: bool, wide: bool) -> String {
    format!(
        r#"component Dimensions:
  state open = {open}
  state wide = {wide}
  derive length = wide ? "calc(var(--exact-safe-area-inset-left) + 51px)" : "30px"
  action reveal:
    open = !open
  action resize:
    wide = !wide
  view:
    column testId="holder":
      button press=reveal testId="reveal":
        text "Reveal"
      button press=resize testId="resize":
        text "Resize"
      if open:
        box width=length height=20 testId="hidden-length"
"#
    )
}

fn shared_condition_fixture(count: usize, selected: bool) -> String {
    let repeated = "${piece}".repeat(count);
    format!(
        r#"component Dimensions:
  state selected = {selected}
  derive prefix = selected ? "calc(10px" : "20"
  derive piece = !selected ? "" : " + 1px"
  derive suffix = selected ? ")" : "px"
  derive length = `${{prefix}}{repeated}${{suffix}}`
  action toggle:
    selected = !selected
  view:
    column testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
      box width=length height=20 testId="shared-length"
"#
    )
}

fn enclosing_choice(count: usize, mask: usize, written: bool, property: &str) -> String {
    let mut source = String::from("component Dimensions:\n");
    let mut interpolation = String::new();
    for i in 0..count {
        let selected = mask & (1 << i) != 0;
        source.push_str(&format!(
            "  state flag{i} = {selected}\n  derive part{i} = flag{i} ? \"1\" : \"bad\"\n"
        ));
        interpolation.push_str(&format!("${{part{i}}}"));
    }
    let mut choice = format!("`{interpolation}px`");
    for i in (0..count).rev() {
        choice = format!("(flag{i} ? {choice} : \"20px\")");
    }
    if written {
        source.push_str("  action toggle:\n");
        for i in 0..count {
            source.push_str(&format!("    flag{i} = !flag{i}\n"));
        }
    }
    source.push_str(&format!(
        "  view:\n    column testId=\"holder\":\n      box testId=\"length\" {property}={choice} flex-shrink=0\n"
    ));
    if written {
        source.push_str("      button press=toggle testId=\"toggle\":\n        text \"Toggle\"\n");
    }
    source
}

fn immutable_length(selected: bool, property: &str) -> String {
    format!(
        "component Dimensions:\n  state flag = {selected}\n  view:\n    column testId=\"holder\":\n      box testId=\"length\" {property}=(flag ? \"12px\" : \"20px\") flex-shrink=0\n"
    )
}

fn constant_arm(kind: &str) -> String {
    let mut source = String::from(
        "component Dimensions:\n  state count = 0\n  action bump:\n    count = count + 1\n  view:\n    column testId=\"holder\":\n      button press=bump:\n        text `${count}`\n",
    );
    let (arm, indent) = match kind {
        "when" => ("      if false:\n", 8),
        "each" => ("      for row in (true ? [] : [0]) key=row:\n", 8),
        "match-some" => ("      match some(2):\n        case some(v):\n          text \"Selected\" testId=\"selected\"\n        case none:\n", 10),
        "match-none" => ("      match (false ? some(2) : none):\n        case some(v):\n", 10),
        _ => unreachable!(),
    };
    source.push_str(arm);
    source.push_str(&format!(
        "{}box testId=\"unselected\" width=(count == 0 ? \"137px\" : \"139px\")\n",
        " ".repeat(indent)
    ));
    if kind == "match-none" {
        source.push_str("        case none:\n          text \"Selected\" testId=\"selected\"\n");
    }
    source
}

fn region_percent(depth: usize) -> String {
    let (mut source, indent) = if depth == 0 {
        ("component Dimensions:\n  view:\n".into(), "    ".to_owned())
    } else {
        let mut source = String::from(
            "component Dimensions:\n  state on = true\n  action toggle:\n    on = !on\n  view:\n    column width=600 height=600 testId=\"holder\":\n      button press=toggle testId=\"toggle\" height=20:\n        text \"Toggle\"\n",
        );
        for i in 0..depth {
            source.push_str(&format!("{}if on:\n", " ".repeat(6 + i * 2)));
        }
        (source, " ".repeat(6 + 2 * depth))
    };
    let (id, length) = if depth == 0 {
        ("holder", r#""env(viewport-segment-height 1 0, 50%)""#)
    } else {
        (
            "percent",
            r#"(on ? "env(viewport-segment-height 1 0, 50%)" : "40px")"#,
        )
    };
    source.push_str(&format!(
        "{indent}box testId=\"{id}\" height={length} flex-shrink=0\n"
    ));
    source
}

fn virtualized_row(selected: bool, kind: &str) -> String {
    let list = match kind {
        "flat" => "virtualized=false",
        "window" => "virtualized=true estimated-item-height=32",
        "wrapped-window" => "virtualized=true estimated-item-height=32",
        "projected" | "projected-row" => "virtualized=true",
        _ => unreachable!(),
    };
    let (viewport, wrapper, indent) = match kind {
        "wrapped-window" => ("64", "          column height=32:\n", "  "),
        "projected" => (r#""64px""#, "", ""),
        _ => ("64", "", ""),
    };
    let height = if kind == "projected-row" {
        r#""32px""#
    } else {
        "32"
    };
    format!(
        r#"component Dimensions:
  state count = {count}
  action toggle:
    count = 1 - count
  view:
    column width=600 testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
      list listStyle="none" {list} height={viewport}:
        for row in [0] key=row:
{wrapper}{indent}          box testId="list-row" width=(count == 1 ? "60px" : "30px") height={height}
"#,
        count = usize::from(selected)
    )
}

const EOF_FORMS: &[(&str, &str)] = &[
    ("comment", "env(safe-area-inset-left, 8px) /* open"),
    ("function", "env(safe-area-inset-left, 8px"),
    ("paren", "env(safe-area-inset-left, (8px"),
    ("bracket", "env(safe-area-inset-left, [8px"),
    ("brace", "env(safe-area-inset-left, {8px"),
    ("string", r#"env(safe-area-inset-left, "8px"#),
    ("escape", r#"env(safe-area-inset-left, "8px\"#),
];

fn eof_length(row: StyleId, value: &str, bound: bool) -> String {
    let css = property(row);
    let sibling = if row == StyleId::Height {
        "padding-left"
    } else {
        "height"
    };
    let value = json!(value);
    let mut source = "component Dimensions:\n".to_string();
    let declaration = if bound {
        source.push_str("  state on = false\n  action toggle:\n    on = !on\n");
        format!("(on ? {value} : \"30px\")")
    } else {
        value.to_string()
    };
    source.push_str("  view:\n    column width=600 height=600 testId=\"holder\":\n");
    let declaration = if svg_tag(row).is_some() {
        format!("{css}={declaration}")
    } else {
        let successor = if bound {
            r#"(on ? "37px" : "31px")"#
        } else {
            "37"
        };
        format!("{css}={declaration} {sibling}={successor} flex-shrink=0")
    };
    source.push_str(&node(row, &declaration, "eof"));
    if bound {
        source.push_str("      button press=toggle testId=\"toggle\":\n        text \"Toggle\"\n");
    }
    source
}

fn publication_digests(root: &Path, dir: &Path, files: &mut BTreeMap<String, String>) {
    use sha2::{Digest, Sha256};
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            publication_digests(root, &path, files);
        } else {
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            files.insert(
                name.replace('\\', "/"),
                format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            );
        }
    }
}

fn plain_length_publications(source: &str) -> BTreeMap<String, String> {
    let mut files_by_mode = BTreeMap::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("plain-lengths");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("app.json"), MANIFEST).unwrap();
        fs::write(app.join("app.contract"), source).unwrap();
        let site = dir.path().join("site");
        let result = build(&app, &site, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let mut files = BTreeMap::new();
        publication_digests(&site, &site, &mut files);
        files_by_mode.extend(
            files
                .into_iter()
                .map(|(name, digest)| (format!("{mode}/{name}"), digest)),
        );
    }
    files_by_mode
}

#[test]
fn plain_lengths_match_the_complete_prior_publications() {
    let source = include_str!("dimensions/plain-lengths.contract");
    let expected = include_str!("dimensions/plain-lengths.sha256")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (digest, name) = line.split_once("  ").unwrap();
            (name.to_owned(), digest.to_owned())
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        plain_length_publications(source),
        expected,
        "plain-length publication paths and SHA-256 digests"
    );
    let anchor = "padding-left=\"8px\"";
    assert_eq!(source.matches(anchor).count(), 1);
    let seeded = plain_length_publications(&source.replacen(anchor, "padding-left=\"9px\"", 1));
    assert!(
        seeded.keys().eq(expected.keys()),
        "the byte seed preserves the path set"
    );
    for mode in ["release", "development"] {
        let path = format!("{mode}/index.html");
        assert_ne!(
            seeded[&path], expected[&path],
            "{path} detects the changed length"
        );
    }
}

fn pointer_fixture() -> String {
    let mut source = r#"type Window = {
  pointer: string,
}
component Dimensions:
  resource viewport = exactViewport() as shape Window
  view:
    column testId="holder":
"#
    .to_owned();
    for (id, fallback) in [
        ("comment", "8px /* </style><probe id=intruder></probe> */"),
        ("string", r#""</style><probe id=intruder></probe>""#),
        ("tokens", "</style><probe id=intruder></probe>"),
    ] {
        let value = format!("env(safe-area-inset-left, {fallback})");
        source.push_str(&format!(
            "      box testId=\"{id}\" width=(viewport.pointer == \"coarse\" ? {} : \"30px\") height=20\n",
            json!(value)
        ));
    }
    source.push_str(r#"      box testId="attribute" width="env(safe-area-inset-left, \"</style><probe id=intruder></probe>\")"
      box testId="pointer-inset" width=(viewport.pointer == "coarse" ? "calc(var(--exact-safe-area-inset-left) + 8px)" : "30px")
"#);
    source
}

#[test]
fn dimension_pages_publish_with_their_css_context_and_reachable_values() {
    let mut pages = BTreeMap::new();
    let mut failures = Vec::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let mut cases = vec![
            ("pointer".into(), pointer_fixture()),
            (
                "local".into(),
                format!(
                    "{}      box padding-left=\"calc(var(--exact-safe-area-inset-left) + 8px)\"\n",
                    fixture_start()
                ),
            ),
        ];
        for selected in [false, true] {
            cases.push((
                format!("hidden-{selected}"),
                hidden_fixture(selected, false),
            ));
            for count in [1, 8] {
                cases.push((
                    format!("shared-{count}-{selected}"),
                    shared_condition_fixture(count, selected),
                ));
            }
        }
        cases.push(("hidden-wide".into(), hidden_fixture(true, true)));
        cases.extend(writers::fixtures().map(|(kind, source)| (format!("writer-{kind}"), source)));
        for (case, source) in cases {
            let (dir, result) = publish(&source, development);
            let name = format!("{mode}-{case}");
            if result.exit_code != 0 {
                failures.extend(
                    result
                        .findings
                        .iter()
                        .map(|d| format!("{name}: {}", d.message)),
                );
                continue;
            }
            let document = html(dir.path());
            if case == "pointer" {
                if !document.contains("data-exact-pointer") {
                    failures.push(format!("{name}: missing pointer dimension stylesheet"));
                }
                if document.contains("</style><probe id=intruder></probe>") {
                    failures.push(format!("{name}: unescaped style end tag payload"));
                }
            }
            if case == "local" {
                for edge in ["top", "right", "bottom", "left"] {
                    if !document.contains(&format!(
                        "--exact-safe-area-inset-{edge}:env(safe-area-inset-{edge})"
                    )) {
                        failures.push(format!("{name}: document has no local inset for {edge}"));
                    }
                }
            }
            pages.insert(name, document);
        }
    }
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_PAGES") {
        fs::write(path, serde_json::to_vec(&pages).unwrap()).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn generated_length_contexts() {
    exact_kernel_style::style::link_segments();
    let mut pages = BTreeMap::new();
    let mut failures = Vec::new();
    let mut admissions = BTreeMap::new();
    for (mode, development) in [("release", false), ("development", true)] {
        let mut accepted = 0;
        let mut refused = 0;
        let mut publish_case = |case: String, source: String, diagnostic: Option<&str>| {
            let name = format!("{mode}-{case}");
            let (dir, result) = publish(&source, development);
            admissions.entry(case.clone()).or_insert([None; 2])[usize::from(development)] =
                Some(result.exit_code == 0);
            if result.exit_code == 0 {
                let document = html(dir.path());
                if let Some(diagnostic) = diagnostic {
                    failures.push(format!("{name}: published instead of naming {diagnostic}"));
                } else {
                    accepted += 1;
                }
                if !development
                    && (case.starts_with("immutable-")
                        || case == "fixed-repeat"
                        || case == "unbound-sheet"
                        || case.starts_with("enclosing-") && case.contains("-false-"))
                    && document.contains("<script")
                {
                    failures.push(format!("{name}: immutable length selected activation"));
                }
                if case.starts_with("dead-")
                    && (document.contains("137px") || document.contains("139px"))
                {
                    failures.push(format!("{name}: dead arm selected length code"));
                }
                if matches!(case.as_str(), "region-1" | "region-2")
                    && document.contains("html{height:100%;height:100dvh}")
                {
                    failures.push(format!(
                        "{name}: nested percentage selected document-root CSS"
                    ));
                }
                if case == "unbound-sheet"
                    && (!document.contains("height:400px") || document.contains("height:200px"))
                {
                    failures.push(format!("{name}: expected only the cold sheet height"));
                }
                pages.insert(name, json!(document));
            } else if diagnostic.is_some_and(|name| {
                !dir.path().join("site").exists()
                    && result
                        .findings
                        .iter()
                        .any(|finding| finding.message.contains(name) && !finding.fixes.is_empty())
            }) {
                refused += 1;
            } else {
                failures.push(format!(
                    "{name}: {}",
                    result
                        .findings
                        .iter()
                        .map(|finding| finding.message.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        };
        for row in dimension_rows()
            .into_iter()
            .filter(|row| excluded(row.name()).is_none())
        {
            let css = property(row);
            for &(form, value) in EOF_FORMS {
                for bound in [false, true] {
                    publish_case(
                        format!("eof-{css}-{form}-{bound}"),
                        eof_length(row, value, bound),
                        (form != "comment").then_some(css),
                    );
                }
            }
        }
        for (name, variable, property) in [
            ("external", "var(--external, 41px)", "--external"),
            (
                "nested",
                "env(safe-area-inset-left, var(--external, 41px))",
                "--external",
            ),
            (
                "invalid-local-edge",
                "var(--exact-safe-area-inset-middle, 41px)",
                "--exact-safe-area-inset-middle",
            ),
        ] {
            for bound in [false, true] {
                let value = format!("env(viewport-segment-left 1 0, {variable})");
                publish_case(
                    format!("fallback-{name}-{bound}"),
                    eof_length(StyleId::PaddingLeft, &value, bound),
                    Some(property),
                );
            }
        }
        for (name, reader) in [("external", "var"), ("nested", "env")] {
            let fallback = if reader == "var" {
                "var(${name}, 41px)"
            } else {
                "env(safe-area-inset-left, var(${name}, 41px))"
            };
            let source = format!(
                r#"component Dimensions:
  state on = false
  derive name = "--external"
  derive length = `env(viewport-segment-left 1 0, {fallback})`
  action toggle:
    on = !on
  view:
    column testId="holder":
      button press=toggle:
        text "Toggle"
      box padding-left=(on ? length : "30px")
"#
            );
            // Contract rejects the name hole before evaluating the derive.
            // Literal fallbacks above still have to identify the unknown token.
            publish_case(
                format!("fallback-interpolated-{name}"),
                source,
                Some("a `var()` names its token whole"),
            );
        }
        for count in [1, 3] {
            for mask in 0..1 << count {
                for written in [false, true] {
                    for css in ["width", "padding-left"] {
                        publish_case(
                            format!("enclosing-{count}-{mask}-{written}-{css}"),
                            enclosing_choice(count, mask, written, css),
                            None,
                        );
                    }
                }
            }
        }
        for kind in ["when", "each", "match-some", "match-none"] {
            publish_case(format!("dead-{kind}"), constant_arm(kind), None);
        }
        publish_case(
            "fixed-repeat".into(),
            r#"component Dimensions:
  state wide = false
  view:
    column testId="holder":
      for row in [0, 1] key=row:
        box testId="fixed-row" width=(wide ? "60px" : "30px")
"#
            .into(),
            None,
        );
        for live in [false, true] {
            let (unrelated, label) = if live {
                (
                    "  state count = 0\n  action tick:\n    count = count + 1\n  task once mount:\n    after(20, tick)\n",
                    "      text `${count}` testId=\"tick\"\n",
                )
            } else {
                ("", "")
            };
            publish_case(
                format!("arithmetic-{live}"),
                format!(
                    "component Dimensions:\n  state size = 12\n{unrelated}  view:\n    column testId=\"holder\":\n      box testId=\"length\" width=(size + 1)\n{label}"
                ),
                None,
            );
        }
        for (case, source) in regressions::option_lengths() {
            publish_case(case, source, None);
        }
        publish_case(
            "unbound-sheet".into(),
            include_str!("dimensions/unbound-sheet.contract").into(),
            None,
        );
        for selected in [false, true] {
            for css in ["width", "padding-left"] {
                publish_case(
                    format!("immutable-{selected}-{css}"),
                    immutable_length(selected, css),
                    None,
                );
            }
            for (same, equality) in [(false, false), (true, false), (false, true), (true, true)] {
                let link = if same { "flag" } else { "!flag" };
                let (prefix, outer, test) = if equality {
                    ("alias-equality", "flag == true", "alias == true")
                } else {
                    ("alias", "flag", "alias")
                };
                publish_case(
                    format!("{prefix}-{same}-{selected}"),
                    format!(
                        r#"component Dimensions:
  state flag = {selected}
  derive alias = {link}
  derive prefix = {test} ? "12" : "bad"
  derive length = {outer} ? `${{prefix}}px` : "20px"
  action toggle:
    flag = !flag
  view:
    column testId="holder":
      button press=toggle testId="toggle":
        text "Toggle"
      box testId="length" width=length
"#
                    ),
                    (!same).then_some("Width"),
                );
            }
        }
        for depth in 0..=2 {
            publish_case(format!("region-{depth}"), region_percent(depth), None);
        }
        for kind in [
            "flat",
            "window",
            "wrapped-window",
            "projected",
            "projected-row",
        ] {
            for selected in [false, true] {
                publish_case(
                    format!("list-{kind}-{selected}"),
                    virtualized_row(selected, kind),
                    None,
                );
            }
        }
        println!("DIMENSION_CONTEXT {mode} accepted={accepted} refused={refused}");
        if accepted < 145 || refused < 524 {
            failures.push(format!(
                "{mode}: need at least 145 accepted and 524 refused contexts"
            ));
        }
    }
    let different = admissions
        .iter()
        .filter(|(_, results)| results[0] != results[1] || results[0].is_none())
        .map(|(case, _)| case.as_str())
        .collect::<Vec<_>>();
    if !different.is_empty() {
        failures.push(format!(
            "release and development admission differ for {}",
            different.join(", ")
        ));
    }
    for mode in ["release", "development"] {
        let percentages = (0..=2)
            .filter_map(|depth| {
                let document = pages.get(&format!("{mode}-region-{depth}"))?;
                let heights = [false, true].map(|segmented| {
                    let style =
                        dimension_style(StyleId::Height, "env(viewport-segment-height 1 0, 50%)")
                            .unwrap();
                    let (_, height) = kernel_length(env(segmented), style, depth > 0);
                    height
                });
                Some(json!({"depth": depth, "html": document, "heights": heights}))
            })
            .collect::<Vec<_>>();
        pages.insert(format!("{mode}-percentages"), json!(percentages));
    }
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_CONTEXTS") {
        fs::write(path, serde_json::to_vec(&pages).unwrap()).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn bound_dimensions_publish_before_and_after_the_derive_changes() {
    exact_kernel_style::style::link_segments();
    let mut failures = Vec::new();
    let mut pages = BTreeMap::new();
    for (mode, development) in [("release", false), ("development", true)] {
        for selected in [false, true] {
            let (source, probes) = bound_schema_fixture(selected);
            let (dir, result) = publish(&source, development);
            let name = format!("{mode}-schema-{selected}");
            if result.exit_code == 0 {
                pages.insert(
                    name,
                    json!({"html": html(dir.path()), "probes": probes[usize::from(selected)]}),
                );
            } else {
                failures.push(format!(
                    "{name}: {}",
                    result
                        .findings
                        .iter()
                        .map(|finding| finding.message.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        for shell in ["standalone", "scroller", "one-route", "two-routes"] {
            for n in [8, 64] {
                for selected in [false, true] {
                    let name = format!("{mode}-{shell}-{n}-{selected}");
                    let (dir, result) = publish(&live_fixture(n, selected, shell), development);
                    if result.exit_code == 0 {
                        pages.insert(name, json!(html(dir.path())));
                    } else {
                        failures.push(format!(
                            "{name}: {}",
                            result
                                .findings
                                .iter()
                                .map(|finding| finding.message.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(path) = std::env::var_os("EXACT_DIMENSION_BINDINGS") {
        fs::write(path, serde_json::to_vec(&pages).unwrap()).unwrap();
    }
}

#[test]
fn unknown_inset_in_a_bound_alternative_names_the_variable() {
    let source = r#"component Dimensions:
  state selected = true
  derive length = selected ? "10px" : "calc(env(-exact-unknown-inset-left) + 5px)"
  action toggle:
    selected = !selected
  view:
    column padding-left=length:
      button press=toggle:
        text "Toggle"
"#;
    for development in [false, true] {
        let (dir, result) = publish(source, development);
        assert_eq!(result.exit_code, 1);
        assert!(!dir.path().join("site").exists());
        assert!(
            result.findings.iter().any(|d| {
                d.message.contains("-exact-unknown-inset-left")
                    && d.message.contains("safe-area-inset-")
                    && !d.fixes.is_empty()
            }),
            "{:?}",
            result.findings
        );
    }
}

#[test]
fn unknown_inset_in_a_comparison_names_the_variable() {
    for value in [
        "max(env(-exact-unknown-inset-left), 8px)",
        "max(var(--exact-unknown-inset-left), 8px)",
    ] {
        let source = format!(
            r#"component Dimensions:
  state selected = false
  derive length = selected ? {} : "10px"
  action toggle:
    selected = !selected
  view:
    column padding-left=length:
      button press=toggle:
        text "Toggle"
"#,
            json!(value)
        );
        for development in [false, true] {
            let (dir, result) = publish(&source, development);
            assert_eq!(result.exit_code, 1);
            assert!(!dir.path().join("site").exists());
            assert!(
                result.findings.iter().any(|d| {
                    d.message.contains("-exact-unknown-inset-left") && !d.fixes.is_empty()
                }),
                "{value}: {:?}",
                result.findings
            );
        }
    }
}

#[test]
fn local_inset_owners_publish_inherited_edges_and_keep_siblings_independent() {
    let source = fixture_start()
        + r#"      column --exact-safe-area-inset-left="41px" --exact-safe-area-inset-bottom="0px":
        box padding-left="calc(var(--exact-safe-area-inset-left) + 8px)"
      column --exact-safe-area-inset-top="0px" --exact-safe-area-inset-right="12px":
        box padding-top="var(--exact-safe-area-inset-top)"
"#;
    for development in [false, true] {
        let (dir, result) = publish(&source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let html = html(dir.path());
        for token in [
            "--exact-safe-area-inset-left:41px",
            "--exact-safe-area-inset-right:12px",
            "--exact-safe-area-inset-top:0px",
            "--exact-safe-area-inset-bottom:0px",
            "var(--exact-safe-area-inset-left)",
            "--exact-safe-area-inset-top:env(safe-area-inset-top)",
        ] {
            assert!(html.contains(token), "{token} missing in {html}");
        }
    }
}

#[test]
fn local_inset_owners_accept_typed_fallbacks() {
    let source = fixture_start()
        + r#"      box height="var(--exact-safe-area-inset-top, 1px)" padding-bottom="var(--exact-keyboard-inset-bottom, 0px)"
"#;
    let (dir, result) = publish(&source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = html(dir.path());
    for token in [
        "var(--exact-safe-area-inset-top, 1px)",
        "var(--exact-keyboard-inset-bottom, 0px)",
        "--exact-keyboard-inset-bottom:env(keyboard-inset-height,0px)",
    ] {
        assert!(html.contains(token), "{token} missing in {html}");
    }
}

#[test]
fn local_inset_owners_preserve_mixed_geometry() {
    let value = "calc(env(safe-area-inset-top) + var(--exact-safe-area-inset-top, 9px) + var(--exact-safe-area-inset-right) * 2 + var(--exact-safe-area-inset-bottom) * 3 + var(--exact-safe-area-inset-left) * 4 + max(1px, var(--exact-keyboard-inset-bottom, 7px)))";
    let source = fixture_start() + &format!("      box height=\"{value}\"\n");
    let (dir, result) = publish(&source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(html(dir.path()).contains(value));
}

#[test]
fn local_inset_owners_refuse_untyped_or_unknown_fallbacks() {
    for value in [
        "var(--exact-safe-area-inset-left, nonsense)",
        "var(--exact-keyboard-inset-bottom, var(--exact-missing))",
        "var(--exact-keyboard-inset-bottom, 0px 4px)",
        "(var(--exact-keyboard-inset-bottom, 0px))",
    ] {
        let source = fixture_start() + &format!("      box height=\"{value}\"\n");
        let (dir, result) = publish(&source, false);
        assert_eq!(result.exit_code, 1, "{value}");
        assert!(!dir.path().join("site").exists());
    }
}

#[test]
fn local_inset_owners_give_only_requested_regions_a_safe_area_fallback() {
    let value = "max(12px, var(--exact-safe-area-corners-inset-top, 1px))";
    let source = fixture_start() + &format!("      box padding-top=\"{value}\"\n");
    let (dir, result) = publish(&source, false);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let css = html(dir.path());
    assert!(css.contains(value));
    assert!(css.contains("--exact-safe-area-corners-inset-top:var(--exact-safe-area-inset-top)"));
    assert!(!css.contains("--exact-safe-area-corners-inset-right"));
}
