use super::super::{walk_with_capture, Screenshot};
use super::{build, fixture, json, last, prepare_native, walk, Options, Result, Simulator, Value};

const UNSETTLED_PAINT: &str = "paint launch dissolve still covers the reference swatches";

fn paint_walk(
    device: &mut Simulator,
    product: &super::super::Product,
    steps: &[Value],
    seed: &str,
) -> Result<Value> {
    walk_with_capture(
        device,
        product,
        "/",
        steps,
        seed,
        &["--paint-references"],
        |device, name, record, index, _| {
            let points: [[f64; 2]; 2] = serde_json::from_value(
                record["walk"][0]["paintReferences"].clone(),
            )
            .map_err(|error| format!("paint checkpoint needs two reference swatches: {error}"))?;
            let scale = record["scale"]
                .as_f64()
                .ok_or("paint checkpoint needs the screen scale")?;
            // The simulator compositor can still mix in the launch screen after UIKit has
            // activated and committed its layers. The opaque swatches reveal that mix.
            const ATTEMPTS: usize = 6;
            let start = std::time::Instant::now();
            let mut last = [[0; 3]; 2];
            for attempt in 1..=ATTEMPTS {
                let path = device.screenshot(&format!("{attempt}-{name}"))?;
                let shot = Screenshot::open(&path);
                last = points.map(|[x, y]| shot.pixel((x * scale) as usize, (y * scale) as usize));
                if last == [[0; 3], [255; 3]] {
                    eprintln!(
                        "paint capture state={index} attempts={attempt} ms={}",
                        start.elapsed().as_millis()
                    );
                    return Ok(Some(path));
                }
            }
            Err(format!(
                "{UNSETTLED_PAINT} after {ATTEMPTS} captures: {last:?} ({} ms)",
                start.elapsed().as_millis()
            )
            .into())
        },
    )
}

fn ancestor_source(depth: usize, persistent: bool) -> String {
    let source = include_str!("painted_toggle.contract");
    let declaration = " background-color=";
    assert_eq!(source.matches(declaration).count(), 1);
    let source = if persistent {
        source.replacen(declaration, " border-radius=1 background-color=", 1)
    } else {
        source.to_owned()
    };
    let anchor = "      column position=\"absolute\" inset=0";
    assert_eq!(source.matches(anchor).count(), 1);
    let point = source.find(anchor).unwrap();
    let (head, tail) = source.split_at(point);
    let mut result = head.to_owned();
    for layer in 0..depth - 2 {
        result += &format!(
            "{}column position=\"absolute\" inset=0\n",
            " ".repeat(6 + 2 * layer)
        );
    }
    for line in tail.lines() {
        result += &format!("{}{line}\n", "  ".repeat(depth - 2));
    }
    result
}

fn work(row: &Value, name: &str) -> u64 {
    row["work"][name].as_u64().unwrap_or(0)
}

#[test]
#[ignore = "a refused URL leaves the accepted paint and native parent intact on an owned simulator"]
fn a_refused_route_preserves_the_painted_outlet() -> Result<()> {
    prepare_native()?;
    let source = fixture("paint-refusal", &ancestor_source(3, true));
    let mut device = Simulator::create()?;
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "paint-refusal",
            &source,
        )?;
        let steps = [
            json!({"press":"Toggle paint"}),
            json!({"open":"/refused", "expect-refusal":"/refused"}),
        ];
        let record = walk(&mut device, &product, "/", &steps, "")?;
        assert_eq!(record["walk"][1]["stack"]["backing"], 0);
        assert_eq!(record["walk"][1]["stack"], record["walk"][2]["stack"]);
        if development {
            assert_eq!(work(&record["walk"][2], "root-ancestors"), 0);
            assert_eq!(work(&record["walk"][2], "navigation-insert"), 0);
        }
        eprintln!(
            "refused URL development={development}: {}",
            record["walk"][2]["refusal"]
        );
    }
    device.delete()
}

