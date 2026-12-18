use exact_apple_tool::{
    build::{self, Options, Product},
    root, run, strings, Result,
};
use exact_session_host::lease::Holder;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const FIXTURE: &str = include_str!("app.contract");
include!("colour.rs");
const AWAITED: &[&str] = &[];
const AWAITED_TRANSITIONS: &[&str] = &[
    "open alert refuses action and projection changes together",
    "sheet and action menu keep live authored appearance",
    "fractional tint role names its refusal and repair",
    PRESS_BEFORE_VIEWPORT,
];

fn transition(name: &str, findings: Vec<String>) -> Result<()> {
    match (AWAITED_TRANSITIONS.contains(&name), findings.is_empty()) {
        (false, true) => Ok(()),
        (true, false) => {
            eprintln!("awaited {name}\n{}", findings.join("\n"));
            Ok(())
        }
        (true, true) => Err(format!("{name} now holds. Remove the awaited entry.").into()),
        (false, false) => Err(findings.join("\n").into()),
    }
}

#[test]
fn fixture_compiles_and_names_each_admission() {
    let plan = contract::compile(FIXTURE).unwrap();
    for fixture in [
        include_str!("head-order.contract"),
        include_str!("alert-refusal.contract"),
        include_str!("header-head.contract"),
        include_str!("scoped-dialogs.contract"),
        include_str!("two-tabs.contract"),
        include_str!("safe_area.contract"),
    ] {
        contract::compile(fixture).expect("scene admission fixture compiles");
    }
    let failures = exact_apple_tool::selection::style_refusals(&plan);
    for (feature, style) in [("accent", "accent_color"), ("scheme", "color_scheme")] {
        assert_eq!(
            failures.iter().any(|(_, name)| *name == style),
            AWAITED.contains(&feature),
            "{failures:?}"
        );
    }
    assert_eq!(
        exact_scene::Kind::Head.presented(exact_scene::Host::Uikit),
        cfg!(exact_scene_admission) && !AWAITED.contains(&"head")
    );
    assert_eq!(
        exact_scene::Role::Region.presented(exact_scene::Host::Uikit),
        cfg!(exact_scene_admission) && !AWAITED.contains(&"region")
    );
    assert!(!exact_scene::Kind::Canvas.presented(exact_scene::Host::Uikit));
}

fn source(keep: &[&str]) -> PathBuf {
    fixture_source(keep, 0, false, "", true)
}

fn fixture_source(
    keep: &[&str],
    retained: usize,
    cold_light: bool,
    routes: &str,
    scroll: bool,
) -> PathBuf {
    let dir = root().join(format!(
        "target/scene-admission/fixture-{}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("app.json"), include_str!("app.json")).unwrap();
    let mut text = FIXTURE.to_owned();
    for (feature, anchors) in [
        (
            "head",
            &["      head title=title description=\"Only the native title is used\"\n"][..],
        ),
        ("region", &[" role=\"region\""][..]),
        (
            "accent",
            &[
                " accent-color=\"light-dark(#aa2211, #ee8866)\"",
                " accent-color=\"auto\"",
            ][..],
        ),
        (
            "scheme",
            &[
                " color-scheme=\"dark\"",
                " color-scheme=scheme",
                " color-scheme=\"light\"",
            ][..],
        ),
    ] {
        if !keep.contains(&feature) {
            for anchor in anchors {
                assert_eq!(text.matches(anchor).count(), 1, "fixture anchor {anchor}");
                text = text.replacen(anchor, "", 1);
            }
        }
    }
    if !scroll {
        let anchor = "      scroll ";
        assert_eq!(text.matches(anchor).count(), 1, "fixture scroll anchor");
        text = text.replacen(anchor, "      view ", 1);
        let anchor = "            text \"Light ink\" color=\"light-dark(#112233, #ddeeff)\"\n";
        assert_eq!(text.matches(anchor).count(), 1, "fixture symbol anchor");
        let symbol = "          view color-scheme=transient\n            image \"symbol:sf/star.fill\" width=20 height=20 color=\"light-dark(#112233, #ddeeff)\" background-color=\"light-dark(#223344, #ccddee)\" aria-label=\"Scoped symbol\"\n";
        text = text.replacen(anchor, &format!("{anchor}{symbol}"), 1);
        let anchor = "  state scheme = \"normal\"\n";
        assert_eq!(
            text.matches(anchor).count(),
            1,
            "fixture derived scheme anchor"
        );
        text = text.replacen(
            anchor,
            &format!("{anchor}  derive transient = scheme == \"normal\" ? \"dark\" : \"normal\"\n"),
            1,
        );
    }
    text.insert_str(0, routes);
    if cold_light {
        for (initial, settled) in [
            ("state scheme = \"normal\"", "state scheme = \"light\""),
            ("state metadata = false", "state metadata = true"),
        ] {
            assert_eq!(text.matches(initial).count(), 1, "fixture state anchor");
            text = text.replacen(initial, settled, 1);
        }
    }
    for _ in 0..retained {
        text.push_str("      view height=0\n");
    }
    let path = dir.join("app.contract");
    fs::write(&path, text).unwrap();
    path
}

fn landmark<'a>(nodes: &'a Value, name: &str) -> Option<&'a Value> {
    nodes.as_array()?.iter().find_map(|n| {
        if n["name"] == name {
            Some(n)
        } else {
            landmark(&n["children"], name)
        }
    })
}

