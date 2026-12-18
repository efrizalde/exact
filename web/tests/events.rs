const _: &str = include_str!("../ratchets/studio.toml");
const _: &str = include_str!("../ratchets/counter.toml");
const _: &str = include_str!("../ratchets/products.toml");
const _: &str = include_str!("../ratchets/draft.toml");
const _: &str = include_str!("../ratchets/feed.toml");
const _: &str = include_str!("../ratchets/saves.toml");
const _: &str = include_str!("../ratchets/expr.toml");
const _: &str = include_str!("../ratchets/clock.toml");
const _: &str = include_str!("../ratchets/tabs.toml");
const _: &str = include_str!("../ratchets/events_listener.toml");
const _: &str = include_str!("../ratchets/events_input.toml");
const _: &str = include_str!("../ratchets/events_scroll.toml");
const _: &str = include_str!("../ratchets/events.toml");
#[allow(dead_code)]
#[path = "../src/control/emission.rs"]
mod control_emission;
#[allow(dead_code)]
#[path = "../src/events.rs"]
mod events;
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use events::{admit, disposition, Attachment, Carried, Disposition};
use exact_plan::EventKind as E;

#[test]
fn every_generated_event_has_one_disposition() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../plan/tables/format.json")).unwrap();
    let kinds = schema["enums"]["EventKind"].as_array().unwrap();
    for (wire, name) in kinds.iter().enumerate() {
        let kind = E::from_wire(wire as u8).unwrap();
        match disposition(kind) {
            Disposition::Lowered(row) => assert!(!row.dom.is_empty()),
            Disposition::Refused(reason) => assert!(
                reason.to_lowercase().contains(name.as_str().unwrap()),
                "{kind:?}: {reason}"
            ),
        }
    }
    assert_eq!(kinds.len(), 92);
    assert!(admit(E::Dragstart).is_err());
    assert!(admit(E::Dragend).is_err());
    assert!(admit(E::Dragover).is_err());
    assert!(admit(E::Keyboardgeometrychange).is_err());
}

#[test]
fn event_payloads_and_attachments_follow_the_runner() {
    assert_eq!(admit(E::Input).unwrap().carried, Carried::Text);
    for kind in ["checkbox", "range", "select", "file"] {
        let input = events::on_control(admit(E::Input).unwrap(), kind);
        let change = events::on_control(admit(E::Change).unwrap(), kind);
        assert_eq!(
            input.carried,
            match kind {
                "checkbox" => Carried::Checked,
                "file" => Carried::Files,
                "range" => Carried::Number,
                _ => Carried::Text,
            }
        );
        assert_eq!(
            events::arguments(input, 1, false),
            events::arguments(change, 1, false)
        );
    }
    let menu = admit(E::Contextmenu).unwrap();
    assert_eq!(menu.attachment, Attachment::Listener);
    assert_eq!(
        events::arguments(menu, 1, false).unwrap(),
        ["pointerPayload(e)"]
    );
    assert_eq!(admit(E::Key).unwrap().carried, Carried::Key);
    assert_eq!(admit(E::Scroll).unwrap().carried, Carried::Scroll);
    assert_eq!(admit(E::Scroll).unwrap().attachment, Attachment::Frame);
    assert_eq!(admit(E::Reachend).unwrap().attachment, Attachment::Edge);
    assert_eq!(admit(E::Navigate).unwrap().carried, Carried::Location);
    assert_eq!(
        admit(E::Navigate).unwrap().attachment,
        Attachment::Navigation
    );
    assert_eq!(admit(E::Submit).unwrap().attachment, Attachment::Form);
    let release = admit(E::Heightrelease).unwrap();
    assert_eq!(release.attachment, Attachment::HeightDrag);
    assert_eq!(
        events::arguments(release, 2, false).unwrap(),
        ["e.height", "e.velocity"]
    );
}

const TOGGLE_BUTTON: &str = r#"component App:
  state muted = false
  action toggle:
    muted = !muted
  view:
    button "Mute" press=toggle aria-pressed=muted
"#;

