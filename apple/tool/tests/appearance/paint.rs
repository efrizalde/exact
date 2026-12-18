use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::Simulator,
    Result,
};
use serde_json::Value;
use std::{fs, path::PathBuf};

const FIXTURE: &str = include_str!("paint.contract");

const KINDS: &[(&str, [u64; 5])] = &[
    ("Plain", [1, 0, 0, 0, 0]),
    ("Circular", [1, 0, 0, 0, 0]),
    ("Uniform border", [1, 0, 0, 0, 0]),
    ("Two corners", [1, 0, 0, 0, 0]),
    ("Separator", [1, 0, 0, 0, 1]),
    ("Four colours", [1, 5, 9, 4, 4]),
    ("Unequal radii", [1, 1, 1, 0, 0]),
    ("Scaled radius", [1, 0, 0, 0, 0]),
    ("Clipped content", [1, 0, 0, 1, 0]),
    ("Single-colour ring", [1, 0, 1, 0, 1]),
    ("Scaled uneven ring", [1, 2, 3, 1, 1]),
    ("Rounded pill", [1, 0, 0, 0, 0]),
    ("Bordered rounded pill", [1, 0, 0, 0, 0]),
    ("Short pill", [1, 0, 0, 0, 0]),
    ("Bordered short pill", [1, 0, 0, 0, 0]),
    ("Circle", [1, 0, 0, 0, 0]),
    ("Bordered circle", [1, 0, 0, 0, 0]),
    ("Scaled circle", [1, 0, 0, 0, 0]),
    ("Bordered scaled circle", [1, 0, 0, 0, 0]),
    ("Overlapping square bands", [1, 0, 0, 0, 2]),
];

fn source() -> Result<PathBuf> {
    paint_source(FIXTURE)
}

fn paint_source(fixture: &str) -> Result<PathBuf> {
    let source = root().join(format!("target/painted-boxes-{}", std::process::id()));
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    fs::copy(root().join("apps/hello/app.json"), source.join("app.json"))
        .map_err(|error| error.to_string())?;
    let path = source.join("app.contract");
    fs::write(&path, fixture).map_err(|error| error.to_string())?;
    Ok(path)
}

fn census(device: &mut Simulator, product: &Product, args: &[&str]) -> Result<Value> {
    let name = "appearance.json";
    let path = device.documents(product)?.join(name);
    if path.exists() {
        fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    let pid = device.start(
        product,
        &[&["--appearance-suite", "--paint-census"], args].concat(),
    )?;
    let row = device.tree(product, name, pid);
    device.stop(pid)?;
    row
}

fn violations(row: &Value) -> Vec<String> {
    let mut failures: Vec<_> = KINDS
        .iter()
        .filter_map(|(kind, expected)| {
            let reading = &row["kinds"][kind]["counts"];
            let keys = ["painted", "masks", "shapes", "bounds", "sublayers"];
            let counts = keys.map(|key| reading[key].as_u64());
            (counts != expected.map(Some))
                .then(|| format!("{kind}: {reading}, expected {expected:?}"))
        })
        .collect();
    for (index, changed) in [1, 8].into_iter().enumerate() {
        let measured = &row["restyles"][index];
        if measured["changed"] != changed
            || measured["allocated"] != serde_json::json!(vec![0; 8])
            || measured["preserved"] != serde_json::json!(vec![true; 8])
        {
            failures.push(format!("{changed} restyles: {measured}"));
        }
    }
    failures
}

#[test]
fn painted_box_fixture_is_admitted_with_appearance() -> Result<()> {
    let plan = contract::compile(FIXTURE).map_err(|error| error.to_string())?;
    assert!(exact_apple_tool::selection::appearance(&plan));
    let refusals = exact_apple_tool::selection::style_refusals(&plan);
    assert!(refusals.is_empty(), "{refusals:?}");
    Ok(())
}

#[test]
#[ignore = "counts the mounted UIKit layer tree on an owned simulator"]
fn painted_boxes_pay_for_their_geometry() -> Result<()> {
    let _lease = super::appearance_lease()?;
    super::hourly::catalogue(true)?;
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-appearance",
        &source()?,
    )?;
    let mut device =
        Simulator::named_for_automation(&format!("painted-boxes-{}", std::process::id()))?;
    device.install(&product)?;
    let actual = census(&mut device, &product, &[])?;
    eprintln!("mounted paint: {actual}");
    assert_eq!(actual["refusal"], "");
    let failures = violations(&actual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    let roundoff = census(
        &mut device,
        &product,
        &["--applier-seed", "rejects-rounded-pill"],
    )?;
    assert_eq!(roundoff["refusal"], "");
    let failures = violations(&roundoff);
    eprintln!("pill roundoff: {failures:?}");
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(failures[0].starts_with("Rounded pill:"));
    assert!(failures[1].starts_with("Bordered rounded pill:"));

    let masked = census(
        &mut device,
        &product,
        &["--applier-seed", "always-masks-paint"],
    )?;
    let failures = violations(&masked);
    eprintln!("masked paint: {masked}");
    assert_eq!(masked["refusal"], "");
    assert_eq!(failures.len(), 19, "{}", failures.join("\n"));
    for &(kind, _) in KINDS {
        assert!(
            masked["kinds"][kind]["counts"]["masks"].as_u64().unwrap() >= 1,
            "{kind}: {masked}"
        );
    }
    let mut seeded_failures = Vec::new();
    for seed in ["replaces-mounted-paint-root", "adds-plain-paint-sublayer"] {
        let seeded = census(&mut device, &product, &["--applier-seed", seed])?;
        assert_eq!(seeded["refusal"], "");
        let failures = violations(&seeded);
        eprintln!("{seed}: {failures:?}");
        seeded_failures.push(failures);
    }
    assert_eq!(
        seeded_failures.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 3]
    );
    assert!(seeded_failures[0][0].starts_with("1 restyles:"));
    assert!(seeded_failures[0][1].starts_with("8 restyles:"));
    for (failure, kind) in
        seeded_failures[1]
            .iter()
            .zip(["Plain:", "Uniform border:", "Separator:"])
    {
        assert!(failure.starts_with(kind), "{failure}");
    }
    device.delete()
}