fn presents_landmark(admission: &Value, name: &str) -> bool {
    landmark(&admission["access"], name).is_some_and(|region| {
        region["element"] == false
            && region["type"] == admission["landmark"]
            && region["children"].as_array().is_some_and(|children| {
                children
                    .iter()
                    .map(|child| child["name"].as_str())
                    .eq([Some("First departure"), Some("Second departure")])
            })
    })
}

fn presented(feature: &str, tree: &Value, dark: bool) -> std::result::Result<(), String> {
    let a = &tree["admission"];
    let refusal = &a["sceneRefusal"];
    if refusal.as_str().is_some_and(|r| !r.is_empty()) {
        return Err(refusal.to_string());
    }
    let refusal = &tree["sessions"][0]["refusal"];
    if refusal != "" {
        return Err(refusal.to_string());
    }
    let scheme = if dark { 2 } else { 1 };
    let checks = match feature {
        "head" => vec![
            ("head.title", a["title"] == "Platform fixture"),
            (
                "head.no-view",
                a["heads"] == json!([{"view":false,"frame":[0,0,0,0]}]),
            ),
        ],
        "region" => vec![("region.landmark", presents_landmark(a, "Departures"))],
        "accent" => vec![
            (
                "accent.authored",
                a["tints"]["First departure"]
                    == if dark {
                        json!([238, 136, 102, 255])
                    } else {
                        json!([170, 34, 17, 255])
                    },
            ),
            (
                "accent.auto",
                a["system"] == json!([27, 110, 71, 255])
                    && a["tints"]["Default control"] == a["system"],
            ),
        ],
        "scheme" => vec![
            ("scheme.window", a["windowStyle"] == scheme),
            (
                "scheme.traits",
                a["styles"]["Default control"] == 2
                    && a["styles"]["Dark scope"] == 2
                    && a["styles"]["Light scope"] == 1,
            ),
            (
                "scheme.ink",
                a["ink"]["Dark ink"] == json!([221, 238, 255, 255])
                    && a["ink"]["Light ink"] == json!([17, 34, 51, 255]),
            ),
        ],
        "safe area" => vec![(
            "safe area",
            a["window"] == a["scroll"]
                && a["safeArea"]
                    .as_array()
                    .zip(a["padding"].as_array())
                    .is_some_and(|(safe, padding)| {
                        safe.len() == 4
                            && padding.len() == 4
                            && safe.iter().any(|v| v.as_f64().is_some_and(|x| x > 0.0))
                            && safe.iter().zip(padding).all(|(s, p)| {
                                s.as_f64()
                                    .zip(p.as_f64())
                                    .is_some_and(|(s, p)| (s - p).abs() < 0.51)
                            })
                    }),
        )],
        _ => panic!("unknown feature {feature}"),
    };
    checks
        .into_iter()
        .find(|(_, holds)| !holds)
        .map_or(Ok(()), |(property, _)| Err(format!("{property}: {a}")))
}