#[test]
fn plain_toggle_button_passes_web_admission() {
    let entry = root().join("apps/web-fixture/events/app.contract");
    let findings = exact_static_web::check_source(&entry, TOGGLE_BUTTON);
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn wheel_observer_publishes_without_commands_or_resources() {
    let html = published_html(
        r#"component App:
  state distance = 0
  action move(e: WheelEvent):
    distance = e.deltaY
  view:
    column wheel=move:
      text distance.toString()
"#,
    );
    assert!(!html.contains("browserCommands"));
}

#[test]
fn seeded_route_landing_hooks_refuse_missing_and_duplicate_anchors() {
    let landing = include_str!("../src/route-focus.js");
    let commit = include_str!("../src/route-commit.js");
    for (source, hook) in [
        (landing, "/*arrival.cover*/"),
        (landing, "/*arrival.pane*/"),
        (landing, "/*arrival.overlay*/"),
        (commit, "/*route.blur*/"),
    ] {
        assert!(events::replace_once(source, hook, "").is_ok());
        for seed in [String::new(), hook.repeat(2)] {
            assert!(events::replace_once(&source.replace(hook, &seed), hook, "").is_err());
        }
    }
}

#[test]
fn seeded_missing_or_duplicate_event_hook_is_refused() {
    assert!(events::replace_once("no seam", "hook", "attached").is_err());
    assert!(events::replace_once("hook hook", "hook", "attached").is_err());
    assert_eq!(
        events::replace_once("hook", "hook", "attached").unwrap(),
        "attached"
    );
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/events/app.contract")).unwrap();
    let runtime = include_str!("../src/resource.js");
    let anchor = "node.onclick=row.press||null;";
    assert!(events::wire(&plan, runtime, anchor).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        let seeded = events::replace_once(runtime, anchor, &replacement).unwrap();
        assert!(events::wire(&plan, &seeded, anchor).is_err());
    }
}

#[test]
fn editor_and_key_attachment_are_selected_together() {
    for (input, controlled) in [(false, None), (true, None), (true, Some(true))] {
        let hooks = control_emission::RowHooks {
            control_dispatch: controlled,
            ..Default::default()
        };
        let (helper, rows) =
            events::row_wire(&[E::Keyup], true, false, input, &hooks, "", false).unwrap();
        assert!(helper.contains("function attachEvent("));
        assert!(rows.contains("if(row.event)attachEvent(node,row);"));
        assert!(!rows.contains("input(node);"));
        assert!(!helper.contains("function input(node)"));
    }
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .into()
}

#[test]
fn browser_test_servers_use_matching_loopback_addresses() {
    let status = std::process::Command::new("bun")
        .arg("web/tests/support/loopback-check.mjs")
        .current_dir(root())
        .status()
        .expect("run the test loopback address check with Bun");
    assert!(status.success(), "fix the test loopback findings above");
}

fn build_source(source: &str) -> (tempfile::TempDir, exact_op::Envelope) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        include_str!("../../apps/web-fixture/events/app.json"),
    )
    .unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    // check_mechanism_costs measures the published bytes against their own limits.
    let result = exact_static_web::build_unmeasured(&exact_static_web::Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    (temp, result)
}