#[test]
#[ignore = "compares both live paint states with cold UIKit publications"]
fn live_and_cold_paint_states_have_the_same_native_result() -> Result<()> {
    let runs = match std::env::var("EXACT_PAINT_REPEATS") {
        Ok(value) => value
            .parse::<std::num::NonZeroUsize>()
            .map_err(|error| format!("EXACT_PAINT_REPEATS needs a positive integer: {error}"))?
            .get(),
        Err(std::env::VarError::NotPresent) => 1,
        Err(error) => return Err(format!("EXACT_PAINT_REPEATS: {error}").into()),
    };
    prepare_native()?;
    let initial = ancestor_source(3, true);
    let anchor = "state painted = false";
    assert_eq!(initial.matches(anchor).count(), 1);
    let cold_on = initial.replacen(anchor, "state painted = true", 1);
    let off = fixture("cold-paint-off", &initial);
    let on = fixture("cold-paint-on", &cold_on);
    let mut device = Simulator::create()?;
    let steps = [
        json!({"press":"Toggle paint"}),
        json!({"press":"Toggle paint"}),
    ];
    let mut failures = Vec::new();
    for development in [true, false] {
        let options = Options {
            simulator: true,
            development,
            reference: false,
        };
        let off = build::build_app_from(options, "cold-paint-off", &off)?;
        let on = build::build_app_from(options, "cold-paint-on", &on)?;
        for style in ["light", "dark"] {
            super::super::set_appearance(&device, style)?;
            for run in 1..=runs {
                let live = paint_walk(&mut device, &off, &steps, "")?;
                let cold = paint_walk(&mut device, &on, &[], "")?;
                let states = live["walk"].as_array().unwrap();
                assert_eq!(states[0]["stack"]["backing"], 1);
                assert_eq!(states[1]["stack"]["backing"], 0);
                let scale = live["scale"].as_f64().unwrap();
                let read = |state: &Value| {
                    let path = std::path::Path::new(state["screenshot"].as_str().unwrap());
                    let shot = Screenshot::open(path);
                    [[80., 240.], [150., 420.], [250., 600.]]
                        .map(|[x, y]| shot.pixel((x * scale) as usize, (y * scale) as usize))
                };
                for (state, mounted, rebuilt) in [
                    ("on", &states[1], last(&cold)),
                    ("off", &states[2], &states[0]),
                ] {
                    assert_eq!(mounted["stack"], rebuilt["stack"]);
                    assert_eq!(mounted["hits"], rebuilt["hits"]);
                    let live_rgb = read(mounted);
                    let cold_rgb = read(rebuilt);
                    eprintln!(
                        "PAIR dev={development} {style} run={run} state={state} {live_rgb:?} {cold_rgb:?} {} {}",
                        mounted["screenshot"], rebuilt["screenshot"]
                    );
                    if live_rgb != cold_rgb || state == "on" && live_rgb != [[22, 138, 205]; 3] {
                        failures.push(format!(
                            "development={development} {style} run={run} {state}: {live_rgb:?} vs {cold_rgb:?}"
                        ));
                    }
                }
                let seed = paint_walk(&mut device, &on, &[], "holds-launch-dissolve")
                    .expect_err("a held launch dissolve escaped the paint capture check");
                assert!(seed.to_string().starts_with(UNSETTLED_PAINT), "{seed}");
                eprintln!("PAINT SEED dev={development} {style} run={run}: {seed}");
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    check_search_title_after_inline_header(&mut device)?;
    device.delete()
}

#[test]
#[ignore = "counts quiet and paint-only turns and presents the resulting screen on an owned simulator"]
fn paint_only_changes_reconcile_the_affected_outlet() -> Result<()> {
    prepare_native()?;
    let mut device = Simulator::create()?;
    let steps = [
        json!({"press":"Increment"}),
        json!({"press":"Toggle paint"}),
        json!({"press":"Increment"}),
        json!({"press":"Toggle paint"}),
    ];
    let mut failures = Vec::new();
    for (depth, persistent) in [(3, true), (24, true), (3, false)] {
        let name = format!("root-update-{depth}-{persistent}");
        let source = fixture(&name, &ancestor_source(depth, persistent));
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                &name,
                &source,
            )?;
            let record = walk(&mut device, &product, "/", &steps, "")?;
            let states = record["walk"].as_array().unwrap();
            assert_eq!(states.len(), steps.len() + 1, "{record}");
            let first_frame = &states[0]["stack"]["frame"];
            assert!(!first_frame.is_null(), "{record}");
            for (i, row) in states.iter().enumerate() {
                assert_eq!(row["refusal"], "", "{row}");
                let expected_text = format!("Count: {}", [0, 1, 1, 2, 2][i]);
                assert!(
                    row["labels"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|l| l["text"] == expected_text && l["shown"] == true),
                    "{row}"
                );
                assert_eq!(&row["stack"]["frame"], first_frame);
                let wanted = if i == 2 || i == 3 { 0. } else { 1. };
                if row["stack"]["backing"].as_f64() != Some(wanted) {
                    failures.push(format!(
                        "{name} dev={development} state={i} backing {}, expected {wanted}",
                        row["stack"]["backing"]
                    ));
                }
                if development && i != 0 {
                    let reads = work(row, "root-ancestors");
                    let moves = work(row, "navigation-insert");
                    let paint = i == 2 || i == 4;
                    let expected_reads = if paint { depth as u64 + 1 } else { 0 };
                    let expected_moves = u64::from(paint && !persistent);
                    if row["work"]["mounted-backing"].as_f64() != Some(wanted) {
                        failures.push(format!(
                            "{name} state={i}: committed backing {}, expected {wanted}",
                            row["work"]["mounted-backing"]
                        ));
                    }
                    eprintln!(
                        "{name} state={i}: {reads} reads, {moves} moves; {} ms",
                        row["milliseconds"]
                    );
                    if (reads, moves) != (expected_reads, expected_moves) {
                        failures.push(format!("{name} state={i}: {reads}/{moves} reads/moves, expected {expected_reads}/{expected_moves}"));
                    }
                }
            }
            assert!(last(&record)["screenshot"].is_string());
            if development && persistent {
                let seeded = walk(
                    &mut device,
                    &product,
                    "/",
                    &steps[..2],
                    "root-paint-excess-work",
                )?;
                let row = last(&seeded);
                assert_eq!(row["refusal"], "");
                assert_eq!(row["stack"]["backing"], 0);
                assert_eq!(work(row, "navigation-insert"), 0);
                let reads = work(row, "root-ancestors");
                assert_eq!(reads, 16 * (depth as u64 + 1));
                assert!(reads > 2 * depth as u64);
                eprintln!(
                    "{name} excess-work seed: {reads} reads exceeded bound {}",
                    2 * depth
                );
                if depth == 3 {
                    let stale = walk(&mut device, &product, "/", &steps[..2], "root-paint-stale")?;
                    let row = last(&stale);
                    assert_eq!(row["refusal"], "");
                    assert_eq!(row["work"]["mounted-backing"], 1);
                    assert_eq!(row["stack"]["backing"], 1);
                    assert_eq!(row["stack"]["frame"], *first_frame);
                    eprintln!("root-paint-stale: refused for committed and presented backing");
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    device.delete()
}

fn check_search_title_after_inline_header(device: &mut Simulator) -> Result<()> {
    let source = fixture("search-title", include_str!("search_title.contract"));
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "search-title",
        &source,
    )?;
    let record = walk(device, &product, "/", &[json!({"press":"Continue"})], "")?;
    let top = |state: &Value, text: &str| {
        assert_eq!(state["refusal"], "");
        state["labels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["text"] == text && v["shown"] == true)
            .unwrap()["frame"][1]
            .as_f64()
            .unwrap()
    };
    let inline = top(&record["walk"][0], "Continue");
    let expanded = top(last(&record), "First row");
    assert!(
        expanded > inline + 20.,
        "expected room for a large title above the list, got {expanded} after {inline}"
    );
    Ok(())
}
