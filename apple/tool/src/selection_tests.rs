use super::*;

#[test]
fn uikit_live_roles_and_separator_are_admitted_and_timer_is_still_refused() {
    use exact_scene::{Authored, Host, Item, Kind, Node, Producer, Role, Tables};

    let revision = |role: Role| {
        let mut tables = Tables {
            roots: vec![1],
            items: vec![Item {
                node: Node {
                    node: 1,
                    generation: 1,
                    kind: Kind::Text as u32,
                    ..Node::default()
                },
                children: vec![],
            }],
            ..Tables::default()
        };
        tables
            .sides
            .roles
            .insert(1, (Authored::new(1, role as u32, 0, 0), String::new()));
        Producer::new(1, 1).unwrap().next(tables).unwrap().unwrap()
    };
    assert_eq!(
        revision(Role::Timer).presentable(Host::Uikit).unwrap_err(),
        "uikit does not present timer (node 1); see scene/tables/scene.json"
    );
    revision(Role::Separator).presentable(Host::Uikit).unwrap();
    revision(Role::Status).presentable(Host::Uikit).unwrap();
    revision(Role::Alert).presentable(Host::Uikit).unwrap();
}

#[test]
fn status_announcement_selection_reads_roles_in_the_plan() {
    let plan = |text| contract::compile(&format!("component App\n  view\n    {text}\n")).unwrap();
    let status = plan(r#"text "Loading item" role="status""#);
    let ordinary = plan(r#"text "Loading item: role=status" role="region""#);
    let alert = plan(r#"text "Try again" role="alert""#);
    assert!(status_announcements(&status));
    assert!(status_announcements(&alert));
    assert!(!status_announcements(&ordinary));
}

#[test]
fn field_submit_is_selected_only_for_an_authored_field_handler() {
    let field = r#"component App
  state value = ""
  action edit(text: string)
    value = text
  action submit
    value = ""
  view
    input value=value input=edit aria-label="Value"
"#;
    let bound = contract::compile(field).unwrap();
    let submitted = contract::compile(&format!("{} submit=submit\n", field.trim_end())).unwrap();
    let pad = format!("{} inputmode=\"numeric\"\n", field.trim_end());
    let pad_without_handler = contract::compile(&pad).unwrap();
    let pad_with_handler =
        contract::compile(&format!("{} submit=submit\n", pad.trim_end())).unwrap();
    let no_fields = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    assert!(field_submit(&submitted));
    assert!(field_submit(&pad_with_handler));
    assert!(!field_submit(&pad_without_handler));
    assert!(native_hints(&pad_without_handler));
    assert!(!field_submit(&bound));
    assert!(!field_submit(&no_fields));
    assert!(!field_policy(&bound));
    assert!(!native_hints(&bound));
}

#[test]
fn image_hit_selection_follows_control_ancestry() {
    let nested = contract::compile(include_str!(
        "../tests/scene_admission/image-button.contract"
    ))
    .unwrap();
    assert!(image_control_hit(&nested));

    let siblings =
        contract::compile_path(&crate::root().join("apps/apple-images/app.contract")).unwrap();
    assert!(native(&siblings, "Image") && native(&siblings, "Button"));
    assert!(!image_control_hit(&siblings));
}

#[test]
fn hello_links_core_and_notes_links_only_its_admitted_capabilities() {
    for (app, expected) in [("hello", vec![]), ("notes", vec!["requests", "router"])] {
        let plan =
            contract::compile_path_mapped(&crate::root().join(format!("apps/{app}/app.contract")))
                .unwrap()
                .0;
        let (_, source) = swift(&plan.encode()).unwrap();
        let calls: Vec<_> = NAMES
            .iter()
            .filter(|name| source.contains(&format!("exact_links_{name}(links)")))
            .copied()
            .collect();
        assert_eq!(calls, expected, "{app}");
    }
}

#[test]
fn uikit_settings_link_follows_only_persisted_slots() {
    for (marker, required) in [(" persist", true), ("", false)] {
        let plan = contract::compile(&format!(
            "component App\n  state size = 12{marker}\n  view\n    text `Size ${{size}}`\n"
        ))
        .unwrap();
        let (header, source) = swift(&plan.encode()).unwrap();
        assert_eq!(source.contains("exact_links_settings(links)"), required);
        assert_eq!(header.contains("exact_links_settings("), required);
    }
}

fn list_plan(command: &str) -> Vec<u8> {
    let source = format!(
        r#"component App
  state count = 0
  action go
    count = count + 1
{command}  view
    column
      button "Go" press=go testId="go"
      list id="feed" virtualized=true width=180 height=80 estimated-item-height=20
        for i in range(81) key=i
          text `${{i}}` height=20 testId=`row-${{i}}`
"#
    );
    contract::compile(&source).unwrap().encode()
}

fn list_calls(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("exact_links_"))
        .filter_map(|line| line.strip_suffix("(links)"))
        .filter(|name| matches!(*name, "lists" | "list_seek"))
        .collect()
}

fn check_list_calls(registry: &(String, String), expected: &[&str]) {
    assert_eq!(list_calls(&registry.1), expected);
    for name in ["lists", "list_seek"] {
        assert_eq!(
            registry
                .0
                .contains(&format!("void exact_links_{name}(void *);")),
            expected.contains(&name),
            "header declaration for {name}"
        );
    }
}

const ROW_SEEK: &str = "    scrollIntoView(\"feed\", 80)\n";

#[test]
fn list_seek_registry_emits_only_the_window_for_an_ordinary_list() {
    let plan = list_plan("");
    check_list_calls(&swift(&plan).unwrap(), &["lists"]);
}

#[test]
fn list_seek_registry_emits_the_window_before_the_seek() {
    check_list_calls(
        &swift(&list_plan(ROW_SEEK)).unwrap(),
        &["lists", "list_seek"],
    );
}

#[test]
fn list_seek_registry_emits_neither_row_for_hello() {
    let plan = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    check_list_calls(&swift(&plan.encode()).unwrap(), &[]);
}

#[test]
#[should_panic(expected = "left: [\"lists\", \"list_seek\"]")]
fn list_seek_registry_seed_adds_seek_to_an_ordinary_list() {
    let registry = emit(&["lists", "list_seek"], false).unwrap();
    check_list_calls(&registry, &["lists"]);
}

#[test]
#[should_panic(expected = "left: [\"lists\"]")]
fn list_seek_registry_seed_adds_a_list_to_hello() {
    let registry = emit(&["lists"], false).unwrap();
    check_list_calls(&registry, &[]);
}

#[test]
#[should_panic(expected = "left: [\"list_seek\", \"lists\"]")]
fn list_seek_registry_seed_reverses_the_rows() {
    let registry = emit(&["list_seek", "lists"], false).unwrap();
    check_list_calls(&registry, &["lists", "list_seek"]);
}

#[test]
fn list_seek_registry_refuses_a_replacement_that_adds_a_seek() {
    use exact_apple_images::captured;
    use exact_apple_session as session;
    use exact_engine_api::{Acknowledgement, Answered, Engine, Event, Metrics, Question, Verdict};
    use session::links::{exact_links_create, list_seek, lists};

    fn seek_last_row<E: Engine>(engine: &mut E) {
        let find = |engine: &mut E, name: &str| {
            engine
                .sync(Question::Find {
                    test_id: name.into(),
                })
                .unwrap()
        };
        let first = engine.take_revision().unwrap().unwrap().header;
        assert_eq!(
            engine.acknowledge(Acknowledgement::new(
                first.session,
                first.revision,
                first.generation
            )),
            Verdict::Accepted
        );
        assert!(matches!(find(engine, "row-80"), Answered::Node(None)));
        let Answered::Node(Some(node)) = find(engine, "go") else {
            panic!("find the seek button");
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert!(matches!(find(engine, "row-80"), Answered::Node(Some(_))));
        assert!(engine.take_revision().unwrap().is_some());
    }

    unsafe extern "C" fn measure(_: *const u8, _: usize, size: f32, _: f32, out: *mut Metrics) {
        *out = Metrics {
            width: size,
            height: size,
            baseline: size * 0.8,
        };
    }

    let original = list_plan("");
    let replacement = list_plan(ROW_SEEK);
    check_list_calls(&swift(&original).unwrap(), &["lists"]);
    type Row = unsafe extern "C" fn(*mut std::ffi::c_void);
    let load = |plan: &[u8], rows: &[Row], seek: bool| unsafe {
        let links = exact_links_create();
        for select in rows {
            select(links);
        }
        let raw = session::create::<true>(
            (plan.as_ptr(), plan.len()),
            1,
            390.,
            700.,
            17.,
            Some(measure),
            links,
        );
        let mut len = 0;
        let error = session::exact_session_error(raw, &mut len);
        let error = std::str::from_utf8(std::slice::from_raw_parts(error, len))
            .unwrap()
            .to_owned();
        let saw_revision = if seek {
            seek_last_row((&mut *raw.cast::<session::Session>()).engine().unwrap());
            true
        } else {
            let revision = session::exact_session_take(raw);
            session::exact_revision_release(revision);
            !revision.is_null()
        };
        session::exact_session_free(raw);
        (error, saw_revision)
    };
    let window: &[Row] = &[lists::select];
    let replaced_seek: &[Row] = &[list_seek::select, lists::select];
    for rows in [window, replaced_seek] {
        assert_eq!(load(&original, rows, false), (String::new(), true));
        assert_eq!(
            load(&replacement, rows, false),
            (
                "missing links: seek; supply these capability links".into(),
                false
            )
        );
    }
    assert_eq!(
        load(&replacement, &[lists::select, list_seek::select], true),
        (String::new(), true)
    );
    unsafe {
        let links = captured::exact_links_create();
        lists::select(links);
        captured::exact_links_list_seek(links);
        let raw = captured::both::plain_scroll(
            replacement.as_ptr(),
            replacement.len(),
            2,
            390.,
            700.,
            17.,
            Some(measure),
            links,
        );
        type Captured = session::captured_session::Session<captured::both::E>;
        seek_last_row((&mut *raw.cast::<Captured>()).engine().unwrap());
        captured::both::exact_session_free(raw);
    }
}

/// Runs a Cargo build and returns the static archive Cargo reports for `package`'s library.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn built_archive(build: &mut std::process::Command, package: &str) -> std::path::PathBuf {
    let output = build
        .arg("--message-format=json-render-diagnostics")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{build:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let library = package.replace('-', "_");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact"
                && message["target"]["name"]
                    .as_str()
                    .is_some_and(|name| name.replace('-', "_") == library)
        })
        .flat_map(|message| message["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|file| file.as_str().map(std::path::PathBuf::from))
        .find(|file| file.extension().is_some_and(|extension| extension == "a"))
        .unwrap_or_else(|| panic!("Cargo reported no static archive for {package}"))
}

/// The package's release archive, built by the device recipe through its wrapper snapshot.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn device_archive(
    root: &std::path::Path,
    target: &std::path::Path,
    package: &str,
) -> std::path::PathBuf {
    let target_dir = target.to_str().unwrap();
    let mut args: Vec<String> = [
        "build",
        "--locked",
        "-p",
        package,
        "--lib",
        "--release",
        "--config",
        "toolchain/device/release.toml",
        "--target-dir",
        target_dir,
    ]
    .map(String::from)
    .into();
    let snapshots = target.join("device-link-inputs");
    let mut cargo = crate::build::device_cargo(root, &snapshots, &mut args).unwrap();
    cargo
        .current_dir(root)
        .env("CARGO_INCREMENTAL", "0")
        .args(args);
    built_archive(&mut cargo, package)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn link_probe_work_dir(target: &std::path::Path, name: &str) -> std::path::PathBuf {
    let stamp = std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap()
        .as_nanos();
    let work = target.join(format!("{name}-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(target).unwrap();
    std::fs::create_dir(&work).unwrap();
    work
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "builds and links the release session archive with the Linux linker"]
fn list_seek_registry_archive_keeps_seek_code_outside_the_window_row() {
    use std::{fs, process::Command};

    fn run(command: &mut Command) -> String {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    let root = crate::root();
    let target = root.join("target");
    let archive = device_archive(&root, &target, "exact-apple-session");
    let work = link_probe_work_dir(&target, "apple-seek-rows");
    let source = work.join("rows.c");
    let binary = work.join("rows");
    let mut results = Vec::new();
    for (selected, rows) in [(false, &["lists"][..]), (true, &["lists", "list_seek"][..])] {
        let (header, _) = emit(rows, false).unwrap();
        let seek = if selected {
            "exact_links_list_seek(links);"
        } else {
            ""
        };
        fs::write(
            &source,
            format!("{header}\nint main(void) {{\n    void *links = exact_links_create();\n    exact_links_lists(links);\n    {seek}\n    return links == 0;\n}}\n"),
        )
        .unwrap();
        run(Command::new("cc")
            .arg(&source)
            .arg(&archive)
            .args(["-Wl,--gc-sections", "-ldl", "-lpthread", "-lm", "-o"])
            .arg(&binary));
        run(&mut Command::new(&binary));
        let symbols = run(Command::new("nm")
            .args(["--defined-only", "--demangle=rust"])
            .arg(&binary));
        assert!(symbols
            .lines()
            .any(|line| line.ends_with(" T exact_links_lists")));
        let seek_symbols: Vec<_> = symbols
            .lines()
            .filter(|line| {
                [
                    "::drive_seek",
                    "::apply_into_views",
                    "::continue_document_commit",
                    "IntoView>::queue_command",
                ]
                .iter()
                .any(|symbol| line.contains(symbol))
            })
            .map(str::to_owned)
            .collect();
        results.push(seek_symbols);
    }
    fs::remove_dir_all(&work).unwrap();
    assert!(
        results[0].is_empty(),
        "window row retained {:?}",
        results[0]
    );
    assert!(results[1]
        .iter()
        .any(|symbol| symbol.ends_with("IntoView>::queue_command")));
}
#[cfg(target_os = "macos")]
const DRIVER_SYMBOLS: [(&str, &str); 5] = [
    ("fulfill_reported", "16fulfill_reported"),
    ("drive_seek", "10drive_seek"),
    ("apply_into_views", "16apply_into_views"),
    ("LiveUndo::restore", "8LiveUndo7restore"),
    ("collection_feedback_turn", "24collection_feedback_turn"),
];

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds the Canvas input archive with its drawing configuration"]
fn canvas_input_archive_omits_the_captured_constructors() {
    use std::process::Command;

    let root = crate::root();
    let target = root.join("target");
    let archive = built_archive(
        Command::new("cargo")
            .current_dir(&root)
            .env("CARGO_INCREMENTAL", "0")
            .env(
                "RUSTFLAGS",
                "--cfg exact_native --cfg exact_canvas_draw --cfg exact_apple_canvas",
            )
            .args([
                "build",
                "--locked",
                "-p",
                "exact-apple-inputs",
                "--lib",
                "--features",
                "exact-apple-session/canvas-draw",
                "--target-dir",
            ])
            .arg(&target),
        "exact-apple-inputs",
    );
    let nm = Command::new("xcrun")
        .args(["nm", "--no-llvm-bc", "-gUj"])
        .arg(&archive)
        .output()
        .unwrap();
    assert!(
        nm.status.success(),
        "{}",
        String::from_utf8_lossy(&nm.stderr)
    );
    let symbols = String::from_utf8(nm.stdout).unwrap();
    assert!(symbols
        .lines()
        .any(|symbol| symbol == "_exact_links_create"));
    let constructors: Vec<_> = symbols
        .lines()
        .filter(|symbol| symbol.starts_with("_exact_clock_shown_create"))
        .collect();
    assert!(
        constructors.is_empty(),
        "drawing archive exports {constructors:?}"
    );
}

#[cfg(target_os = "macos")]
fn text_section(map: &str) -> (u64, u64) {
    map.lines()
        .find_map(|line| {
            let row = line.strip_suffix("\t__TEXT\t__text")?;
            let (address, size) = row.split_once('\t').expect("section address and size");
            Some((map_hex(address), map_hex(size)))
        })
        .expect("__TEXT,__text link-map section")
}

#[cfg(target_os = "macos")]
fn map_hex(value: &str) -> u64 {
    u64::from_str_radix(value.strip_prefix("0x").expect("link-map hex prefix"), 16)
        .expect("hexadecimal link-map field")
}

#[cfg(target_os = "macos")]
fn live_symbols(map: &str) -> impl Iterator<Item = (u64, &str, u64)> {
    let (_, symbols) = map
        .split_once("# Symbols:\n# Address\tSize    \tFile  Name\n")
        .expect("live link-map symbols");
    symbols
        .lines()
        .take_while(|line| *line != "# Dead Stripped Symbols:")
        .filter(|line| line.starts_with("0x"))
        .map(|line| {
            let (address, row) = line.split_once('\t').expect("symbol address");
            let (size, name) = row.split_once('\t').expect("symbol size");
            let (_, name) = name.split_once("] ").expect("symbol object");
            (map_hex(address), name, map_hex(size))
        })
}

#[cfg(target_os = "macos")]
fn keeper_bytes(map: &str, prefix: &str) -> u64 {
    let name = format!("_{prefix}_keep_turns");
    live_symbols(map)
        .filter(|(_, symbol, _)| *symbol == name)
        .map(|(_, _, size)| size)
        .sum()
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Default)]
struct DriverBytes {
    total: [u64; 5],
    view_retention: u64,
}

#[cfg(target_os = "macos")]
fn driver_symbol_bytes(map: &str) -> DriverBytes {
    let mut bytes = DriverBytes::default();
    let (start, size) = text_section(map);
    let text = start..start + size;
    for (address, name, size) in live_symbols(map) {
        if text.contains(&address) && name.contains("12exact_runner") {
            for (index, (_, encoded)) in DRIVER_SYMBOLS.iter().enumerate() {
                if name.contains(encoded) {
                    bytes.total[index] += size;
                    // Ordinary commits and seeks both retain live view IDs.
                    // LTO can name their shared retain functions after the seek closure.
                    if index == 2 && name.starts_with("__RINv") && name.contains("6retainNC") {
                        bytes.view_retention += size;
                    }
                }
            }
        }
    }
    bytes
}

#[cfg(target_os = "macos")]
#[test]
fn driver_symbol_bytes_count_live_text_closures() {
    let map = concat!(
        "# Sections:\n# Address\tSize    \tSegment\tSection\n",
        "0x1000\t0x4000\t__TEXT\t__text\n",
        "0x5000\t0x1000\t__TEXT\t__const\n",
        "# Symbols:\n# Address\tSize    \tFile  Name\n",
        "0x1000\t0x2FC0\t[  2] __RNvM_12exact_runner16apply_into_views\n",
        "0x3FC0\t0x01C0\t[  2] __RNCNvM_12exact_runner16apply_into_viewss0_0\n",
        "0x4180\t0x0010\t[  2] __RNvM_12other_runner16apply_into_views\n",
        "0x4190\t0x0200\t[  2] __RINvM_12exact_runner6retainNCNvM16apply_into_viewss1_0\n",
        "0x5000\t0x0040\t[  2] __RNvM_12exact_runner16apply_into_views\n",
        "# Dead Stripped Symbols:\n",
        "0x0000\t0x0080\t[  2] __RNvM_12exact_runner16apply_into_views\n",
    );
    let bytes = driver_symbol_bytes(map);
    assert_eq!(bytes.total, [0, 0, 13_184, 0, 0]);
    assert_eq!(bytes.view_retention, 512);
    assert_eq!(
        check_driver_selection(bytes, false, false, false),
        ["apply_into_views: 12672 B"]
    );
    assert!(check_driver_selection(
        DriverBytes {
            total: [0, 0, bytes.view_retention, 0, 0],
            ..bytes
        },
        false,
        false,
        false,
    )
    .is_empty());
}

#[cfg(target_os = "macos")]
fn check_driver_selection(bytes: DriverBytes, reply: bool, seek: bool, lists: bool) -> Vec<String> {
    // Ordinary document commits also restore their live-time records on refusal.
    let [reply_bytes, seek_bytes, settlement_bytes, _, feedback_bytes] = bytes.total;
    [
        (0, Some(reply), reply_bytes),
        (1, Some(seek), seek_bytes),
        (2, None, settlement_bytes - bytes.view_retention),
        (4, Some(lists), feedback_bytes),
    ]
    .into_iter()
    .filter_map(|(i, present, bytes)| {
        let wrong = present.map_or(!seek && bytes != 0, |present| present != (bytes != 0));
        wrong.then(|| format!("{}: {bytes} B", DRIVER_SYMBOLS[i].0))
    })
    .collect()
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "links optimized Apple session archives with the release linker"]
fn hello_session_archives_omit_unselected_reply_and_seek() {
    use std::{fs, process::Command};

    fn run(command: &mut Command) {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{command:?}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let root = crate::root();
    let target = root.join("target");
    let work = link_probe_work_dir(&target, "apple-constructor-links");
    let hello = contract::compile_path(&root.join("apps/hello/app.contract"))
        .unwrap()
        .encode();
    let reply_plan = contract::compile(
        "source read() -> number:\n  url \"https://example.test/value\"\ncomponent App:\n  resource answer = read() as shape number else empty()\n  view:\n    text `${answer}`\n",
    )
    .unwrap()
    .encode();
    let window = list_plan("");
    let seek_plan = list_plan(ROW_SEEK);
    let mut failures = Vec::new();
    for (name, package, prefix) in [
        ("fixed", "exact-apple-session", "exact_session"),
        ("fixed-transport", "exact-apple-transport", "exact_session"),
        ("captured", "exact-apple-inputs", "exact_clock_shown"),
        ("shown", "exact-apple-shown", "exact_clock_shown"),
    ] {
        let archive = device_archive(&root, &target, package);
        for (product, bytes, reply, seek) in [
            ("hello", &hello, false, false),
            ("reply", &reply_plan, true, false),
            ("window", &window, false, false),
            ("seek", &seek_plan, false, true),
        ] {
            if (name == "fixed-transport") != reply && matches!(name, "fixed" | "fixed-transport") {
                continue;
            }
            let stem = format!("{name}-{product}");
            let plan = work.join(format!("{stem}.plan"));
            let source = work.join(format!("{stem}.c"));
            let binary = work.join(&stem);
            let map = work.join(format!("{stem}.map"));
            fs::write(&plan, bytes).unwrap();
            let rows = required_rows(&required_links(bytes).unwrap());
            let (header, _) = emit(&rows, false).unwrap();
            let calls: String = rows
                .iter()
                .map(|name| format!("exact_links_{name}(links);\n"))
                .collect();
            fs::write(
                &source,
                format!("{header}\nstatic void select_links(void *links) {{\n{calls}}}\n{PROBE}"),
            )
            .unwrap();
            let constructor = if prefix == "exact_clock_shown" && rows.contains(&"lists") {
                "create_inputs"
            } else {
                "create"
            };
            let link = || {
                let mut command = Command::new("xcrun");
                command
                    .arg("clang")
                    .arg(&source)
                    .args([
                        format!("-DCREATE={prefix}_{constructor}"),
                        format!("-DTAKE={prefix}_take"),
                        format!("-DERROR={prefix}_error"),
                        format!("-DFREE={prefix}_free"),
                        format!("-Wl,-dead_strip,-map,{}", map.display()),
                    ])
                    .arg(&archive)
                    .args(["-liconv", "-o"])
                    .arg(&binary);
                command
            };
            run(&mut link());
            run(Command::new(&binary).arg(&plan));
            if let Some((replacement, missing)) = match product {
                "hello" => Some((&reply_plan, "requests")),
                "window" => Some((&seek_plan, "seek")),
                _ => None,
            } {
                fs::write(&plan, replacement).unwrap();
                let refusal = Command::new(&binary).arg(&plan).output().unwrap();
                let message = String::from_utf8_lossy(&refusal.stderr);
                let expected = format!("missing links: {missing}; supply these capability links");
                if refusal.status.code() != Some(1) || message != expected {
                    failures.push(format!(
                        "{stem} replacement: expected {expected}, got {message}"
                    ));
                }
            }
            let release_map = fs::read(&map).unwrap();
            let release_map = String::from_utf8_lossy(&release_map);
            let sizes = driver_symbol_bytes(&release_map);
            let keeper = keeper_bytes(&release_map, prefix);
            println!("{stem} keep_turns: {keeper} B");
            if keeper != 0 {
                failures.push(format!("{stem} keep_turns: expected 0 B, found {keeper} B"));
            }
            if product == "hello" || name == "fixed-transport" {
                run(&mut link().arg(format!("-DKEEP={prefix}_keep_turns")));
                let seeded = fs::read(&map).unwrap();
                let seeded = keeper_bytes(&String::from_utf8_lossy(&seeded), prefix);
                println!("{stem} keep_turns seed: {seeded} B");
                if seeded == 0 {
                    failures.push(format!("{stem} seed failed to link keep_turns"));
                }
            }
            for ((symbol, _), bytes) in DRIVER_SYMBOLS.iter().zip(sizes.total) {
                println!("{stem} {symbol}: {bytes} B");
            }
            let lists = rows.contains(&"lists");
            failures.extend(
                check_driver_selection(sizes, reply, seek, lists)
                    .into_iter()
                    .map(|s| format!("{stem} {s}")),
            );
            if reply || lists {
                let refusal = check_driver_selection(sizes, false, false, false).join(", ");
                for (selected, entry) in [(reply, 0), (seek, 1), (lists, 4)] {
                    let entry = DRIVER_SYMBOLS[entry].0;
                    if selected && !refusal.contains(entry) {
                        failures.push(format!("{stem} seed accepted without {entry}"));
                    }
                }
                println!("{stem} seed refused the extra entries: {refusal}");
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "builds and links optimized Canvas product wrappers on macOS"]
fn canvas_product_needs_registry_rows_for_list_window_and_seek() {
    use std::{fs, process::Command};

    let root = crate::root();
    let target = root.join("target");
    let work = link_probe_work_dir(&target, "apple-canvas-links");
    fs::write(work.join("Scene.h"), exact_scene::NATIVE_C_HEADER).unwrap();
    println!("Canvas link maps: {}", work.display());
    let fixture = root.join("apple/tool/tests/canvas");
    let app = fixture.join("resident");
    let options = crate::build::Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let triple = format!("{}-apple-darwin", std::env::consts::ARCH);
    let mut failures = Vec::new();
    for (configuration, source) in [
        ("clockless", app.join("app.contract")),
        ("seek-clock", fixture.join("retired-wake.contract")),
    ] {
        let out = work.join(configuration);
        let plan = contract::compile_path(&source).unwrap();
        let archive = built_archive(
            &mut options
                .canvas_archive_build(
                    &app,
                    &out,
                    &target.join("canvas-seek-archive").join(configuration),
                    &plan,
                    &triple,
                )
                .unwrap(),
            "exact-canvas-product",
        );
        let nm = Command::new("xcrun")
            .args(["nm", "--no-llvm-bc", "-gUj"])
            .arg(&archive)
            .output()
            .unwrap();
        assert!(
            nm.status.success(),
            "{configuration}: nm failed: {}",
            String::from_utf8_lossy(&nm.stderr)
        );
        let symbols = String::from_utf8(nm.stdout).unwrap();
        let deadline_exports = symbols
            .lines()
            .filter(|symbol| *symbol == "_exact_canvas_deadline")
            .count();
        let expected = usize::from(configuration == "seek-clock");
        println!("{configuration}: _exact_canvas_deadline exports={deadline_exports}");
        if deadline_exports != expected {
            failures.push(format!(
                "{configuration}: expected {expected} _exact_canvas_deadline exports, found {deadline_exports}"
            ));
        }
        for (name, rows) in [
            ("no-rows", &[][..]),
            ("lists", &["lists"][..]),
            ("lists-and-seek", &["lists", "list_seek"][..]),
        ] {
            let (header, _) = emit(rows, false).unwrap();
            let calls: String = rows
                .iter()
                .map(|name| format!("    exact_links_{name}(links);\n"))
                .collect();
            let source = out.join(format!("{name}.c"));
            let map = out.join(format!("{name}.map"));
            fs::write(
                &source,
                format!("{header}\n{CANVAS_PROBE}\n{calls}{CANVAS_CALL}"),
            )
            .unwrap();
            let output = Command::new("xcrun")
                .arg("clang")
                .arg("-I")
                .arg(root.join("apple/include"))
                .arg("-I")
                .arg(&work)
                .arg(&source)
                .arg(format!("-Wl,-dead_strip,-map,{}", map.display()))
                .arg(&archive)
                .args(["-liconv", "-o"])
                .arg(out.join(name))
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{configuration}/{name}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let map = fs::read(map).unwrap();
            let map = String::from_utf8_lossy(&map);
            for root in ["_exact_host_canvas_session", "_exact_links_create"] {
                assert!(
                    live_symbols(&map).any(|(_, symbol, size)| symbol == root && size != 0),
                    "{configuration}/{name}: missing live root {root}"
                );
            }
            for row in ["lists", "list_seek"] {
                let name = format!("_exact_links_{row}");
                assert_eq!(
                    live_symbols(&map).any(|(_, symbol, _)| symbol == name),
                    rows.contains(&row)
                );
            }
            let [reply, seek, into_views, undo, feedback] = driver_symbol_bytes(&map).total;
            let (windows, window_bytes) = live_symbols(&map)
                .filter(|(_, name, _)| name.contains("realize_window"))
                .fold((0, 0), |(count, bytes), (_, _, size)| {
                    (count + 1, bytes + size)
                });
            let (_, text) = text_section(&map);
            println!("{configuration}/{name}: fulfill_reported={reply} B, drive_seek={seek} B, apply_into_views={into_views} B, LiveUndo::restore={undo} B, collection_feedback_turn={feedback} B, realize_window={windows} symbols/{window_bytes} B, __TEXT,__text={text} B");
            if (seek != 0) != rows.contains(&"list_seek") {
                failures.push(format!("{configuration}/{name}: drive_seek: {seek} B"));
            }
            if (feedback != 0) != rows.contains(&"lists") {
                failures.push(format!(
                    "{configuration}/{name}: collection_feedback_turn: {feedback} B"
                ));
            }
            if (windows != 0) != rows.contains(&"lists") {
                failures.push(format!("{configuration}/{name}: realize_window: {windows} live symbols ({window_bytes} B)"));
            }
            if rows.is_empty() && reply != 0 {
                failures.push(format!(
                    "{configuration}/{name}: fulfill_reported: {reply} B"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[cfg(target_os = "macos")]
const CANVAS_PROBE: &str = r#"
#include "Canvas.h"

static void measure_text(const ExactSceneMeasureRun *runs, size_t run_count,
                         const ExactSceneMeasureParagraph *paragraph,
                         const uint8_t *bytes, size_t length, float width, ExactSceneMetrics *out) {}
static void wake(size_t context) {}
int main(void) {
    static const uint8_t plan[] = {0};
    void *links = exact_links_create();
"#;

#[cfg(target_os = "macos")]
const CANVAS_CALL: &str = r#"
    return exact_host_canvas_session(plan, sizeof(plan), 1, 390, 700, 17,
                                     measure_text, links, 1, 0, wake, wake) == NULL;
}
"#;

#[cfg(target_os = "macos")]
const PROBE: &str = r#"
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

struct metrics { float width, height, baseline; };
typedef void (*measure)(const uint8_t *, size_t, float, float, struct metrics *);
extern void *CREATE(const uint8_t *, size_t, uint64_t, float, float, float, measure, void *);
extern void *TAKE(void *);
extern const uint8_t *ERROR(void *, size_t *);
extern void FREE(void *);
extern void exact_revision_release(void *);
#ifdef KEEP
extern void KEEP(void *);
#endif

static void measure_text(const uint8_t *text, size_t len, float size, float width, struct metrics *out) {
    *out = (struct metrics){size, size, size * 0.8};
}

int main(int argc, char **argv) {
    assert(argc == 2);
    FILE *plan = fopen(argv[1], "rb");
    assert(plan && fseek(plan, 0, SEEK_END) == 0);
    long size = ftell(plan);
    assert(size > 0 && fseek(plan, 0, SEEK_SET) == 0);
    uint8_t *bytes = malloc((size_t)size);
    assert(bytes && fread(bytes, 1, (size_t)size, plan) == (size_t)size);
    fclose(plan);
    void *links = exact_links_create();
    select_links(links);
    void *session = CREATE(bytes, (size_t)size, 1, 390, 700, 17, measure_text, links);
#ifdef KEEP
    KEEP(session);
#endif
    free(bytes);
    size_t len = 0;
    const uint8_t *error = ERROR(session, &len);
    if (len) {
        fwrite(error, 1, len, stderr);
        FREE(session);
        return 1;
    }
    void *revision = TAKE(session);
    assert(revision);
    exact_revision_release(revision);
    FREE(session);
}
"#;

#[test]
fn unknown_admission_name_refuses_generation() {
    assert!(emit(&["unrecognised"], false).is_err());
}

#[test]
fn all_links_seed_is_refused_by_hello_selection() {
    let plan = contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract"))
        .unwrap()
        .0;
    let (_, expected) = swift(&plan.encode()).unwrap();
    let (_, seeded) = emit(NAMES, false).unwrap();
    assert_ne!(
        seeded, expected,
        "linking every capability must fail the same generated-source comparison"
    );
}

#[test]
fn route_free_presenter_omits_navigation_source() {
    let plan = contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract"))
        .unwrap()
        .0;
    let (_, source) = swift(&plan.encode()).unwrap();
    assert!(
        source.contains("func presentEntries() throws {}"),
        "route-free presenter still compiles navigation"
    );
}

#[test]
fn tab_roots_select_the_native_catalogue_without_property_hints() {
    let plan = contract::compile(include_str!("../tests/navigation/tab_roots.contract")).unwrap();
    assert!(swift_registry(&plan.encode()).unwrap().1);
    let check = |select: fn(&exact_plan::Plan) -> bool| {
        select(&plan)
            .then_some(())
            .ok_or("two tab roots need the native catalogue")
    };
    check(native_hints).unwrap();
    assert_eq!(
        check(authored_native_hints),
        Err("two tab roots need the native catalogue")
    );
    for app in ["hello", "notes"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert_eq!(native_hints(&plan), authored_native_hints(&plan), "{app}");
    }
}

#[test]
fn route_free_viewport_selects_its_adapter_without_navigation_chrome() {
    let plan = contract::compile(include_str!(
        "../tests/navigation/route_free_viewport.contract"
    ))
    .unwrap();
    assert!(viewport(&plan));
    assert!(!swift_registry(&plan.encode()).unwrap().1);
    let check = |selected| match selected {
        false => Ok(()),
        true => Err("a route-free viewport selected navigation chrome"),
    };
    check(navigation_chrome(&plan)).unwrap();
    assert_eq!(
        check(viewport(&plan)),
        Err("a route-free viewport selected navigation chrome")
    );
}

#[test]
fn unused_appearance_is_absent_from_hello_and_reached_by_notes() {
    for (app, wanted) in [("hello", false), ("notes", true)] {
        let plan =
            contract::compile_path_mapped(&crate::root().join(format!("apps/{app}/app.contract")))
                .unwrap()
                .0;
        assert_eq!(appearance(&plan), wanted, "{app}");
    }
    let z_stacked = contract::compile(
        "component App\n  view\n    box position=\"relative\" width=300 height=200\n      box position=\"absolute\" inset=0 width=300 height=200\n        text \"Back\"\n      column position=\"relative\" z-index=2 width=300 height=200\n        text \"Front\"\n",
    )
    .unwrap();
    assert!(appearance(&z_stacked));
    let static_only = contract::compile(
        "component App\n  view\n    box position=\"static\" width=300 height=200\n      text \"Plain\"\n",
    )
    .unwrap();
    assert!(!appearance(&static_only));
}

#[test]
fn navigation_and_ancestor_paint_are_selected_from_plan_records() {
    let marker =
        contract::compile("component App\n  view\n    text \"exact_links_router(\"\n").unwrap();
    assert!(!swift_registry(&marker.encode()).unwrap().1);
    let notes = contract::compile_path(&crate::root().join("apps/notes/app.contract")).unwrap();
    assert!(swift_registry(&notes.encode()).unwrap().1);
    assert!(appearance(&notes));
    assert!(
        !emits_paint(&notes),
        "foreground colour alone selects no ancestor paint"
    );
    let painted =
        contract::compile(include_str!("../tests/navigation/painted_toggle.contract")).unwrap();
    assert!(swift_registry(&painted.encode()).unwrap().1);
    assert!(emits_paint(&painted));
}

#[test]
fn device_box_paint_follows_the_plan_and_refuses_a_general_appearance_selection() {
    let apps = [
        ("hello", false),
        ("notes", false),
        ("apple-images", false),
        ("apple-list", false),
        ("apple-navigation", true),
    ];
    let plans: Vec<_> = apps
        .iter()
        .map(|(app, _)| {
            contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract"))).unwrap()
        })
        .collect();
    let mismatches = |selected: fn(&exact_plan::Plan) -> bool| {
        apps.iter()
            .zip(&plans)
            .filter_map(|(&(app, wanted), plan)| (selected(plan) != wanted).then_some(app))
            .collect::<Vec<_>>()
    };
    assert_eq!(mismatches(emits_paint), Vec::<&str>::new());
    assert_eq!(mismatches(appearance), ["notes", "apple-images"]);
}

#[test]
fn hello_reaches_no_heading_adapter() {
    let plan = contract::compile_path_mapped(&crate::root().join("apps/hello/app.contract"))
        .unwrap()
        .0;
    assert!(!heading(&plan));
}

#[test]
fn native_sources_follow_the_control_kinds_the_plan_reaches() {
    for (body, button, field) in [
        ("text \"Hello\"", false, false),
        ("button\n      text \"Action\"", true, false),
        ("input value=\"Value\" aria-label=\"Value\"", false, true),
    ] {
        let plan = contract::compile(&format!("component Test\n  view\n    {body}\n")).unwrap();
        assert_eq!(
            (native(&plan, "Button"), native(&plan, "Field")),
            (button, field)
        );
    }
}

#[test]
fn scroll_maintenance_follows_the_scroll_kind_admission() {
    for (body, wanted) in [
        ("text \"Hello\"", false),
        ("scroll height=80\n      text \"Overflow\"", true),
    ] {
        let plan = contract::compile(&format!("component Test\n  view\n    {body}\n")).unwrap();
        assert_eq!(native(&plan, "Scroll"), wanted);
    }
}

#[test]
fn text_styles_link_for_authored_text_styles_and_headings() {
    for (app, expected) in [("hello", false), ("notes", true)] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert_eq!(text_styles(&plan), expected, "{app}");
    }
    for (body, expected) in [
        ("text \"Hello\"", false),
        ("h1 \"Title\"", false),
        ("h1 \"Title\" font-weight=600", true),
        ("text \"Medium\" font-weight=500", true),
        ("text \"Centered\" text-align=\"center\"", true),
        ("view direction=\"rtl\"\n      text \"Reading\"", true),
    ] {
        let plan = contract::compile(&format!("component App\n  view\n    {body}\n")).unwrap();
        assert_eq!(text_styles(&plan), expected, "{body}");
        assert!(style_refusals(&plan).is_empty(), "{body}");
    }
}
#[test]
fn unsupported_styles_are_all_refused_by_name() {
    let plan = contract::compile(
        "component App\n  view\n    text \"Label\" font-family=\"monospace\" overflow-wrap=\"anywhere\" opacity=0.5\n",
    )
    .unwrap();
    let refused = style_refusals(&plan);
    assert!(!refused.iter().any(|r| r.1 == "font_family"));
    assert!(refused.iter().any(|r| r.1 == "overflow_wrap"));
    assert!(!refused.iter().any(|r| r.1 == "opacity"));
    assert!(appearance_effects(&plan));
}

#[test]
fn a_heading_class_selects_styled_measurement() {
    let plan = contract::compile(
        "style Title\n  font-weight=600\ncomponent App\n  view\n    h1 \"Title\" class=Title\n",
    )
    .unwrap();
    assert!(text_styles(&plan));
}

#[test]
fn an_accessibility_role_or_state_selects_its_presenter_and_hello_and_notes_select_none() {
    let app = |name: &str| {
        contract::compile_path_mapped(&crate::root().join(format!("apps/{name}/app.contract")))
            .unwrap()
            .0
    };
    assert!(!accessibility(&app("hello")) && !accessibility(&app("notes")));
    assert!(accessibility(&app("product-tabs")));
    let (_, registry) = swift(&app("product-tabs").encode()).unwrap();
    assert!(
        registry.contains("exact_links_accessibility_walk(links)"),
        "{registry}"
    );
    let view = |body: &str| {
        let source = format!("component C\n  state on = false\n  view\n    column\n{body}");
        contract::compile(&source).unwrap()
    };
    // Seeds: a core role and a relation it does not carry are no use; a role in a condition and
    // a state each are.
    assert!(!accessibility(&view(
        "      button aria-label=\"Go\"\n        text \"Go\"\n"
    )));
    assert!(!accessibility(&view(
        "      button aria-controls=\"x\" aria-label=\"Go\"\n        text \"Go\"\n"
    )));
    for body in [
        "      row role=(on ? \"tablist\" : \"list\")\n",
        "      button aria-selected=on aria-label=\"Go\"\n        text \"Go\"\n",
        "      button role=\"switch\" aria-label=\"Enabled\"\n        text \"Enabled\"\n",
        "      progress aria-label=\"Busy\"\n",
    ] {
        let plan = view(body);
        assert!(accessibility(&plan), "{body}");
        assert!(!switch_control(&plan, false, false), "{body}");
    }
}

#[test]
fn line_height_selects_optional_typography_without_changing_notes_or_hello() {
    for app in ["hello", "notes"] {
        let plan = contract::compile_path(&crate::root().join(format!("apps/{app}/app.contract")))
            .unwrap();
        assert!(!typography(&plan), "{app}");
    }
    for height in ["1.5", "\"40px\"", "\"normal\""] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"Ag\" line-height={height}\n"
        ))
        .unwrap();
        assert!(typography(&plan));
        assert!(style_refusals(&plan).is_empty());
    }
}

#[test]
fn protocol_links_preserve_the_walking_publisher() {
    let accepts = |source: &str| source.contains("exact_links_accessibility_walk(links)");
    for selected in [
        vec!["requests"],
        vec!["transport"],
        vec!["requests", "transport"],
    ] {
        let (_, source) = emit(&selected, true).unwrap();
        assert!(
            accepts(&source),
            "protocol links select a different scene publisher: {source}"
        );
    }
    let (_, seed) = emit(&["router"], true).unwrap();
    assert!(
        !accepts(&seed),
        "the presenter-link seed must be refused by the same publisher check"
    );
}

#[test]
fn native_metadata_and_appearance_follow_plan_records() {
    let prose = contract::compile(
        "component App:\n  view:\n    text \"Head, region, accent-color, color-scheme and Canvas\"\n",
    )
    .unwrap();
    assert!(!native(&prose, "Head"));
    assert!(!landmarks(&prose));
    assert!(!colour_scopes(&prose));
    assert!(kind_refusals(&prose, false).is_empty());

    let fixture = contract::compile(include_str!("../tests/scene_admission/app.contract")).unwrap();
    assert!(native(&fixture, "Head"));
    assert!(landmarks(&fixture));
    assert!(colour_scopes(&fixture));
    assert!(kind_refusals(&fixture, false).is_empty());
}

#[test]
fn canvas_colour_admission_names_the_node_and_attribute() {
    let source = |colour: &str| {
        contract::compile(&format!(
            "component App\n  state shade = \"display-p3\"\n  view\n    canvas surface=rectangle(2) color-space={colour}\n"
        ))
        .unwrap()
    };
    let fixture_root = std::path::Path::new("unused-canvas-roster");
    for (colour, refused) in [("\"display-p3\"", "display-p3"), ("shade", "computed")] {
        let plan = source(colour);
        let result = canvas(&plan, fixture_root).unwrap_err().to_string();
        assert!(
            result.contains("Canvas plan node 0")
                && result.contains("color-space")
                && result.contains(refused),
            "{result}"
        );
    }
    let srgb = canvas(&source("\"srgb\""), fixture_root)
        .unwrap_err()
        .to_string();
    assert!(
        !srgb.contains("color-space"),
        "valid sRGB must reach roster selection: {srgb}"
    );
}

#[test]
fn a_non_image_product_refuses_the_live_image_constructor() {
    let symbols = "0000000100000040 T _exact_images_clock_shown_create_styled_inputs\n";
    assert_eq!(
        image_roots(symbols).unwrap(),
        ["exact_images_clock_shown_create"]
    );
}

#[test]
fn ordinary_bound_editors_use_the_existing_text_entry_without_a_policy_slot() {
    let required = |app| {
        let path = crate::root().join(format!("apps/{app}/app.contract"));
        field_policy(&contract::compile_path(&path).unwrap())
    };
    for app in [
        "hello",
        "apple-images",
        "apple-navigation",
        "apple-list",
        "notes",
    ] {
        assert!(!required(app), "{app} installed a field policy");
    }
    assert!(required("apple-fields"));
    let password = contract::compile(
        "component App\n  state saved = \"\"\n  action save(value: string)\n    saved = value\n  view\n    input type=\"password\" value=saved input=save aria-label=\"Password\"\n",
    )
    .unwrap();
    assert!(field_policy(&password));
}

#[test]
fn test_identifier_selection_reads_the_compiled_property() {
    for (attributes, expected) in [("", false), (" testId=\"a\"", true)] {
        let source = format!("component App\n  view\n    text \"testId\"{attributes}\n");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(test_identifiers(&plan), expected);
    }
}

#[test]
fn accessibility_hidden_follows_the_hidden_state_binding() {
    for (body, selected) in [
        ("    text \"Hidden\" aria-hidden=true\n", false),
        ("    text \"aria-hidden\" testId=\"hidden\"\n", false),
        ("    scroll height=100 testId=\"scroll\"\n      text \"Visible\"\n", false),
        ("    row aria-hidden=concealed\n      text \"Leaf\"\n", true),
        (
            "    scroll height=100\n      row aria-hidden=concealed\n        text \"Leaf\"\n",
            true,
        ),
        (
            "    scroll height=100 role=\"group\" testId=\"group\"\n      row aria-hidden=concealed\n        text \"Leaf\" aria-hidden=false\n",
            true,
        ),
    ] {
        let source = format!("component App\n  state concealed = true\n  view\n{body}");
        let plan = contract::compile(&source).unwrap();
        assert_eq!(accessibility_hidden(&plan), selected, "{body}");
    }
}

#[test]
fn accessibility_hidden_follows_each_region_parent() {
    for (form, region) in [
        ("if", "if present"),
        ("for", "for index in range(2) key=index"),
    ] {
        let source = format!(
            "component App\n  state concealed = true\n  state present = true\n  view\n    row aria-hidden=concealed\n      {region}\n        text \"Leaf\"\n"
        );
        let mut plan = contract::compile(&source).expect("compile one region form");
        assert_eq!(plan.regions.len(), 1, "{form}");
        assert!(
            accessibility_hidden(&plan),
            "{form} needs hidden projection"
        );

        // Drop the region's parent edge without changing either authored node.
        assert!(plan.regions[0].parent.take().is_some(), "{form}");
        assert!(
            !accessibility_hidden(&plan),
            "{form} accepted the missing parent seed"
        );
    }
}

#[test]
fn a_self_hidden_prompt_field_needs_no_descendant_projection() {
    let plan = contract::compile(include_str!(
        "../tests/accessibility/self-hidden-prompt.contract"
    ))
    .expect("compile the self-hidden prompt");
    assert!(alerts(&plan));
    assert!(native(&plan, "Field"));
    assert!(!accessibility_hidden(&plan));
}

#[test]
fn prompt_adoption_is_selected_only_for_fields_inside_alerts() {
    check_prompt_fields(prompt_fields);
}

#[test]
#[should_panic(expected = "prompt adoption selection")]
fn a_field_beside_an_alert_cannot_select_prompt_adoption() {
    check_prompt_fields(|plan| alerts(plan) && native(plan, "Field"));
}

fn check_prompt_fields(select: impl Fn(&exact_plan::Plan) -> bool) {
    let check = |source, selected| {
        let plan = contract::compile(source).unwrap();
        assert!(alerts(&plan) && native(&plan, "Field"));
        assert_eq!(select(&plan), selected, "prompt adoption selection");
    };
    check(
        include_str!("../tests/accessibility/self-hidden-prompt.contract"),
        true,
    );
    check(
        include_str!("../tests/accessibility/field-beside-alert.contract"),
        false,
    );
    check(
        r#"component App
  state shown = true
  action save
    shown = false
  view
    dialog id="notice" role="alertdialog"
      text "Enter a value."
      if shown
        input aria-label="Prompt"
      button "Save" press=save command="close" commandfor="notice"
      button "Cancel" command="close" commandfor="notice"
"#,
        true,
    );
}

#[path = "image_hit_selection_tests.rs"]
mod image_hit;
#[path = "registry_selection_tests.rs"]
mod registry;
#[path = "suspension_selection_tests.rs"]
mod suspension;
#[path = "tier2_selection_tests.rs"]
mod tier2;

#[test]
fn status_bar_declarations_select_native_rows_without_a_router() {
    let selects = |attr| {
        let plan = contract::compile(&format!(
            "component App\n  state night = true\n  view\n    column {attr}\n"
        ))
        .unwrap();
        assert!(!navigation_chrome(&plan));
        native_hints(&plan)
            && exact_core_plan::native_tables::selection_for_native(&plan, false) != 0
    };
    assert!(!selects(""));
    assert!(!selects("status-bar-animation=\"fade\""));
    assert!(selects("status-bar-style=\"auto\""));
    assert!(selects(
        "status-bar-style=(night ? \"light-content\" : \"dark-content\")"
    ));
    assert!(selects("system-bars-hidden=false"));
    assert!(selects("system-bars-hidden=night"));
}