fn published_html(source: &str) -> String {
    let (site, result) = build_source(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::read_to_string(site.path().join("site/index.html")).unwrap()
}

const PAGE_BLESS: &str = "EXACT_BLESS=1 cargo test -p exact-static-web --test events events_unchanged_pages_keep_all_main_artifacts";
type PageHashes = std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>;
fn page_failures(expected: &PageHashes, actual: &PageHashes) -> Vec<String> {
    let mut failures = vec![];
    for app in expected
        .keys()
        .chain(actual.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let empty = std::collections::BTreeMap::new();
        let old = expected.get(app).unwrap_or(&empty);
        let new = actual.get(app).unwrap_or(&empty);
        for file in old
            .keys()
            .chain(new.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            if old.get(file) != new.get(file) {
                failures.push(format!("{app}/{file}: publication changed; regenerate on the merged tree: {PAGE_BLESS}"));
            }
        }
    }
    failures
}
fn publication_hashes(app: &str) -> PageHashes {
    publication_hashes_at(app, &root().join(app))
}
fn publication_hashes_at(app: &str, source: &std::path::Path) -> PageHashes {
    publication_hashes_after(app, source, |_| {})
}
fn publication_hashes_after(
    app: &str,
    source: &std::path::Path,
    edit: impl FnOnce(&std::path::Path),
) -> PageHashes {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: source.into(),
        out: out.clone(),
        development: std::env::var("EXACT_ROOT_DEVELOPMENT").as_deref() == Ok("1"),
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
    edit(&out);
    fn walk(
        base: &std::path::Path,
        dir: &std::path::Path,
        files: &mut std::collections::BTreeMap<String, String>,
    ) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(base).unwrap().to_str().unwrap().into(),
                    format!("{:x}", Sha256::digest(std::fs::read(path).unwrap())),
                );
            }
        }
    }
    let mut files = std::collections::BTreeMap::new();
    walk(&out, &out, &mut files);
    [(app.into(), files)].into()
}
#[test]
fn events_unchanged_pages_keep_all_main_artifacts() {
    let mut actual = PageHashes::new();
    for app in [
        "apps/hello",
        "apps/notes",
        "apps/studio",
        "apps/web-fixture",
    ]
    .into_iter()
    .map(String::from)
    .chain(
        [
            "products",
            "feed",
            "counter",
            "draft",
            "saves",
            "routes",
            "tabs",
            "clock",
            "expr",
            "nodes",
            "sources",
            "src3-items",
            "src3-constructors",
            "back-hint",
            "dynamic-controls",
            "finite-values",
            "state-inputs",
            "value-projections",
            // Dialog staging defers focus actions until acceptance (+74 raw, +27 Brotli).
            "dialog-command",
            "routed-items",
            "navigation-shell",
            "list-default",
            "static-blog",
        ]
        .map(|name| format!("apps/web-fixture/{name}")),
    ) {
        actual.extend(publication_hashes(&app));
    }
    assert!(
        actual.len() >= 14 && actual.values().map(|files| files.len()).sum::<usize>() >= 47,
        "publication input must retain at least 14 apps and 47 artifacts"
    );
    let path = root().join("web/tests/events-baseline");
    if std::env::var("EXACT_BLESS").as_deref() == Ok("1") {
        for (key, row) in &actual {
            recorded::write("events-baseline", key, &serde_json::to_value(row).unwrap());
        }
    }
    let expected: PageHashes =
        serde_json::from_value(serde_json::to_value(recorded::read(&path)).unwrap()).unwrap();
    let failures = page_failures(&expected, &actual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!(
        "PAGE_IDENTITY={} apps, {} artifacts",
        actual.len(),
        actual.values().map(|files| files.len()).sum::<usize>()
    );
}

#[test]
#[ignore = "records pinned main's complete publication matrix, then compares the merged tree"]
fn root_all_published_artifacts_keep_main_bytes() {
    let baseline: PageHashes = serde_json::from_value(recorded::json("events-baseline")).unwrap();
    let reading: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/app-census/web-now.json")).unwrap();
    let mut apps = baseline
        .into_keys()
        .collect::<std::collections::BTreeSet<_>>();
    for entry in reading["entries"].as_array().unwrap() {
        if entry["now"]["web"]["exit"] == 0 {
            apps.insert(entry["now"]["app"].as_str().unwrap().to_string());
        }
    }
    assert!(apps.len() >= 21, "retain every previously published app");
    let path =
        std::env::var("EXACT_ROOT_PUBLICATIONS").expect("name the pinned main publication matrix");
    let recording = std::env::var("EXACT_ROOT_RECORD").as_deref() == Ok("1");
    let pinned: PageHashes = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap(),
        Err(error) if recording && error.kind() == std::io::ErrorKind::NotFound => {
            PageHashes::new()
        }
        Err(error) => panic!("cannot read the pinned publication matrix: {error}"),
    };
    if recording {
        apps.extend(pinned.keys().cloned());
    } else {
        apps = pinned.keys().cloned().collect();
    }
    let actual: PageHashes = apps
        .iter()
        .flat_map(|app| publication_hashes(app))
        .collect();
    let expected = if recording { actual.clone() } else { pinned };
    assert!(
        actual.len() >= 25 && actual.values().map(|files| files.len()).sum::<usize>() >= 80,
        "retain at least 25 accepted apps and 80 published artifacts"
    );
    for file in [
        "index.html",
        "docs/index.html",
        "404.html",
        "assets/hero.svg",
        "assets/object.svg",
    ] {
        assert_eq!(
            actual["apps/web-fixture"][file], expected["apps/web-fixture"][file],
            "static fixture identity: {file}"
        );
    }
    let mut expected = expected;
    let current: PageHashes = serde_json::from_value(recorded::json("events-baseline")).unwrap();
    if std::env::var("EXACT_ROOT_DEVELOPMENT").as_deref() != Ok("1") {
        expected.insert(
            "apps/web-fixture".into(),
            current["apps/web-fixture"].clone(),
        );
    }
    let failures = page_failures(&expected, &actual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if recording {
        std::fs::write(&path, serde_json::to_vec(&actual).unwrap()).unwrap();
    }
    println!(
        "ROOT_PAGE_IDENTITY={} apps, {} artifacts, {} HTML pages",
        actual.len() - 1,
        actual
            .iter()
            .filter(|(app, _)| app.as_str() != "apps/web-fixture")
            .map(|(_, files)| files.len())
            .sum::<usize>(),
        actual
            .iter()
            .filter(|(app, _)| app.as_str() != "apps/web-fixture")
            .map(|(_, files)| files)
            .flat_map(|files| files.keys())
            .filter(|file| file.ends_with(".html"))
            .count()
    );
    println!("FIXTURE_STATIC_IDENTITY=5");
}
#[test]
fn seeded_page_baseline_names_changed_page_and_bless_command() {
    recorded_directory_checks();
    let expected = publication_hashes("apps/hello");
    let seed = tempfile::tempdir().unwrap();
    std::fs::copy(
        root().join("apps/hello/app.json"),
        seed.path().join("app.json"),
    )
    .unwrap();
    std::fs::write(
        seed.path().join("app.contract"),
        "component App\n  view\n    text \"Changed page\"\n",
    )
    .unwrap();
    let actual = publication_hashes_at("apps/hello", seed.path());
    let failures = page_failures(&expected, &actual);
    assert_eq!(failures.len(), 1);
    let changed = failures
        .iter()
        .find(|f| f.contains("apps/hello/index.html"))
        .unwrap();
    assert!(changed.contains(PAGE_BLESS), "{changed}");
}

#[test]
fn seeded_root_only_visibility_input_changes_the_navigation_shell_bytes() {
    let app = "apps/web-fixture/navigation-shell";
    let expected = publication_hashes(app);
    let actual = publication_hashes_after(app, &root().join(app), |out| {
        let path = out.join("index.html");
        let html = std::fs::read_to_string(&path).unwrap();
        let input = "kept('n7',k,[s0,nav,items]";
        let seeded = "kept('n7',k,[s0,(items[0][0]===routeTop()[0]),items]";
        assert_eq!(html.matches(input).count(), 1);
        std::fs::write(path, html.replacen(input, seeded, 1)).unwrap();
    });
    let failures = page_failures(&expected, &actual);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("navigation-shell/index.html: publication changed"));
}