fn capture(documents: &Path, name: &str) -> Result<Value> {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(bytes) = fs::read(documents.join(name)) {
            let evidence = root().join("target/scene-admission");
            fs::write(evidence.join(name), &bytes).map_err(|e| e.to_string())?;
            return serde_json::from_slice(&bytes).map_err(|e| e.to_string().into());
        }
        if Instant::now() >= until {
            return Err(format!("UIKit wrote no {name}; inspect the simulator log").into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

struct Appearance {
    device: String,
    before: String,
}

impl Appearance {
    fn saved(device: &str) -> Result<Self> {
        let before = run("xcrun", &strings(&["simctl", "ui", device, "appearance"]))?;
        Ok(Self {
            device: device.into(),
            before: before.trim().into(),
        })
    }

    fn restore(mut self) -> Result<()> {
        let before = std::mem::take(&mut self.before);
        self.set(&before)
    }

    fn set(&self, mode: &str) -> Result<()> {
        run(
            "xcrun",
            &strings(&["simctl", "ui", &self.device, "appearance", mode]),
        )
        .map(drop)
    }
}

impl Drop for Appearance {
    fn drop(&mut self) {
        if !self.before.is_empty() {
            let _ = self.set(&self.before);
        }
    }
}

fn launch(
    device: &mut pool::Device,
    product: &Product,
    name: &str,
    extra: &[&str],
    next: Option<&str>,
) -> Result<(Value, Option<Value>)> {
    let documents = device.documents(product)?;
    let checkpoint = |suffix: &str| format!("{name}-{suffix}");
    let second = next.map(checkpoint);
    for name in std::iter::once(name).chain(second.as_deref()) {
        let path = documents.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    let pid = device.start(
        product,
        &[&["--tree", name, "--scene-admission"], extra].concat(),
    )?;
    let first = capture(&documents, name);
    let second = second.map(|name| capture(&documents, &name)).transpose();
    device.stop(pid)?;
    Ok((first?, second?))
}

fn expectation(feature: &str, result: std::result::Result<(), String>) -> Result<()> {
    let reason = match feature {
        "head" => "does not present Head",
        "region" => "does not present region",
        "safe area" => "safe area:",
        _ => "",
    };
    match result {
        Ok(()) if !AWAITED.contains(&feature) => Ok(()),
        Err(error)
            if AWAITED.contains(&feature) && !reason.is_empty() && error.contains(reason) =>
        {
            Ok(())
        }
        other => Err(format!("{feature}: unexpected result {other:?}").into()),
    }
}

#[test]
#[ignore = "builds both publications and reads UIKit on a leased simulator"]
fn presents_scene_admission() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    let mut findings = vec![];
    const FEATURES: [&str; 5] = ["head", "region", "accent", "scheme", "safe area"];
    for development in [false, true] {
        for feature in FEATURES.into_iter().chain(["all"]) {
            let single = [feature];
            let checks = if feature == "all" {
                &FEATURES[..]
            } else {
                &single[..]
            };
            let options = Options {
                simulator: true,
                development,
                reference: false,
            };
            let result = (|| -> Result<()> {
                let product =
                    match build::build_app_from(options, "scene-admission", &source(checks)) {
                        Ok(product) => product,
                        Err(error) => {
                            let message = error.to_string();
                            let expected: Vec<_> =
                                [("accent", "accent_color"), ("scheme", "color_scheme")]
                                    .into_iter()
                                    .filter(|(feature, _)| {
                                        checks.contains(feature) && AWAITED.contains(feature)
                                    })
                                    .map(|(_, style)| style)
                                    .collect();
                            if !expected.is_empty()
                                && message.contains("UIKit cannot present")
                                && expected.iter().all(|style| message.contains(style))
                            {
                                eprintln!("development={development} {feature}: {message}");
                                return Ok(());
                            }
                            return Err(error);
                        }
                    };
                device.install(&product)?;
                for dark in if feature == "all" {
                    &[false, true][..]
                } else {
                    &[false][..]
                } {
                    appearance.set(if *dark { "dark" } else { "light" })?;
                    let name = format!("scene-admission-{feature}-{development}-{dark}.json")
                        .replace(' ', "-");
                    let rotates = checks.contains(&"safe area");
                    let arguments: &[&str] = if rotates {
                        &["--rotate-admission"]
                    } else {
                        &[]
                    };
                    let (tree, landscape) = launch(
                        &mut device,
                        &product,
                        &name,
                        arguments,
                        rotates.then_some("landscape"),
                    )?;
                    for check in checks {
                        let result = presented(check, &tree, *dark);
                        eprintln!("development={development} dark={dark} {check}: {result:?}");
                        if let Err(error) = expectation(check, result) {
                            findings.push(error.to_string());
                        }
                    }
                    if let Some(row) = landscape {
                        if tree["admission"]["safeArea"] == row["admission"]["safeArea"]
                            || !row["rotationError"].is_null()
                        {
                            return Err(format!("rotation did not change insets: {row}").into());
                        }
                        let result = presented("safe area", &row, *dark);
                        eprintln!("development={development} dark={dark} landscape: {result:?}");
                        if let Err(error) = expectation("safe area", result) {
                            findings.push(error.to_string());
                        }
                    }
                }
                if development {
                    let seeds: &[(&str, &str)] = match feature {
                        "head" => &[
                            ("head-drops-title", "head.title"),
                            ("head-mounts-view", "head.no-view"),
                        ],
                        "region" => &[("region-flattens", "region.landmark")],
                        "accent" => &[
                            ("drops-accent", "accent.authored"),
                            ("accent-keeps-inherited", "accent.auto"),
                        ],
                        "scheme" => &[("scheme-window", "scheme.window")],
                        _ => &[],
                    };
                    for (seed, property) in seeds {
                        let (row, _) = launch(
                            &mut device,
                            &product,
                            &format!("scene-admission-{seed}.json"),
                            &["--applier-seed", seed],
                            None,
                        )?;
                        let reason = presented(feature, &row, false)
                            .expect_err("the seeded behaviour must fail the same UIKit assertion");
                        assert!(
                            reason.starts_with(&format!("{property}:")),
                            "{seed} failed before the assertion: {reason}"
                        );
                        eprintln!("seed {seed} refused: {property}");
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                findings.push(format!("development={development} {feature}: {error}"));
            }
        }
    }
    appearance.restore()?;
    device.delete()?;
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

#[test]
#[ignore = "reads title precedence across removal, push and back on both simulator publications"]
fn heads_follow_document_order_and_the_active_route() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-head-order", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let source = source(&[]);
    fs::write(&source, include_str!("head-order.contract")).map_err(|e| e.to_string())?;
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let (tree, _) = launch(
            &mut device,
            &product,
            "scene-admission-head-order.json",
            &["--head-order"],
            None,
        )?;
        let depths = tree["firstHeadDepths"]
            .as_array()
            .expect("initial Head depths");
        assert_eq!(depths.len(), 2, "{tree}");
        assert_eq!(depths[0], depths[1], "the initial Heads must tie in depth");
        assert_eq!(
            tree["headOrder"],
            json!([
                "Second title",
                "First title",
                "Detail title",
                "First title",
                ""
            ]),
            "{tree}"
        );
        assert_eq!(
            tree["backTitles"],
            json!([
                ["Second title"],
                ["First title"],
                ["First title", "Detail title"],
                ["First title"],
                [""]
            ]),
            "{tree}"
        );
    }
    device.delete()?;
    Ok(())
}

#[test]
#[ignore = "compares mounted UIKit paint across four scene transitions on a simulator"]
fn scoped_paint_follows_mounts() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-mounts", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source(&["scheme"]),
        )?;
        device.install(&product)?;
        let (tree, _) = launch(
            &mut device,
            &product,
            "scene-admission-mounts.json",
            &["--scope-mounts"],
            None,
        )?;
        let mounts = &tree["scopeMounts"];
        for (sequence, expected) in [
            ("enters-dark", json!([221, 238, 255, 255])),
            ("moves-to-light", json!([17, 34, 51, 255])),
            ("outlives-dark", json!([17, 34, 51, 255])),
            ("new-generation", json!([221, 238, 255, 255])),
        ] {
            if mounts[sequence]["cold"] != expected || mounts[sequence]["live"] != expected {
                findings.push(format!(
                    "development={development} {sequence}: expected {expected}; got {mounts}"
                ));
            }
        }
        if development {
            let (seeded, _) = launch(
                &mut device,
                &product,
                "scene-admission-mount-seed.json",
                &[
                    "--scope-mounts",
                    "--applier-seed",
                    "scope-skips-mounted-paint",
                ],
                None,
            )?;
            for sequence in [
                "enters-dark",
                "moves-to-light",
                "outlives-dark",
                "new-generation",
            ] {
                let good = &mounts[sequence];
                let seed = &seeded["scopeMounts"][sequence];
                assert_eq!(seed["cold"], good["cold"], "{seeded}");
                assert!(seed["live"].is_array(), "{seeded}");
                assert_ne!(
                    seed["live"], good["live"],
                    "{sequence} mount seed kept the correct colour"
                );
                eprintln!(
                    "{sequence}: mount seed kept {}, expected {}",
                    seed["live"], good["live"]
                );
            }
        }
    }
    appearance.restore()?;
    device.delete()?;
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

#[test]
#[ignore = "reads the installed SF symbol and its drawn colour on a simulator"]
fn scoped_symbol_draws_authored_foreground() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-symbol", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let source = fixture_source(&["accent", "scheme"], 0, false, "", false);
    let authored = fs::read_to_string(&source).map_err(|e| e.to_string())?;
    let image = "image \"symbol:sf/star.fill\"";
    assert_eq!(authored.matches(image).count(), 1);
    fs::write(
        &source,
        authored.replacen(image, &format!("{image} color-scheme=transient"), 1),
    )
    .map_err(|e| e.to_string())?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let (before, after) = launch(
            &mut device,
            &product,
            "scene-admission-symbol.json",
            &["--symbol-foreground", "--change-admission"],
            Some("changed"),
        )?;
        for (state, tree, expected) in [
            (
                "initial dark",
                before,
                json!({"installed":true,"rgba":[221,238,255,255]}),
            ),
            (
                "inherited light",
                after.unwrap(),
                json!({"installed":true,"rgba":[17,34,51,255]}),
            ),
        ] {
            if tree["symbolForeground"] != expected {
                findings.push(format!(
                    "development={development} {state}: expected {expected}, read {}",
                    tree["symbolForeground"]
                ));
            }
        }
        if development {
            let (_, seeded) = launch(
                &mut device,
                &product,
                "scene-admission-symbol-foreground-seed.json",
                &[
                    "--symbol-foreground",
                    "--change-admission",
                    "--applier-seed",
                    "scope-erases-symbol-ink",
                ],
                Some("changed"),
            )?;
            let seeded = seeded.unwrap();
            assert_eq!(
                seeded["symbolForeground"],
                json!({"installed":true,"rgba":[170,34,17,255]})
            );
            eprintln!(
                "scoped symbol seed drew the enclosing red tint instead of the authored foreground"
            );
        }
    }
    appearance.restore()?;
    device.delete()?;
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

#[test]
#[ignore = "reads the scene catalogue of a native two-tab app with no admissions"]
fn native_tabs_keep_their_scene_catalogue() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-native-tabs", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let source = source(&[]);
    let authored = include_str!("two-tabs.contract");
    let plan = contract::compile(authored).unwrap();
    assert_eq!(plan.routes.iter().filter(|route| route.tab).count(), 2);
    assert!(exact_apple_tool::selection::native_hints(&plan));
    fs::write(&source, authored).map_err(|e| e.to_string())?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let (tree, _) = launch(
            &mut device,
            &product,
            "scene-admission-native-tabs.json",
            &["--native-without-admissions"],
            None,
        )?;
        assert_eq!(tree["admission"]["sceneRefusal"], "");
        if development {
            assert_eq!(tree["colourScopeReads"], 0, "{tree}");
        }
        if tree["sceneSchema"] != 23 {
            findings.push(format!("development={development}: empty admission selection published schema {}, expected 23", tree["sceneSchema"]));
        }
    }
    device.delete()?;
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    Ok(())
}

