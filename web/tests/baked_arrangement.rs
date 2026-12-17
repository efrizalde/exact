use exact_static_web::{build, Build};
use std::{fs, path::Path};

const MODES: [(&str, bool); 2] = [("release", false), ("development", true)];

fn arrangement_fixture(app: &Path) {
    let duo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/duo-lab");
    fs::create_dir_all(app.join("assets/icons")).unwrap();
    fs::create_dir_all(app.join("rust/src")).unwrap();
    for file in [
        "app.json",
        "app.forma",
        "arrangement.contract",
        "arrangement-view.contract",
        "assets/icons/keyboard.svg",
        "assets/icons/next.svg",
        "assets/icons/split.svg",
        "rust/src/lib.rs",
    ] {
        fs::copy(duo.join(file), app.join(file)).unwrap();
    }
    let mut manifest: toml::Table = fs::read_to_string(duo.join("rust/Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    for (_, dependency) in manifest["dependencies"].as_table_mut().unwrap().iter_mut() {
        let dependency = dependency.as_table_mut().unwrap();
        let path = duo
            .join("rust")
            .join(dependency["path"].as_str().unwrap())
            .canonicalize()
            .unwrap();
        dependency.insert("path".into(), path.to_str().unwrap().into());
    }
    fs::write(app.join("rust/Cargo.toml"), manifest.to_string()).unwrap();
    fs::write(
        app.join("app.contract"),
        include_str!("fixtures/baked-arrangement.contract"),
    )
    .unwrap();
}

fn with_web_hatch(app: &Path, projected: &str) -> String {
    let manifest_path = app.join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["hatches"]["web-menu"] = serde_json::json!(["web"]);
    fs::write(manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    substitute(
        projected,
        "column id=`${key}-layout`",
        "column hatch=\"web-menu\" id=`${key}-layout`",
    )
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn baked_arrangement_omits_dead_menus() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    arrangement_fixture(&app);
    let component = app.join("arrangement-view.contract");
    let authored = fs::read_to_string(&component).unwrap();
    let projected = web_arrangement(&authored);
    let browser_output = std::env::var_os("EXACT_ARRANGEMENT_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| temp.path().to_owned());
    for (mode, development) in MODES {
        fs::write(&component, &authored).unwrap();
        let untouched = temp.path().join(format!("authored-{mode}"));
        let result = publish(&app, &untouched, development);
        assert!(
            arrangement_refusals(&result).is_empty(),
            "{mode}: {:?}",
            result.findings
        );
        if result.exit_code != 0 {
            assert!(!untouched.exists());
            assert!(
                result.findings.iter().flat_map(exact_op::every).all(|d| {
                    [
                        "property dataset ",
                        "property hatch ",
                        "resource NativeProps ",
                    ]
                    .iter()
                    .any(|prefix| d.message.starts_with(prefix))
                }),
                "{mode}: {:?}",
                result.findings
            );
        }

        fs::write(&component, with_web_hatch(&app, &projected)).unwrap();
        let out = browser_output.join(mode);
        let result = publish(&app, &out, development);
        assert_eq!(result.exit_code, 0, "{mode}: {:?}", result.findings);
        assert_eq!(
            result.receipt.input["app_data_wasm_sha256"]
                .as_str()
                .map(str::len),
            Some(64)
        );
        let html = fs::read_to_string(out.join("arrangement/2/index.html")).unwrap();
        for visit in ["arrangement-1-screen", "arrangement-2-screen"] {
            assert!(html.contains(visit), "{mode}: missing {visit}");
        }
        assert!(fs::read_to_string(out.join("index.html"))
            .unwrap()
            .contains(">#app-data-guard-false<"));
        for file in result.result["files"].as_array().unwrap() {
            let file = file["file"].as_str().unwrap();
            if file.ends_with(".html") || file.ends_with(".js") || file.ends_with(".json") {
                let body = fs::read_to_string(out.join(file)).unwrap();
                for token in [
                    "popovertarget",
                    "position-area",
                    "-layout-button",
                    "-options-button",
                    "Split Horizontal",
                    "Content Scroll View",
                    "Safe Area Adjustment",
                ] {
                    assert!(!body.contains(token), "{mode}/{file}: found {token}");
                }
            }
        }
    }
}

#[test]
#[ignore = "requires the optional exact-web-bake executable"]
fn baked_arrangement_reports_live_menu_refusals() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    arrangement_fixture(&app);
    let component = app.join("arrangement-view.contract");
    let authored = fs::read_to_string(&component).unwrap();
    let projected = web_arrangement(&authored);
    fs::write(&component, &projected).unwrap();
    let rust = app.join("rust/src/lib.rs");
    let source = fs::read_to_string(&rust).unwrap();
    let enabled = substitute(
        &source,
        "Value::record(vec![Value::Bool(false)])",
        "Value::record(vec![Value::Bool(true)])",
    );
    fs::write(rust, enabled).unwrap();
    let expected = live_menu_refusals(&projected);
    for (mode, development) in MODES {
        let refused = temp.path().join(format!("enabled-{mode}"));
        let actual = refused_menu_rows(&app, &refused, development);
        assert_eq!(actual, expected, "{mode}");
    }

    fs::write(&component, format!("\n{projected}")).unwrap();
    let shifted = refused_menu_rows(&app, &temp.path().join("shifted"), false);
    assert_ne!(shifted, expected);
    assert_eq!(
        shifted,
        expected
            .into_iter()
            .map(|(message, file, start, end)| (message, file, start + 1, end + 1))
            .collect::<Vec<_>>()
    );

    fs::write(component, with_web_hatch(&app, &projected)).unwrap();
    for (mode, development) in MODES {
        let refused = temp.path().join(format!("hatch-{mode}"));
        let result = publish(&app, &refused, development);
        assert_ne!(result.exit_code, 0);
        assert!(!refused.exists());
        assert!(
            result.findings.iter().flat_map(exact_op::every).any(|d| {
                d.id == "web.static-required" && d.message.starts_with("Hatch \"web-menu\"")
            }),
            "{mode}: {:?}",
            result.findings
        );
    }
}

fn publish(app: &Path, out: &Path, development: bool) -> exact_op::Envelope {
    build(&Build {
        app: app.into(),
        out: out.into(),
        development,
        fragment: None,
    })
}

type Refusal = (String, String, usize, usize);

fn refused_menu_rows(app: &Path, out: &Path, development: bool) -> Vec<Refusal> {
    let result = publish(app, out, development);
    assert_ne!(result.exit_code, 0);
    assert!(!out.exists());
    let mut actual = result
        .findings
        .iter()
        .flat_map(exact_op::every)
        .map(|finding| {
            assert_eq!(finding.id, "web.static-required");
            let range = finding.range.as_ref().unwrap();
            (
                finding.message.clone(),
                range.file.clone(),
                range.start,
                range.end,
            )
        })
        .collect::<Vec<_>>();
    actual.sort_unstable();
    actual
}

fn live_menu_refusals(source: &str) -> Vec<Refusal> {
    // Diagnostics identify the attribute name on the trigger, choice or submenu.
    let spans: Vec<_> = source
        .match_indices("popovertarget=")
        .map(|(start, _)| (start, start + "popovertarget".len()))
        .collect();
    let [layout, options, choice, submenu] = spans[..] else {
        panic!("expected four menu target attributes");
    };
    let file = "app/arrangement-view.contract";
    let references: &[(&str, &[u32], (usize, usize))] = &[
        ("layout", &[17], layout),
        ("options", &[19], options),
        ("layout", &[24, 26, 28, 30], choice),
        (
            "options",
            &[46, 48, 50, 53, 55, 57, 60, 62, 64, 66, 69, 71, 73],
            choice,
        ),
        ("content-scroll", &[33], submenu),
        ("title-display", &[36], submenu),
        ("bar-minimization", &[39], submenu),
        ("safe-area", &[42], submenu),
    ];
    let mut expected = Vec::new();
    for visit in [1, 2] {
        for &(target, sites, (start, end)) in references {
            for site in sites {
                let message = format!("id reference \"arrangement-{visit}-{target}\" from site Some({site}) matches target sites []; give exactly one target in the same row or one unconditional target");
                expected.push((message, file.to_owned(), start, end));
            }
        }
    }
    expected.sort_unstable();
    expected
}

const MENU_REFERENCE: &str = "id references need finite targets or one matching keyed-row id; replace the unbounded target with literal alternatives";
const MENU_AREA: &str = "resource style 176 projection";
const MENU_AREA_COLD: &str = "style position_area projection";

fn arrangement_refusals(result: &exact_op::Envelope) -> Vec<&exact_diag::Diagnostic> {
    result
        .findings
        .iter()
        .flat_map(exact_op::every)
        .filter(|d| {
            matches!(
                d.message.as_str(),
                MENU_REFERENCE | MENU_AREA | MENU_AREA_COLD
            ) || d.message.starts_with("id reference \"arrangement-")
        })
        .collect()
}

fn substitute(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
    source.replacen(anchor, replacement, 1)
}

// The unmodified component is checked above. For DOM publication omit the
// unrelated hatch and native dataset properties from its ordinary pane shell.
fn web_arrangement(source: &str) -> String {
    let source = substitute(source,
        " data-title-display=settings.titleDisplay data-bar-minimization=settings.barMinimization data-safe-area-adjustment=settings.safeAreaAdjustment data-content-scroll=settings.contentScroll", "");
    let source = substitute(
        &source,
        " hatch=\"arranged-panes\" data-pane-layout=(native ? settings.layout : \"css\")",
        "",
    );
    substitute(&source, " hatch=\"arrangement-pane\"", "")
}
