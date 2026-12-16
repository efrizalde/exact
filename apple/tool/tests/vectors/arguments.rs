//! Baked instance selections are compared with the engine executing unresolved conditions.
use exact_apple_tool::{
    build::{self, Options},
    root, Result,
};
use exact_core_engine::{CoreEngine, DevStyleSnapshot, HostInputs, SsrViewId};
use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
use exact_kernel_style::{
    svg::{self, Seg, Viewport as SvgViewport},
    NodeType,
};
use serde_json::{json, Value};
use std::fs;

fn attach(text: &str, anchor: &str, replacement: &str) -> std::result::Result<String, String> {
    let matches = text.matches(anchor).count();
    if matches != 1 {
        return Err(format!(
            "fixture hook {anchor:?}: expected one anchor, got {matches}"
        ));
    }
    Ok(text.replace(anchor, replacement))
}
#[test]
fn fixture_hooks_refuse_absent_and_duplicate_anchors() {
    assert_eq!(attach("x", "x", "y").unwrap(), "y");
    for seed in ["", "xx"] {
        assert!(attach(seed, "x", "y")
            .unwrap_err()
            .contains("expected one anchor"));
    }
}

fn source(count: usize, dynamic: bool) -> String {
    let values: Vec<String> = serde_json::from_str(include_str!(
        "../../../../vector/tests/arguments/values.json"
    ))
    .unwrap();
    let (_, icon) = include_str!("../../../../vector/tests/arguments/app.contract")
        .split_once("component Icon")
        .unwrap();
    let mut out = "component App:\n  state ticks = 0\n".to_string();
    if dynamic {
        for (i, value) in values.iter().cycle().take(count).enumerate() {
            out += &format!("  state arg{i} = {value:?}\n");
        }
    }
    out += "  action bump:\n    ticks = ticks + 1\n  view:\n    column:\n";
    for (i, value) in values.iter().cycle().take(count).enumerate() {
        if i % values.len() == 0 {
            out += "      row gap=8:\n";
        }
        out += &format!(
            "        Icon(name={})\n",
            if dynamic {
                format!("arg{i}")
            } else {
                format!("{value:?}")
            }
        );
    }
    out += "      button press=bump aria-label=\"Unrelated\":\n        text \"Unrelated\"\n      text `${ticks}`\n\ncomponent Icon";
    let icon = attach(icon, "stroke=\"blue\"", "stroke=(on ? \"red\" : \"blue\")").unwrap();
    let (props, svg) = icon.split_once("  view:\n    svg").unwrap();
    out += props;
    out += "  state on = false\n  action change:\n    on = !on\n  view:\n    button press=change aria-label=\"Change icon\":\n      svg";
    out += &svg.trim_end().replace('\n', "\n  ");
    out.push('\n');
    out
}
struct Text;
impl StyledPlatform for Text {
    fn measure(&self, r: &Measurement<'_>) -> Metrics {
        let size = r.runs[0].style.font_size;
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}
fn oracle(count: usize) -> Vec<Value> {
    let plan = contract::compile(&source(count, true)).unwrap();
    assert!(
        !plan.regions.is_empty(),
        "the reference executes conditional regions"
    );
    assert!(
        exact_vector::bake(&plan).is_err(),
        "the reference must execute its conditions"
    );
    let snap = if let Ok(mut engine) = CoreEngine::new(
        plan.clone(),
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.,
                height: 844.,
                font: 17.,
            },
            platform: Box::new(Text),
            column: exact_kernel_style::style::metrics::column(),
        },
    ) {
        engine.open("/").unwrap();
        engine.style_snapshot().unwrap()
    } else {
        exact_core_engine::project_static_snapshot(&plan, &[]).unwrap()
    };
    fn svg_roots_in(snap: &DevStyleSnapshot, id: SsrViewId, out: &mut Vec<SsrViewId>) {
        let Some(node) = snap.view_node(id) else {
            return;
        };
        if node.node_type == NodeType::Svg {
            out.push(id);
            return;
        }
        for child in node.children() {
            svg_roots_in(snap, child, out);
        }
    }
    fn walk_shapes(
        snap: &DevStyleSnapshot,
        id: SsrViewId,
        vp: SvgViewport,
        paths: &mut Vec<Vec<Value>>,
    ) {
        let Some(node) = snap.view_node(id) else {
            return;
        };
        if let Some(path) = svg::geometry(node.node_type, node.props, node.style, vp) {
            paths.push(
                path.0
                    .iter()
                    .map(|s| match *s {
                        Seg::Move(x, y) => json!([0, x, y]),
                        Seg::Line(x, y) => json!([1, x, y]),
                        Seg::Cubic(a, b, c, d, e, f) => json!([2, a, b, c, d, e, f]),
                        Seg::Close => json!([3]),
                    })
                    .collect(),
            );
        }
        for child in node.children() {
            walk_shapes(snap, child, vp, paths);
        }
    }
    let mut svgs = Vec::new();
    for root in snap.roots() {
        svg_roots_in(&snap, root, &mut svgs);
    }
    svgs.into_iter()
        .map(|id| {
            let node = snap.view_node(id).unwrap();
            let (vw, vh) = svg::view_box(node.props)
                .map(|vb| (vb.width, vb.height))
                .unwrap_or((24., 24.));
            let env = exact_kernel_style::Env::default();
            let vp = SvgViewport {
                width: vw,
                height: vh,
                env: &env,
            };
            let mut paths = vec![];
            walk_shapes(&snap, id, vp, &mut paths);
            assert!(!paths.is_empty());
            json!(paths)
        })
        .collect()
}