#[test]
#[ignore = "links and presents an image inside a UIKit button"]
fn a_button_receives_the_hit_at_its_images_corner() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join(format!("target/scene-image-control-{}", std::process::id()));
    fs::create_dir_all(&fixture).unwrap();
    let source = fixture.join("app.contract");
    fs::write(&source, include_str!("image-button.contract")).unwrap();
    let mut device = pool::Device::lease(
        Holder::current("scene-image-control", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let result = (|| -> Result<()> {
        for development in [false, true] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "scene-admission",
                &source,
            )?;
            let symbols = fs::read_to_string(product.bundle.with_file_name("symbols.txt"))
                .map_err(|e| e.to_string())?;
            assert!(symbols.contains("SceneImageViewC5point6inside4with"));
            device.install(&product)?;
            for (seed, expected) in std::iter::once(("", "Picture control"))
                .chain(development.then_some(("image-takes-control-hit", "image")))
            {
                let (tree, _) = launch(
                    &mut device,
                    &product,
                    "scene-image-control.json",
                    &["--image-corner", "--applier-seed", seed],
                    None,
                )?;
                assert_eq!(tree["imageCornerHit"], expected, "{tree}");
                eprintln!("development={development} seed={seed:?}: the corner hit {expected}");
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted?;
    Ok(())
}

#[test]
#[ignore = "compares UIKit's retained button with a cold snapshot after scope removal"]
fn whole_snapshot_clears_absent_scopes() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-whole", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source(&["scheme"]),
        )?;
        device.install(&product)?;
        let (tree, _) = launch(
            &mut device,
            &product,
            "scene-admission-whole.json",
            &["--scope-whole"],
            None,
        )?;
        let whole = &tree["scopeMounts"];
        assert_eq!(
            whole["before"],
            json!({"scheme":2,"tint":[170,34,17,255]}),
            "{whole}"
        );
        assert_eq!(whole["refused"], whole["before"], "{whole}");
        assert!(
            whole["refusal"]
                .as_str()
                .is_some_and(|s| s.contains("does not follow the held")),
            "{whole}"
        );
        assert_eq!(whole["retained"], true, "{whole}");
        assert_eq!(
            whole["cold"],
            json!({"scheme":1,"tint":[27,110,71,255]}),
            "{whole}"
        );
        if whole["after"] != whole["cold"] {
            findings.push(format!(
                "development={development}: the retained button kept its override: {whole}"
            ));
        }
        let last = &whole["last"];
        let restored = |row: &Value| row["after"] == row["cold"] && row["next"] == row["cold"];
        let quiet = |row: &Value| {
            row["nextWork"] == json!([0, 0, 0]) && row["coldWork"] == json!([0, 0, 0])
        };
        assert_eq!(last["before"], whole["before"], "{whole}");
        assert_eq!(last["retained"], true, "{last}");
        assert_eq!(last["cold"], whole["cold"], "{whole}");
        assert!(restored(last), "{last}");
        if development {
            // One last row is read and one affected node visited. Cold and later
            // unscoped publications perform zero attempts, reads or visits.
            assert_eq!(last["removalWork"], json!([1, 1, 1]), "{last}");
            assert!(quiet(last), "{last}");
            for seed in ["scope-skips-last-removal", "scope-attempts-without-rows"] {
                let (row, _) = launch(
                    &mut device,
                    &product,
                    "scene-admission-last-scope-seed.json",
                    &["--scope-whole", "--applier-seed", seed],
                    None,
                )?;
                let seeded = &row["scopeMounts"]["last"];
                assert_eq!(seeded["cold"], last["cold"], "{seed}: {seeded}");
                if seed == "scope-skips-last-removal" {
                    assert_eq!(seeded["after"], last["before"], "{seeded}");
                    assert!(!restored(seeded), "{seeded}");
                } else {
                    assert!(restored(seeded), "{seeded}");
                    assert_eq!(seeded["nextWork"][0], 1, "{seeded}");
                    assert!(!quiet(seeded), "{seeded}");
                }
                eprintln!("{seed} refused: {seeded}");
            }
            let (row, _) = launch(
                &mut device,
                &product,
                "scene-admission-whole-seed.json",
                &[
                    "--scope-whole",
                    "--applier-seed",
                    "scope-keeps-whole-override",
                ],
                None,
            )?;
            let seeded = &row["scopeMounts"];
            assert_eq!(seeded["cold"], whole["cold"], "{seeded}");
            assert_eq!(seeded["after"], seeded["before"], "{seeded}");
            assert_ne!(seeded["after"], seeded["cold"], "{seeded}");
            eprintln!("the whole-snapshot seed kept the removed scheme and tint");
        }
    }
    appearance.restore()?;
    device.delete()?;
    transition("whole snapshot drops both button overrides", findings)
}