#[test]
fn events_paging_fixture_publishes_its_list_edge() {
    let (_, result) = build_source(include_str!(
        "../../apps/web-fixture/events/paging.contract"
    ));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
}

#[path = "support/core_engine.rs"]
mod core_engine;
#[derive(Default)]
struct Held;
impl exact_data_seam::DataSource for Held {
    fn query(
        &mut self,
        _: &str,
        _: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, exact_data_seam::DataError> {
        Ok(exact_plan::Value::list(vec![]))
    }
}
fn runner_state(r: &core_engine::TestRunner<Held>) -> String {
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id("state")[0]).unwrap();
    node.props
        .str(exact_kernel_style::PropId::Text)
        .unwrap()
        .into()
}
fn cases() -> serde_json::Value {
    use core_engine::{ControlValue as C, KeyboardEvent as K, ScrollEvent, TestEvent as V};
    let source = include_str!("../../apps/web-fixture/events/app.contract");
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/events/app.contract")).unwrap();
    let mut actual: std::collections::BTreeSet<_> = plan
        .handlers
        .iter()
        .map(|h| format!("{:?}", h.event))
        .collect();
    actual.extend(
        contract::compile(include_str!("../../apps/web-fixture/reach/app.contract"))
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    actual.extend(
        contract::compile(include_str!(
            "../../apps/web-fixture/routes/navigate/app.contract"
        ))
        .unwrap()
        .handlers
        .iter()
        .map(|h| format!("{:?}", h.event)),
    );
    actual.extend(
        contract::compile(include_str!("root-submit.contract"))
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let hover = include_str!("caltrain-home/hover.contract");
    actual.extend(
        contract::compile(hover)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let (_hover_site, hover_result) = build_source(hover);
    assert_eq!(hover_result.exit_code, 0, "{:?}", hover_result.findings);
    let window = include_str!("fixtures/window-visibility.contract");
    let (_window_site, window_result) = build_source(window);
    assert_eq!(window_result.exit_code, 0, "{:?}", window_result.findings);
    actual.extend(
        contract::compile(window)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let dialogs = include_str!("fixtures/dialog-closure.contract");
    let (_dialog_site, result) = build_source(dialogs);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    actual.extend(
        contract::compile(dialogs)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let height = include_str!("fixtures/height-drag.contract");
    let (_height_site, result) = build_source(height);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    actual.extend(
        contract::compile(height)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let gestures = include_str!("../../apps/apple-gestures/app.contract");
    let (_gestures_site, gestures_result) = build_source(gestures);
    assert_eq!(
        gestures_result.exit_code, 0,
        "{:?}",
        gestures_result.findings
    );
    actual.extend(
        contract::compile(gestures)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let geometry = include_str!("fixtures/geometry.contract");
    let (_, result) = build_source(geometry);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    actual.extend(
        contract::compile(geometry)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let wheel = include_str!("fixtures/wheel.contract");
    let wheel_html = published_html(wheel);
    actual.extend(
        contract::compile(wheel)
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    for source in [
        include_str!("fixtures/gestures-extra.contract"),
        include_str!("fixtures/pointer-rows.contract"),
        include_str!("fixtures/selection-popover.contract"),
    ] {
        let (_, result) = build_source(source);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        actual.extend(
            contract::compile(source)
                .unwrap()
                .handlers
                .iter()
                .map(|h| format!("{:?}", h.event)),
        );
    }
    let media_events = include_str!("fixtures/media-events.contract");
    let media_temp = tempfile::tempdir().unwrap();
    let media_app = media_temp.path().join("app");
    std::fs::create_dir_all(media_app.join("modules/web")).unwrap();
    std::fs::write(
        media_app.join("app.json"),
        r#"{"name":"MediaEvents","app":{"id":"dev.exact.mediaevents","name":"MediaEvents"},"modules":["demo-view"]}"#,
    )
    .unwrap();
    std::fs::write(
        media_app.join("modules/web/index.js"),
        "export const abi = 1;\nexport const roster = { 'demo-view': {} };\nexport function create(tag, el, props, emit) { return { el }; }\nexport function setProps() {}\nexport function destroy() {}\n",
    )
    .unwrap();
    std::fs::write(media_app.join("app.contract"), media_events).unwrap();
    let media_result = exact_static_web::build(&exact_static_web::Build {
        app: media_app.clone(),
        out: media_temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(media_result.exit_code, 0, "{:?}", media_result.findings);
    actual.extend(
        contract::compile_path(&media_app.join("app.contract"))
            .unwrap()
            .handlers
            .iter()
            .map(|h| format!("{:?}", h.event)),
    );
    let expected: std::collections::BTreeSet<_> = (0..=u8::MAX)
        .filter_map(E::from_wire)
        .filter(|kind| matches!(disposition(*kind), Disposition::Lowered(_)))
        .map(|kind| format!("{kind:?}"))
        .collect();
    assert_eq!(
        actual, expected,
        "every lowered kind must reach the real emitter fixture"
    );
    let mut active_runner =
        core_engine::TestRunner::boot(plan.clone(), Held, Default::default(), "/").unwrap();
    let mut active_states = vec![runner_state(&active_runner)];
    for (id, event) in [
        ("press", V::Press),
        ("focus", V::Focus),
        ("blur", V::Blur),
        ("key", V::Key(K::chord("Enter"))),
        ("keyup", V::Keyup(K::chord("Escape"))),
        ("keycapture", V::Keycapture(K::chord("Tab"))),
        ("change", V::Change(C::Text("committed".into()))),
        (
            "focusin",
            V::Focusin {
                target: String::new(),
                related_target: None,
            },
        ),
        (
            "focusout",
            V::Focusout {
                target: String::new(),
                related_target: None,
            },
        ),
    ] {
        let k = active_runner.kernel();
        let view = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id;
        active_runner.dispatch(view, event).unwrap();
        active_states.push(runner_state(&active_runner));
    }
    let mut r = core_engine::TestRunner::boot(plan, Held, Default::default(), "/").unwrap();
    let mut states = vec![runner_state(&r)];
    for (id, event) in [
        ("press", V::Press),
        ("input", V::Input(C::Text("typed".into()))),
        ("focus", V::Focus),
        ("blur", V::Blur),
        ("key", V::Key(K::chord("Enter"))),
        ("keyup", V::Keyup(K::chord("Escape"))),
        ("keycapture", V::Keycapture(K::chord("Tab"))),
        ("change", V::Change(C::Text("committed".into()))),
        (
            "focusin",
            V::Focusin {
                target: String::new(),
                related_target: None,
            },
        ),
        (
            "focusout",
            V::Focusout {
                target: String::new(),
                related_target: None,
            },
        ),
        (
            "scroll",
            V::Scroll(ScrollEvent {
                left: 30.,
                top: 80.,
                width: 600.,
                height: 800.,
                client_width: 200.,
                client_height: 100.,
            }),
        ),
    ] {
        let k = r.kernel();
        let view = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id;
        r.dispatch(view, event).unwrap();
        states.push(runner_state(&r));
    }
    assert_eq!(states.len(), 12);
    let html = published_html(source);
    for from in ["if(pending)return;", "const p0=e.key;write(4,p0);"] {
        assert_eq!(html.matches(from).count(), 1, "seed hook {from}");
    }
    let mut active_source = events::replace_once(
        source,
        "  resource entries = rows() as shape Row[] else empty()\n",
        "",
    )
    .unwrap();
    active_source = events::replace_once(&active_source, "      scroll scroll=moved height=100 width=200 overflow-x=\"auto\" overflow-y=\"auto\" testId=\"scroll\":\n        box height=800 width=600\n", "").unwrap();
    active_source = events::replace_once(
        &active_source,
        "      text `${entries.length}` testId=\"rows\"\n",
        "",
    )
    .unwrap();
    serde_json::json!({
        "html": html, "states": states,
        "active_html": published_html(&active_source), "active_states": active_states,
        "wheel_html": wheel_html, "toggle_html": published_html(TOGGLE_BUTTON),
        "accepted_kinds": 12, "awaited_kinds": ["navigate", "submit"]
    })
}
#[test]
fn events_browser_cases() {
    let data = cases();
    if let Some(out) = std::env::var_os("EXACT_EVENTS_CASES") {
        std::fs::write(out, serde_json::to_vec(&data).unwrap()).unwrap();
    }
    println!("EVENTS_RUNNER={}", data["states"]);
}

#[test]
fn seeded_events_same_trace_refuses_wrong_value_and_extra_frame_work() {
    use std::io::Write;
    let data = cases();
    check_mechanism_costs(&data);
    let html = data["html"].as_str().unwrap();
    let seeds = [
        ("duplicate scroll frame", "if(pending)return;", ""),
        (
            "wrong key value",
            "const p0=e.key;write(4,p0);",
            "const p0=\"wrong\";write(4,p0);",
        ),
        (
            "beforeinput cancels typing",
            "n.onbeforeinput=()=>{n._ending=false;};",
            "n.onbeforeinput=()=>n._ending=false;",
        ),
    ];
    let mut pages = vec![html.to_string()];
    for (_, from, to) in seeds {
        pages.push(events::replace_once(html, from, to).unwrap());
    }
    pages.push(events::replace_once(html, "r.isConnected&&", "").unwrap());
    let mut child = std::process::Command::new("bun")
        .arg(root().join("web/tests/events-page.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&pages).unwrap().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let traces: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(traces.len(), 5);
    assert_eq!(traces[0]["states"], data["states"]);
    assert_eq!(
        traces[0]["retired"],
        *data["states"].as_array().unwrap().last().unwrap()
    );
    for (i, (name, _, _)) in seeds.iter().enumerate() {
        assert_ne!(
            traces[i + 1]["states"],
            data["states"],
            "{name} must fail the same comparison"
        );
        println!("events seed refused: {name}");
    }
    assert_eq!(traces[4]["states"], data["states"]);
    assert_ne!(
        traces[4]["retired"],
        *data["states"].as_array().unwrap().last().unwrap()
    );
    println!("events seed refused: detached mount delivers a queued frame");
}

fn bytes(value: &[u8]) -> (usize, usize) {
    use std::io::Write;
    let mut compressor = brotli::CompressorWriter::new(Vec::new(), 4096, 11, 22);
    compressor.write_all(value).unwrap();
    (value.len(), compressor.into_inner().len())
}
#[test]
fn events_mechanisms_stay_under_their_byte_rows() {
    check_mechanism_costs(&cases());
}
fn check_mechanism_costs(data: &serde_json::Value) {
    let html = data["html"].as_str().unwrap();
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/events/app.contract")).unwrap();
    let (controlled_helper, _) = events::row_wire(
        &events::kinds(&plan),
        false,
        false,
        false,
        &control_emission::RowHooks {
            control_dispatch: Some(true),
            retired_events: events::hover(&plan),
            ..Default::default()
        },
        "",
        false,
    )
    .unwrap();
    assert_eq!(html.matches(&controlled_helper).count(), 1);
    let limits: toml::Value = recorded::ratchets();
    for (name, kind, input) in [
        ("events_listener", E::Focus, false),
        ("events_input", E::Input, true),
        ("events_scroll", E::Scroll, false),
    ] {
        let mut single = plan.clone();
        single.handlers.retain(|h| h.event == kind);
        let helper = events::runtime(&single, input);
        let (raw, brotli) = bytes(helper.as_bytes());
        assert!(
            raw as i64 <= limits[name]["raw"].as_integer().unwrap(),
            "{name}.raw={raw}"
        );
        assert!(
            brotli as i64 <= limits[name]["brotli"].as_integer().unwrap(),
            "{name}.brotli={brotli}"
        );
        println!("EVENTS_BYTES {name}: raw={raw} brotli={brotli}");
    }
    let (raw, brotli) = bytes(html.as_bytes());
    assert!(
        raw as i64 <= limits["events"]["raw"].as_integer().unwrap(),
        "events.raw={raw}"
    );
    assert!(
        brotli as i64 <= limits["events"]["brotli"].as_integer().unwrap(),
        "events.brotli={brotli}"
    );
    println!("EVENTS_BYTES document: raw={raw} brotli={brotli}");
}

#[test]
fn events_recorded_app_census() {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../plan/tables/format.json")).unwrap();
    let kinds = schema["enums"]["EventKind"].as_array().unwrap();
    let mut before = 0;
    let mut after = 0;
    let elsewhere = 0;
    let mut apps = 0;
    for file in std::fs::read_dir(root().join("web/tests/fixtures/app-census")).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(record) =
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(&file).unwrap())
        else {
            continue;
        };
        let Some(audit) = record["audit"]["web"].as_object() else {
            continue;
        };
        apps += 1;
        let mut was = 0;
        let mut now = 0;
        for (key, row) in audit {
            let Some(kind) = key.strip_prefix("handler beyond press/input:") else {
                continue;
            };
            let wire = kinds
                .iter()
                .position(|s| s.as_str().unwrap() == kind.to_lowercase())
                .unwrap();
            let count = row["count"].as_u64().unwrap();
            was += count;
            match disposition(E::from_wire(wire as u8).unwrap()) {
                Disposition::Lowered(_) => {}
                Disposition::Refused(_) => now += count,
            }
        }
        before += was;
        after += now;
        println!("EVENTS_CENSUS {}: {was} -> {now}", record["app"]);
    }
    assert!(
        apps >= 4,
        "at least four records with web audits must remain accepted input"
    );
    assert!(before > after);
    println!(
        "EVENTS_CENSUS total: {apps} records, {before} -> {after} refused event-policy sites; {elsewhere} route-owned sites counted separately"
    );
}

#[test]
fn events_public_scroll_input_dispatches_the_plan_handler_once() {
    #[path = "support/core_engine.rs"]
    mod core_engine;
    use exact_engine_api::{Answered, Engine, Event, Question, ScrollMotion, Verdict};
    let mut engine =
        core_engine::from_path(&root().join("apps/web-fixture/events/app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let Answered::Node(Some(scroll)) = engine
        .sync(Question::Find {
            test_id: "scroll".into(),
        })
        .unwrap()
    else {
        panic!("scroll fixture must be accepted by the public engine")
    };
    let Answered::Node(Some(state)) = engine
        .sync(Question::Find {
            test_id: "state".into(),
        })
        .unwrap()
    else {
        panic!("state must be shown")
    };
    let Answered::Texts(before) = engine.sync(Question::Text { node: state }).unwrap() else {
        panic!("expected the event log")
    };
    assert_eq!(before.len(), 1);
    for motion in [ScrollMotion::By(80.), ScrollMotion::Offset(80.)] {
        assert_eq!(
            engine.post(Event::Scroll {
                node: scroll,
                motion,
                position: None
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            engine.sync(Question::Text { node: state }).unwrap(),
            Answered::Texts(vec![format!("{};0,80", before[0])])
        );
    }
}

#[path = "support/reach.rs"]
mod reach;

fn surface_count_holds(html: &str) -> bool {
    html.matches("r.sessionHost=").count() == 1
}
// Each development page of `apps` carries one session surface, and the page
// without it is refused. Answers the number of pages read.
fn development_surfaces<'a>(apps: impl IntoIterator<Item = &'a str>) -> usize {
    let mut pages = 0;
    for app in apps {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("site");
        let result = exact_static_web::build(&exact_static_web::Build {
            app: root().join(app),
            out: out.clone(),
            development: true,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
        for name in result.result["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["file"].as_str().unwrap())
            .filter(|n| n.ends_with(".html") && *n != "404.html")
        {
            let html = std::fs::read_to_string(out.join(name)).unwrap();
            assert!(surface_count_holds(&html), "{app}/{name}");
            let missing = html.replace("r.sessionHost=", "r.missingSurface=");
            assert!(!surface_count_holds(&missing), "missing surface seed");
            pages += 1;
        }
    }
    pages
}
// Every published app, hourly: each development build compresses every page.
#[test]
fn development_publications_carry_one_surface_and_release_carries_none() {
    let expected: PageHashes = serde_json::from_value(recorded::json("events-baseline")).unwrap();
    let pages = development_surfaces(expected.keys().map(String::as_str));
    assert!(pages >= 27, "accepted development page floor: {pages}");
    println!("DEVELOPMENT_SURFACES={pages}");
}
// The blocking representative: hello's static page and the counter's two live pages.
#[test]
fn development_surface_representatives_hold() {
    assert_eq!(
        development_surfaces(["apps/hello", "apps/web-fixture/counter"]),
        3
    );
}

#[test]
fn release_surface_seed_fails_the_publication_baseline() {
    use sha2::{Digest, Sha256};
    let expected = publication_hashes("apps/hello");
    let mut mutant = expected.clone();
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: root().join("apps/hello"),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let html = html.replace("</body>", "<script>r.sessionHost={}</script></body>");
    assert!(surface_count_holds(&html));
    mutant
        .get_mut("apps/hello")
        .unwrap()
        .insert("index.html".into(), format!("{:x}", Sha256::digest(html)));
    assert_eq!(page_failures(&expected, &mutant).len(), 1);
}

// Known ratchet files are named at their consuming checks; no shared key list needs editing.
fn recorded_directory_checks() {
    fn references(path: &std::path::Path, keys: &mut std::collections::BTreeSet<String>) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                references(&path, keys);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let source = std::fs::read_to_string(path).unwrap();
                for line in source.lines().filter(|l| l.contains("include_str!")) {
                    if let Some((_, rest)) = line.split_once("/ratchets/") {
                        if let Some((key, _)) = rest.split_once(".toml") {
                            keys.insert(key.into());
                        }
                    }
                }
            }
        }
    }
    let mut known = std::collections::BTreeSet::new();
    references(&root().join("web/src"), &mut known);
    references(&root().join("web/tests"), &mut known);
    let rows = recorded::ratchets();
    let actual = rows.as_table().unwrap();
    let failures = recorded::key_failures(
        known.iter().map(String::as_str),
        actual.keys().map(String::as_str),
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let mut missing = known.clone();
    let key = missing.pop_first().unwrap();
    let failures = recorded::key_failures(
        known.iter().map(String::as_str),
        missing.iter().map(String::as_str),
    );
    assert_eq!(failures.len(), 1);
    assert!(failures[0].contains(&format!("missing record for known key {key}")));
    let mut extra = known.clone();
    extra.insert("unknown-seeded-record".into());
    let failures = recorded::key_failures(
        known.iter().map(String::as_str),
        extra.iter().map(String::as_str),
    );
    assert_eq!(failures.len(), 1);
    assert!(failures[0].contains("record for unknown key unknown-seeded-record"));
    for n in [8, 64] {
        let start = std::time::Instant::now();
        let directory = tempfile::tempdir().unwrap();
        let keys: Vec<_> = (0..n).map(|i| format!("fixture/{i}")).collect();
        for key in &keys {
            recorded::write_at(directory.path(), key, &serde_json::json!({"raw":1}));
        }
        let (rows, reads) = recorded::read_counted(directory.path());
        let accepts = |rows: &std::collections::BTreeMap<String, serde_json::Value>, reads| {
            reads == n
                && recorded::key_failures(
                    keys.iter().map(String::as_str),
                    rows.keys().map(String::as_str),
                )
                .is_empty()
        };
        assert!(accepts(&rows, reads));
        let (repeated, extra_reads) = recorded::read_counted(directory.path());
        assert!(
            !accepts(&repeated, reads + extra_reads),
            "excess-read implementation seed"
        );
        let mut dropped = rows.clone();
        dropped.remove(&keys[0]);
        assert!(!accepts(&dropped, reads));
        let mut extra = rows.clone();
        extra.insert("unknown".into(), serde_json::Value::Null);
        assert!(!accepts(&extra, reads));
        let before: Vec<_> = keys.iter().map(|k| rows[k].clone()).collect();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1);
        for entry in std::fs::read_dir(directory.path()).unwrap() {
            std::fs::File::options()
                .write(true)
                .open(entry.unwrap().path())
                .unwrap()
                .set_times(std::fs::FileTimes::new().set_modified(old))
                .unwrap();
        }
        recorded::write_at(directory.path(), &keys[0], &serde_json::json!({"raw":2}));
        for key in &keys[1..] {
            recorded::write_at(directory.path(), key, &serde_json::json!({"raw":1}));
        }
        let (after, reads) = recorded::read_counted(directory.path());
        assert!(accepts(&after, reads));
        assert_eq!(after[&keys[0]]["raw"], 2);
        for i in 1..n {
            assert_eq!(after[&keys[i]], before[i]);
        }
        let changed = std::fs::read_dir(directory.path())
            .unwrap()
            .filter(|e| e.as_ref().unwrap().metadata().unwrap().modified().unwrap() != old)
            .count();
        assert_eq!(changed, 1, "record only the key that ran");
        println!(
            "RECORD_WORK keys={n} reads={reads} changed_writes=1 wall_us={}",
            start.elapsed().as_micros()
        );
    }
    let baseline = publication_hashes("apps/hello");
    let mut changed = baseline.clone();
    changed
        .get_mut("apps/hello")
        .unwrap()
        .insert("index.html".into(), "altered record".into());
    assert!(
        !page_failures(&changed, &baseline).is_empty(),
        "altered-record seed"
    );
}

#[test]
#[ignore = "compares the control-free publications with a current main control build"]
fn control_free_apps_keep_current_main_artifacts() {
    let path = std::env::var("EXACT_ROOT_PUBLICATIONS")
        .expect("set EXACT_ROOT_PUBLICATIONS to the current main control-build matrix");
    let baseline: PageHashes = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let mut expected = PageHashes::new();
    let mut actual = PageHashes::new();
    for (app, files) in baseline {
        let plan = contract::compile_path(&root().join(&app).join("app.contract")).unwrap();
        if plan.nodes.iter().any(|n| {
            n.node_type == exact_kernel_style::NodeType::Control as u8
                && n.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == exact_kernel_style::PropId::Type as u16
                        && exact_plan::bytecode::instructions(plan.code(b.expr)).any(|op| {
                            op.is_ok_and(|op| {
                                op.op == exact_plan::Opcode::Str
                                    && matches!(
                                        plan.str(exact_plan::StrId(op.args[0] as u32)),
                                        "checkbox" | "switch" | "range" | "select"
                                    )
                            })
                        })
                })
        }) {
            continue;
        }
        actual.extend(publication_hashes(&app));
        expected.insert(app, files);
    }
    assert!(
        expected.len() >= 20,
        "retain the control-free publication corpus"
    );
    let failures = page_failures(&expected, &actual);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    println!(
        "CONTROL_FREE_MAIN_IDENTITY={} apps, {} artifacts",
        actual.len(),
        actual.values().map(|files| files.len()).sum::<usize>()
    );
}

#[test]
fn explicit_browser_route_defaults_preserve_the_publication() {
    let source = r#"routes nav
  home "/"
    item "/items/:id"
component App
  action follow(url: string)
    nav = go(nav, url)
  action next
    nav = push(nav, "/items/b")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow
      column navigationKey=`${top(nav).id}` position="absolute" inset=0
        text top(nav).url
        button press=next
          text "Next"
"#;
    let declared = source
        .replace(
            "navigate=follow",
            r#"navigate=follow navigationHistory="back forward""#,
        )
        .replace("position=", r#"navigationSplit="none" position="#);
    let (default_site, default) = build_source(source);
    let (declared_site, explicit) = build_source(&declared);
    assert_eq!(default.exit_code, 0, "{:?}", default.findings);
    assert_eq!(explicit.exit_code, 0, "{:?}", explicit.findings);
    for path in ["site/index.html", "site/routes/1.html"] {
        let read = |site: &tempfile::TempDir| std::fs::read(site.path().join(path)).unwrap();
        assert_eq!(read(&default_site), read(&declared_site), "{path}");
    }
    let (_, result) = build_source(&declared.replace("back forward", "back"));
    assert_ne!(result.exit_code, 0);
}