fn seed(plan: &exact_plan::Plan, which: &str) -> Vec<u8> {
    let (mut records, refused) = exact_vector::lower::lower_plan(plan, None);
    assert!(refused.is_empty());
    let first = records[0].record.clone();
    let all: Vec<_> = records[..4]
        .iter()
        .flat_map(|r| r.record.nodes.clone())
        .collect();
    for r in &mut records {
        match which {
            "first-selection" => r.record.nodes = first.nodes.clone(),
            "all-children" => r.record.nodes = all.clone(),
            "drop-child" => {
                r.record.nodes.pop();
            }
            "per-instance" => {}
            _ => panic!("unknown selection seed"),
        }
        for row in &mut r.record.rows {
            row.site -= r.site;
        }
    }
    let mut bytes = (records.len() as u32).to_le_bytes().to_vec();
    for r in records {
        let record = exact_vector::record::encode(&r.record);
        bytes.extend(r.site.to_le_bytes());
        bytes.extend((record.len() as u32).to_le_bytes());
        bytes.extend(record);
    }
    bytes
}

#[test]
fn argument_fixture_has_an_executed_scene_reference() {
    for count in [8, 64] {
        assert_eq!(oracle(count).len(), count);
    }
}

#[test]
#[ignore = "presents literal selections, bake seeds and counted work on an owned simulator"]
fn literal_arguments_match_the_engine_scene_on_uikit() -> Result<()> {
    use exact_apple_tool::simulator::Simulator;
    for count in [8, 64] {
        let start = std::time::Instant::now();
        let app = root().join(format!("target/parameterized-vector-arguments-{count}"));
        fs::create_dir_all(&app).unwrap();
        fs::write(app.join("app.contract"), source(count, false)).unwrap();
        fs::copy(
            root().join("vector/tests/arguments/app.json"),
            app.join("app.json"),
        )
        .unwrap();
        let expected = oracle(count);
        let plan = contract::compile_path(&app.join("app.contract")).unwrap();
        let product = build::build_app_from(
            Options {
                simulator: true,
                development: true,
                reference: false,
            },
            &format!("apple-vectors-arguments-{count}"),
            &app.join("app.contract"),
        )?;
        fs::write(
            product.bundle.join("vector-arguments.json"),
            serde_json::to_vec(&expected).unwrap(),
        )
        .unwrap();
        let control = fs::read(product.bundle.join("vectors.bin")).unwrap();
        let mut device = Simulator::named(&format!(
            "parameterized-vector-arguments-{}",
            std::process::id()
        ))?;
        let result = (|| -> Result<()> {
            for which in [
                "control",
                "first-selection",
                "all-children",
                "drop-child",
                "per-instance",
            ] {
                fs::write(
                    product.bundle.join("vectors.bin"),
                    if which == "control" {
                        control.clone()
                    } else {
                        seed(&plan, which)
                    },
                )
                .unwrap();
                device.install(&product)?;
                let report = device.documents(&product)?.join("vectors.json");
                let _ = fs::remove_file(report);
                let pid = device.start(
                    &product,
                    &[
                        "--vectors-suite",
                        "--vector-arguments",
                        "--vector-rows",
                        &count.to_string(),
                    ],
                )?;
                let row = device.tree(&product, "vectors.json", pid);
                device.stop(pid)?;
                let row = row?;
                let failures = row["failures"].as_array().ok_or("missing failures")?;
                if which == "control" {
                    assert!(failures.is_empty(), "{row}");
                } else {
                    let reason = if which == "per-instance" {
                        "selection-record-count"
                    } else {
                        "selection-pixels"
                    };
                    assert!(
                        failures
                            .iter()
                            .any(|f| f.as_str().is_some_and(|s| s.starts_with(reason))),
                        "{which} fails for its own reason: {row}"
                    );
                }
                assert_eq!(row["comparisons"], count * 3);
                fs::write(
                    root().join(format!(
                        "target/parameterized-vector-arguments-{count}-{which}.json"
                    )),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .unwrap();
                eprintln!(
                    "arguments N={count} {which}: {row}; elapsed_ms={:.3}",
                    start.elapsed().as_secs_f64() * 1000.
                );
            }
            Ok(())
        })();
        let deleted = device.delete();
        result?;
        deleted?;
        fs::write(product.bundle.join("vectors.bin"), control).unwrap();
    }
    Ok(())
}

#[test]
#[ignore = "compares development and release UIKit cells with Chrome at 2x and 3x"]
fn literal_argument_publications_match_chrome() -> Result<()> {
    let app = root().join("target/parameterized-vector-argument-pixels-8");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("app.contract"), source(8, false)).unwrap();
    fs::copy(
        root().join("vector/tests/arguments/app.json"),
        app.join("app.json"),
    )
    .unwrap();
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "apple-vectors-argument-pixels-8",
            &app.join("app.contract"),
        )?;
        fs::write(
            product.bundle.join("vector-arguments.json"),
            serde_json::to_vec(&oracle(8)).unwrap(),
        )
        .unwrap();
    }
    let web = root().join("target/parameterized-vector-arguments-chrome");
    fs::create_dir_all(&web).unwrap();
    fs::copy(
        root().join("vector/tests/arguments/app.json"),
        web.join("app.json"),
    )
    .unwrap();
    let values: Vec<String> = serde_json::from_str(include_str!(
        "../../../../vector/tests/arguments/values.json"
    ))
    .unwrap();
    let (_, icon) = include_str!("../../../../vector/tests/arguments/app.contract")
        .split_once("component Icon")
        .unwrap();
    let mut static_source = "component App\n  view\n    row gap=8\n".to_string();
    for value in values.iter().cycle().take(8) {
        static_source += &format!("      Icon(name={value:?})\n");
    }
    static_source += &format!("\ncomponent Icon{icon}");
    fs::write(web.join("app.contract"), static_source).unwrap();
    eprintln!(
        "{}",
        exact_apple_tool::run(
            "bun",
            &exact_apple_tool::strings(&["apple/tool/tests/vectors/argument-pixels.mjs"]),
        )?
    );
    Ok(())
}