#[test]
#[ignore = "checks that a live alert rejects every projection in a candidate publication"]
fn open_alert_refusal_keeps_the_held_projections() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-alert-refusal", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let source = source(&[]);
    fs::write(&source, include_str!("alert-refusal.contract")).map_err(|e| e.to_string())?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let (before, after) = launch(
            &mut device,
            &product,
            "scene-admission-alert-refusal.json",
            &["--change-admission", "--with-alert"],
            Some("changed"),
        )?;
        let after = after.unwrap();
        let refusal = &after["sessions"][0]["refusal"];
        assert!(
            refusal
                .as_str()
                .is_some_and(|error| error.contains("open alert action list changed")),
            "{after}"
        );
        assert_eq!(
            before["alert"],
            json!({"title":"Confirm","actions":["Original action"]})
        );
        assert_eq!(before["admission"]["title"], "Platform fixture");
        assert!(
            presents_landmark(&before["admission"], "Departures"),
            "{before}"
        );
        assert_eq!(
            before["admission"]["tints"]["Default control"],
            json!([90, 90, 90, 204]),
            "UIKit dims the authored red while the alert is live"
        );
        assert_eq!(after["alert"], before["alert"]);
        if after["sessions"][0]["revision"] != before["sessions"][0]["revision"]
            || after["admission"]["title"] != before["admission"]["title"]
            || !presents_landmark(&after["admission"], "Departures")
            || after["admission"]["tints"]["Default control"]
                != before["admission"]["tints"]["Default control"]
        {
            findings.push(format!(
                "development={development}: refused alert candidate changed the held UI: {after}"
            ));
        }
    }
    appearance.restore()?;
    device.delete()?;
    transition(
        "open alert refuses action and projection changes together",
        findings,
    )
}