#[test]
#[ignore = "restyles the same mounted border and separator under a scoped scheme"]
fn scoped_scheme_repaints_the_native_border_and_separator() -> Result<()> {
    check_paint_colours(FIXTURE, "--paint-dark", |row| {
        for kind in ["Uniform border", "Separator"] {
            assert_eq!(row["light"][kind], serde_json::json!([176, 71, 40, 255]));
            assert_eq!(row["dark"][kind], serde_json::json!([238, 184, 89, 255]));
        }
    })
}

#[test]
#[ignore = "checks automatic safe-area paint and hit targets on an iOS simulator"]
fn automatic_viewport_follows_the_opaque_root() -> Result<()> {
    check_paint_colours(
        include_str!("viewport.contract"),
        "--paint-viewport",
        |row| {
            assert_eq!(row["failures"], serde_json::json!([]), "{row}");
            assert_eq!(row["comparisons"], 21, "{row}");
        },
    )
}

#[test]
#[ignore = "changes the native window appearance with a nested light scope"]
fn window_appearance_repaints_inherited_layers_and_respects_a_pinned_scope() -> Result<()> {
    check_paint_colours(include_str!("window.contract"), "--paint-window", |row| {
        let light = serde_json::json!([255, 255, 255, 255]);
        let dark = serde_json::json!([28, 28, 30, 255]);
        let light_edge = serde_json::json!([176, 71, 40, 255]);
        let dark_edge = serde_json::json!([238, 184, 89, 255]);
        for (stage, dark_mode) in [
            ("initial", false),
            ("window dark", true),
            ("window light", false),
            ("box dark", true),
            ("box inherited", false),
            ("route pinned", false),
            ("route inherited", true),
            ("Light", false),
            ("Dark", true),
            ("System", row["systemDark"].as_bool().unwrap()),
        ] {
            let fills = &row["fills"][stage];
            let (fill, edge) = if dark_mode {
                (&dark, &dark_edge)
            } else {
                (&light, &light_edge)
            };
            assert_eq!(&fills["first"], fill, "{stage}: {fills}");
            assert_eq!(&fills["first-border"], edge, "{stage}: {fills}");
            assert_eq!(&fills["first-shadow"], edge, "{stage}: {fills}");
            for (key, expected) in [
                ("first-under", serde_json::json!([48, 96, 208, 255])),
                ("inset-opacity", serde_json::json!([128, 255])),
                ("caster-0", serde_json::json!([1, 1, 0, 1])),
                ("caster-1", serde_json::json!([1, 0, 0, 1])),
            ] {
                assert_eq!(fills[key], expected, "{stage} {key}: {fills}");
            }
            assert_eq!(fills["Pinned"], light, "{stage}: {fills}");
        }
        assert_eq!(row["inherits"], true, "{row}");
        assert_eq!(row["failures"], serde_json::json!([]), "{row}");
    })
}

#[test]
#[ignore = "reads one mounted UIKit paragraph across style-only and text changes"]
fn inline_runs_keep_spacing_weight_and_ink_on_the_owning_label() -> Result<()> {
    fn check(row: &Value) {
        assert_eq!(row["failures"], serde_json::json!([]), "{row}");
        assert_eq!(row["comparisons"], 81, "{row}");
    }
    let source = include_str!("inline.contract");
    check_paint_colours(source, "--paint-runs", check)?;
    // Without the hidden run the product uses the flat accessibility traversal.
    let flat = source.replace("        text \"decoration\" aria-hidden=true\n", "");
    assert_ne!(flat, source);
    check_paint_colours(&flat, "--paint-runs", check)
}

#[test]
#[ignore = "renders a shaped paragraph on the iOS simulator"]
fn shaped_search_match_loses_its_highlight_when_only_the_background_changes() -> Result<()> {
    let source = r##"component App:
  state stage = 0
  action advance:
    stage = stage + 1
  view:
    column:
      text "Control" text-wrap="balance"
      text testId="runs" font-size=20:
        text "Café "
        text "Match" background-color=(stage == 0 ? "#ffdd00" : "transparent")
        text " Three"
      button press=advance:
        text "Advance"
"##;
    check_paint_colours(source, "--paint-glyphs", |row| {
        assert_eq!(row["failures"], serde_json::json!([]), "{row}");
        assert_eq!(row["comparisons"], 4, "{row}");
    })
}

fn check_paint_colours(fixture: &str, mode: &str, check: impl Fn(&Value)) -> Result<()> {
    let _lease = super::appearance_lease()?;
    super::hourly::catalogue(true)?;
    let source = paint_source(fixture)?;
    let mut device =
        Simulator::named_for_automation(&format!("paint-colours-{}", std::process::id()))?;
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "apple-appearance",
            &source,
        )?;
        device.install(&product)?;
        let row = census(&mut device, &product, &[mode])?;
        eprintln!("{mode} (development={development}): {row}");
        assert_eq!(row["refusal"], "", "{row}");
        check(&row);
    }
    device.delete()
}

#[path = "paint_pixels.rs"]
mod pixels;