#[test]
#[ignore = "links all literal selections into an unsigned device release product"]
fn literal_arguments_build_for_device() -> Result<()> {
    let app = root().join("target/parameterized-vector-device-arguments");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("app.contract"), source(8, false)).unwrap();
    fs::copy(
        root().join("vector/tests/arguments/app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let product = build::build_app_from(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "apple-vectors-arguments-8",
        &app.join("app.contract"),
    )?;
    assert!(product.executable.is_file() && product.bundle.join("vectors.bin").is_file());
    eprintln!(
        "literal selections: device release product exists, {} executable bytes",
        product.executable_bytes
    );
    Ok(())
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "requires macOS Swift: argument raster comparison and padded-stride seed"
)]
fn pixel_rule_refuses_sparse_channels_mean_error_and_padded_stride_seed() {
    let checks = include_str!("Checks.swift");
    let anchor = "func vectorPixelsAgree(";
    assert_eq!(checks.matches(anchor).count(), 1);
    let helper = format!("{anchor}{}", checks.split_once(anchor).unwrap().1);
    let dir = root().join("target/vector-bake-pixels");
    fs::create_dir_all(&dir).unwrap();
    let test = r#"
let black: [UInt8] = [0, 0, 0, 255]
let control = Array(repeating: black, count: 100).flatMap { $0 }
func raster(_ bytes: [UInt8]) -> VectorPixels {
    VectorPixels(width: 10, height: 10, bytesPerRow: 40, bytes: bytes)
}
var sparse = control
for pixel in 0..<3 { sparse[pixel*4] = 255 }
let oldFraction = Double(zip(sparse, control).filter { abs(Int($0)-Int($1)) > 64 }.count)/Double(control.count)
precondition(oldFraction == 0.0075)
precondition(vectorPixelsAgree(raster(control), raster(control)))
precondition(!vectorPixelsAgree(raster(sparse), raster(control)))
let gray: [UInt8] = [5, 5, 5, 255]
let mean = Array(repeating: gray, count: 100).flatMap { $0 }
precondition(!vectorPixelsAgree(raster(mean), raster(control)))
var oneWrongPixel = control
oneWrongPixel[0...2] = [255, 255, 255]
var wrongAlpha = control
wrongAlpha[3] = 0
let acceptsWrongPixel = vectorPixelsAgree(raster(oneWrongPixel), raster(control))
let acceptsWrongAlpha = vectorPixelsAgree(raster(wrongAlpha), raster(control))
precondition(!acceptsWrongPixel && !acceptsWrongAlpha, "single wrong pixel accepted=\(acceptsWrongPixel), alpha-only error accepted=\(acceptsWrongAlpha)")
var edge = control
edge[0...3] = [64, 32, 0, 128]
precondition(vectorPixelsAgree(raster(edge), raster(edge)))
precondition(!vectorPixelsAgree(raster([]), raster([])))

func padded(_ bytes: [UInt8]) -> VectorPixels {
    VectorPixels(width: 2, height: 2, bytesPerRow: 200, bytes: bytes)
}
var paddedSeed = control
paddedSeed[200] = 255
precondition(Double(1) / Double(control.count / 4) == 0.01)
precondition(!vectorPixelsAgree(padded(paddedSeed), padded(control)))
let paddedRow = Array(control.prefix(8)) + [UInt8](repeating: 255, count: 192)
let tight = VectorPixels(width: 2, height: 2, bytesPerRow: 8, bytes: Array(control.prefix(16)))
precondition(vectorPixelsAgree(padded(paddedRow + paddedRow), tight))
let wrongWidth = VectorPixels(width: 3, height: 2, bytesPerRow: 200, bytes: control)
precondition(!vectorPixelsAgree(wrongWidth, padded(control)))
print("single bad pixel, alpha-only error, sparse channels, mean error, padded-row error and dimension mismatch refused")
"#;
    fs::write(dir.join("main.swift"), helper + test).unwrap();
    let output = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(dir.join("main.swift"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    eprintln!("{}", String::from_utf8_lossy(&output.stdout));
}