#[test]
#[ignore = "checks a document Head inside a bar-projected header through a coverage change"]
fn an_active_head_survives_native_bar_coverage() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-header-title", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let source = source(&[]);
    fs::write(&source, include_str!("header-head.contract")).map_err(|e| e.to_string())?;
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        let (before, after) = launch(
            &mut device,
            &product,
            "scene-admission-header-title.json",
            &["--change-admission", "--header-head"],
            Some("changed"),
        )?;
        let after = after.unwrap();
        assert_eq!(before["navigationBarsHidden"], json!([false]), "{before}");
        assert_eq!(after["navigationBarsHidden"], json!([true]), "{after}");
        assert_eq!(after["sessions"][0]["refusal"], "", "{after}");
        assert_eq!(
            before["headOrder"],
            json!(["Document title", "History"]),
            "{before}"
        );
        assert_eq!(before["coveredHeads"], 2, "{before}");
        assert_eq!(after["coveredHeads"], 0, "{after}");
        for (mode, tree) in [("bar projected", before), ("bar hidden", after)] {
            assert_eq!(
                tree["admission"]["title"], "Document title",
                "development={development} {mode}: {tree}"
            );
        }
    }
    device.delete()?;
    Ok(())
}

#[test]
#[ignore = "compares a live sheet and action menu's UIKit appearance across a scope change"]
fn sheet_and_menu_follow_their_authored_scope() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-presentations", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let source = source(&[]);
    fs::write(&source, include_str!("scoped-dialogs.contract")).map_err(|e| e.to_string())?;
    let initial = json!({"scheme":2,"tint":[170,34,17,255]});
    let settled = json!({"scheme":1,"tint":[0,34,170,255]});
    let mut findings = Vec::new();
    for development in [false, true] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "scene-admission",
            &source,
        )?;
        device.install(&product)?;
        for surface in ["Open sheet", "Open menu"] {
            let args = ["--change-admission", "--open-admission-dialog", surface];
            let (before, after) = launch(
                &mut device,
                &product,
                "scene-admission-scoped-dialog.json",
                &args,
                Some("changed"),
            )?;
            let (cold, _) = launch(
                &mut device,
                &product,
                "scene-admission-scoped-dialog-cold.json",
                &[&args[..], &["--presettle-dialog-scope"]].concat(),
                None,
            )?;
            let after = after.unwrap();
            assert_eq!(after["samePresentation"], true, "{after}");
            assert_eq!(after["admission"]["windowStyle"], 1);
            if before["dialogAppearance"] != initial
                || after["dialogAppearance"] != settled
                || after["dialogAppearance"] != cold["dialogAppearance"]
            {
                findings.push(format!(
                    "development={development} {surface}: read {} initially, {} live and {} cold",
                    before["dialogAppearance"], after["dialogAppearance"], cold["dialogAppearance"]
                ));
            }
        }
    }
    appearance.restore()?;
    device.delete()?;
    transition(
        "sheet and action menu keep live authored appearance",
        findings,
    )
}

#[test]
#[ignore = "checks platform auto tint and refuses a fractional tint role by name"]
fn accent_roles_and_window_defaults_are_explicit() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-accent-rules", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    appearance.set("light")?;
    let mut findings = Vec::new();
    for development in [false, true] {
        let options = Options {
            simulator: true,
            development,
            reference: false,
        };
        let source = source(&["accent"]);
        let product = build::build_app_from(options, "scene-admission", &source)?;
        device.install(&product)?;
        let (row, _) = launch(
            &mut device,
            &product,
            "scene-admission-default-tint.json",
            &["--default-admission-window"],
            None,
        )?;
        let admission = &row["admission"];
        assert_eq!(
            admission["tints"]["Default control"], admission["system"],
            "{row}"
        );
        assert_eq!(
            admission["tints"]["First departure"],
            json!([170, 34, 17, 255]),
            "{row}"
        );
        assert_ne!(
            admission["tints"]["Default control"], admission["tints"]["First departure"],
            "{row}"
        );
        let authored = fs::read_to_string(&source).map_err(|e| e.to_string())?;
        let accent = "accent-color=\"light-dark(#aa2211, #ee8866)\"";
        assert_eq!(authored.matches(accent).count(), 1);
        fs::write(
            &source,
            authored.replacen(accent, "accent-color=\"Highlight\"", 1),
        )
        .map_err(|e| e.to_string())?;
        let product = build::build_app_from(options, "scene-admission", &source)?;
        device.install(&product)?;
        let (row, _) = launch(
            &mut device,
            &product,
            "scene-admission-fractional-tint.json",
            &[],
            None,
        )?;
        let refusal = row["sessions"][0]["refusal"].as_str().unwrap_or("");
        if !(refusal.contains("fractional tint role Highlight") && refusal.contains("sRGB")) {
            findings.push(format!("development={development}: Highlight must name the fractional tint and its repair, read {refusal:?}"));
        }
    }
    appearance.restore()?;
    device.delete()?;
    transition(
        "fractional tint role names its refusal and repair",
        findings,
    )
}

#[test]
#[ignore = "compares a UIKit scheme change with the same cold publication and counts changed rows"]
fn scoped_colour_change_is_bounded() -> Result<()> {
    build::prebuild(true)?;
    let fixture = root().join("apple/tool/tests/scene_admission");
    let mut device = pool::Device::lease(
        Holder::current("scene-admission-work", &fixture)?,
        "org.exact.skeleton.scene-admission.release",
        true,
        |_| Ok(()),
    )?;
    let appearance = Appearance::saved(&device.id)?;
    let keep = ["head", "region", "accent", "scheme"];
    // A side-only scope change reads its changed scope rows and walks only the
    // members of changed schemes. Each member can cause at most one paint.
    let check_work = |row: &Value, scroll: bool| {
        let (paints, visits) = if scroll { (1, 4) } else { (2, 6) };
        let work = &row["work"];
        work["attempts"] == 1
            && work["publications"] == 1
            && row["work"]["scopePaints"] == paints
            && work["scopeRows"] == if scroll { 1 } else { 2 }
            && work["scopeReads"] == work["scopeRows"]
            && row["work"]["scopeVisits"]
                .as_u64()
                .is_some_and(|n| (1..=visits).contains(&n))
    };
    let symbol = |row: &Value| {
        (
            row["admission"]["symbolTint"].clone(),
            row["admission"]["symbolBacking"].clone(),
        )
    };
    let dark_symbol = (json!([221, 238, 255, 255]), json!([204, 221, 238, 255]));
    let light_symbol = (json!([17, 34, 51, 255]), json!([34, 51, 68, 255]));
    for (selection, routes, scroll) in [
        (
            "one route without a scroll",
            "routes nav\n  home \"/\"\n",
            false,
        ),
        ("cover scroll", "", true),
        (
            "two routes with a scroll",
            "routes nav\n  home \"/\"\n  other \"/other\"\n",
            true,
        ),
    ] {
        for development in [false, true] {
            for retained in [8, 64] {
                let options = Options {
                    simulator: true,
                    development,
                    reference: false,
                };
                let product = build::build_app_from(
                    options,
                    "scene-admission",
                    &fixture_source(&keep, retained, false, routes, scroll),
                )?;
                device.install(&product)?;
                appearance.set("light")?;
                let (before, after) = launch(
                    &mut device,
                    &product,
                    "scene-admission-live.json",
                    &["--change-admission"],
                    Some("changed"),
                )?;
                let after = after.unwrap();
                assert_eq!(
                    before["admission"]["styles"]["Default control"], 2,
                    "{before}"
                );
                assert_eq!(
                    after["admission"]["styles"]["Default control"], 1,
                    "{after}"
                );
                assert_eq!(before["admission"]["backing"], json!([221, 238, 255, 255]));
                assert_eq!(after["admission"]["backing"], json!([17, 34, 51, 255]));
                if !scroll {
                    assert_eq!(
                        symbol(&before),
                        dark_symbol,
                        "the installed symbol follows its cold scope"
                    );
                    assert_eq!(
                        symbol(&after),
                        light_symbol,
                        "the installed symbol follows the window after removing its scope"
                    );
                }
                assert_eq!(after["admission"]["title"], "Updated fixture", "{after}");
                assert!(
                    presents_landmark(&after["admission"], "Updated departures"),
                    "{after}"
                );
                assert!(after["changeError"].is_null(), "{after}");
                let (_, colour_only) = launch(
                    &mut device,
                    &product,
                    "scene-admission-colour-only.json",
                    &["--change-admission", "--colour-only"],
                    Some("changed"),
                )?;
                let colour_only = colour_only.unwrap();
                assert_eq!(
                    colour_only["admission"]["title"], "Platform fixture",
                    "{colour_only}"
                );
                assert!(
                    presents_landmark(&colour_only["admission"], "Departures"),
                    "{colour_only}"
                );
                assert_eq!(
                    colour_only["admission"]["backing"],
                    json!([17, 34, 51, 255])
                );
                if !scroll {
                    assert_eq!(symbol(&colour_only), light_symbol);
                }
                if development {
                    assert!(check_work(&after, scroll), "{after}");
                    assert!(check_work(&colour_only, scroll), "{colour_only}");
                    for site in ["readingOrder", "allOrder", "oldRootFilter"] {
                        assert!(
                            colour_only["work"][site]
                                .as_u64()
                                .is_some_and(|count| count >= retained as u64),
                            "{site}: {colour_only}"
                        );
                    }
                    if !scroll && retained == 8 {
                        for (seed, property) in [
                            ("scope-resolves-image-in-window", "installed symbol tint"),
                            ("scope-keeps-removed-paint", "retained layer backing"),
                        ] {
                            let (initial, changed) = launch(
                                &mut device,
                                &product,
                                "scene-admission-symbol-seed.json",
                                &["--change-admission", "--applier-seed", seed],
                                Some("changed"),
                            )?;
                            let changed = changed.unwrap();
                            assert_eq!(changed["admission"]["styles"]["Scoped symbol"], 1);
                            let initial = symbol(&initial);
                            let changed = symbol(&changed);
                            if seed == "scope-resolves-image-in-window" {
                                assert_eq!(initial.0, light_symbol.0, "{seed}");
                                assert_ne!(initial.0, dark_symbol.0, "{property}");
                                assert_eq!(initial.1, dark_symbol.1, "{seed}");
                                assert_eq!(changed, light_symbol, "{seed}");
                            } else {
                                assert_eq!(changed.1, dark_symbol.1, "{seed}");
                                assert_ne!(changed.1, light_symbol.1, "{property}");
                                assert_eq!(changed.0, light_symbol.0, "{seed}");
                                assert_eq!(initial, dark_symbol, "{seed}");
                            }
                            eprintln!("seed {seed} refused: {property}");
                        }
                    }
                    if retained == 8 && selection == "cover scroll" {
                        let (initial, refused) = launch(
                            &mut device,
                            &product,
                            "scene-admission-aborted.json",
                            &["--change-admission", "--applier-seed", "drops-refusal"],
                            Some("changed"),
                        )?;
                        let refused = refused.unwrap();
                        let diagnostic = &refused["admission"]["sceneRefusal"];
                        assert!(
                            diagnostic
                                .as_str()
                                .is_some_and(|s| s.contains("does not follow the held")),
                            "{refused}"
                        );
                        let mut prior = initial["admission"].clone();
                        prior["sceneRefusal"] = diagnostic.clone();
                        assert_eq!(refused["admission"], prior);
                        assert_eq!(
                            refused["sessions"][0]["revision"],
                            initial["sessions"][0]["revision"]
                        );
                        assert_eq!(refused["work"]["publications"], 0);
                        for key in [
                            "scopeReads",
                            "scopeRows",
                            "scopeVisits",
                            "scopePaints",
                            "readingOrder",
                            "allOrder",
                        ] {
                            assert_eq!(refused["work"][key], 0, "{refused}");
                        }
                        assert_eq!(refused["work"]["attempts"], 1, "{refused}");
                        eprintln!("aborted publication kept the presented title, landmark and colours: {diagnostic}");
                    }
                    let (_, seeded) = launch(
                        &mut device,
                        &product,
                        "scene-admission-work-seed.json",
                        &[
                            "--change-admission",
                            "--colour-only",
                            "--applier-seed",
                            "scope-visits-retained",
                        ],
                        Some("changed"),
                    )?;
                    let seeded = seeded.unwrap();
                    assert_eq!(
                        seeded["admission"]["styles"]["Default control"], 1,
                        "seed did not settle"
                    );
                    assert_eq!(seeded["work"]["publications"], 1);
                    assert!(
                        seeded["work"]["scopeReads"].as_u64().unwrap()
                            > seeded["work"]["scopeRows"].as_u64().unwrap()
                            && !check_work(&seeded, scroll)
                    );
                    eprintln!(
                        "retained={retained}: work {}, elapsed {} ms, excess-work seed {}",
                        colour_only["work"], colour_only["changeMilliseconds"], seeded["work"]
                    );
                }
                let cold = build::build_app_from(
                    options,
                    "scene-admission",
                    &fixture_source(&keep, retained, true, routes, scroll),
                )?;
                device.install(&cold)?;
                let (cold, _) = launch(&mut device, &cold, "scene-admission-cold.json", &[], None)?;
                assert_eq!(
                    cold["admission"], after["admission"],
                    "{selection}, development={development}, retained={retained}"
                );
            }
        }
    }
    appearance.restore()?;
    device.delete()?;
    Ok(())
}

#[test]
fn caltrain_reaches_uikit_build_admission() {
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let caltrain = root().join("apps/caltrain/app.contract");
    let (plan, _) = contract::compile_path_mapped(&caltrain).expect("Caltrain builds a plan");
    assert!(exact_apple_tool::selection::native(&plan, "Canvas"));
    let release = build::compile_app(options, "caltrain")
        .expect_err("standalone Caltrain needs a device carrier")
        .to_string();
    assert!(
        release.starts_with("iOS release cannot answer app-source calls from "),
        "{release}"
    );

    let source = source(&[]);
    fs::write(
        &source,
        "component App\n  view\n    canvas accent-color=\"#123456\" color-scheme=\"dark\"\n",
    )
    .unwrap();
    let refusal = build::build_app_from(options, "scene-admission", &source)
        .expect_err("the Canvas control still needs its UIKit presenter")
        .to_string();
    eprintln!("Caltrain: {release}\nCanvas: {refusal}");
    assert!(
        refusal.starts_with("UIKit cannot present Canvas without a surface on plan node "),
        "{refusal}"
    );
    assert_eq!(
        refusal.contains("accent_color"),
        AWAITED.contains(&"accent"),
        "{refusal}"
    );
    assert_eq!(
        refusal.contains("color_scheme"),
        AWAITED.contains(&"scheme"),
        "{refusal}"
    );
}
