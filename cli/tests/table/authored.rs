use super::{finding, finding_sites, run, Files};

#[test]
fn android_refuses_element_reveals_and_file_inputs_but_keeps_list_seeks() {
    let source = br#"component App
  action next
    scrollIntoView("end")
    scrollIntoView("feed", 19)
  view
    column
      button "Next" press=next
      input type="file" aria-label="Attach"
      text "End" id="end"
      list id="feed" virtualized=true estimated-item-height=36 height=180
        for i in range(20) key=i
          text `Item ${i}`
"#;
    for command in [
        "exact check android",
        "exact build android --profile app-drop --plan",
    ] {
        let (out, _) = run(command, &[("app.contract", source)]);
        assert_eq!(
            finding_sites(&out, "command.scrollIntoView"),
            [("app.contract", 3)]
        );
        assert_eq!(finding_sites(&out, "input.file"), [("app.contract", 8)]);
    }
}

#[test]
fn android_check_locates_rotation_outside_the_canvas_presenter() {
    let source = br#"component App:
  view:
    column:
      text "Turn" rotate="45deg"
      text "Reverse" rotate="0 0 -1 30deg"
      text "Tilt" rotate="x 30deg"
      input aria-label="Name" rotate="45deg"
"#;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    for key in ["style.rotate", "style.rotate_axis"] {
        assert!(finding(&out, key).is_none(), "{:?}", out.findings);
    }
    for key in ["value.style.rotate", "value.style.rotate_axis"] {
        assert_eq!(
            finding_sites(&out, key),
            [("app.contract", 6), ("app.contract", 7)]
        );
        let hint = finding(&out, key).unwrap().expected.as_deref().unwrap();
        assert!(
            hint.contains("z axis") && hint.contains("no children"),
            "{hint}"
        );
    }
}

#[test]
fn android_motion_requires_a_leaf_after_mounting() {
    let source = br#"component App:
  state shown = true
  view:
    column:
      view rotate="30deg" -exact-layout-transition="200ms ease"
      view rotate="30deg" -exact-layout-transition="200ms ease":
        if shown:
          input aria-label="Conditional field"
      view rotate="30deg" -exact-layout-transition="200ms ease":
        for label in ["Repeated field"] key=label:
          input aria-label=label
      view rotate="30deg" -exact-layout-transition="200ms ease":
        Editor()
      Shell():
        if shown:
          input aria-label="Slotted field"
      view rotate="0deg" -exact-layout-transition="none":
        Editor()
component Shell:
  slot
  view:
    view rotate="30deg" -exact-layout-transition="200ms ease":
      children
component Editor:
  view:
    input aria-label="Component field"
"#;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    for key in [
        "value.style.rotate",
        "value.style.rotate_axis",
        "value.style.layout_transition",
    ] {
        assert_eq!(
            finding_sites(&out, key),
            [6, 9, 12, 22].map(|line| ("app.contract", line)),
            "{key}"
        );
    }
}

#[test]
fn hostless_tests_run_actions_on_an_ios_card() {
    let files: Files = &[
        (
            "app.contract",
            br##"component App:
  state status = "Ready"
  state x = 0
  action drag(dx: number, dy: number):
    x = x + dx
  action cancel:
    x = 0
  action copy:
    copyText(status)
    status = "Copied"
  view:
    column -exact-layout-transition="300ms ease":
      box width=80 height=40 pan=drag pancancel=cancel rotate="10deg" background-image="linear-gradient(#112233, #445566)"
      text status user-select="text" testId="status"
      button "Copy" press=copy testId="copy"
"##,
        ),
        (
            "app.json",
            br#"{"app":{"id":"org.example.card","name":"Card"},"grants":["clipboard.write"]}"#,
        ),
        (
            "app.test.contract",
            br#"test "copy the label":
  expect text "status" == "Ready"
  tap "copy"
  expect text "status" == "Copied"
"#,
        ),
    ];
    let without_grant = [files[0], files[2]];
    let (ungranted, _) = run("exact test app.test.contract", &without_grant);
    assert_ne!(ungranted.exit_code, 0);
    assert!(
        ungranted
            .findings
            .iter()
            .any(|f| f.message.contains("clipboard.write")),
        "{ungranted:?}"
    );
    let (checked, _) = run("exact check ios app.contract", files);
    assert_eq!(checked.exit_code, 0, "{:?}", checked.findings);
    let (out, _) = run("exact test app.test.contract", files);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    assert!(out.result["tests"][0]["checkpoint"].is_string());
}

#[test]
fn hostless_test_refuses_an_unsupported_native_style() {
    let files: Files = &[
        (
            "app.contract",
            br#"component App:
  view:
    box filter="brightness(2)" width=40 height=40:
      text "Ready" testId="status"
"#,
        ),
        (
            "app.test.contract",
            br#"test "read the label":
  expect text "status" == "Ready"
"#,
        ),
    ];
    for line in [
        "exact check ios app.contract",
        "exact test app.test.contract",
    ] {
        let (out, _) = run(line, files);
        assert!(out.exit_code != 0, "{line}: {out:?}");
        assert!(
            out.findings.iter().any(|f| f.message.contains("filter")
                || f.actual.as_deref().is_some_and(|a| a.contains("filter"))),
            "{line}: {out:?}"
        );
    }
}

#[test]
fn standalone_copy_uses_the_compiled_apps_grant() {
    let card = br#"component Card:
  state status = "Ready"
  action copy:
    copyText(status)
    status = "Copied"
  view:
    column:
      button "Copy" press=copy testId="copy"
      text status testId="status"

test "copy the card":
  tap "copy"
  expect text "status" == "Copied"
"#;
    let granted =
        br#"{"app":{"id":"org.example.card","name":"Card"},"grants":["clipboard.write"]}"#;
    let plain = br#"{"app":{"id":"org.example.card","name":"Card"}}"#;
    for (root, nested, allowed) in [
        (granted.as_slice(), plain.as_slice(), true),
        (plain.as_slice(), granted.as_slice(), false),
    ] {
        let files: Files = &[
            (
                "app.contract",
                b"component App:\n  view:\n    text \"Home\"\n",
            ),
            ("app.json", root),
            ("screens/Card.contract", card),
            ("screens/app.json", nested),
        ];
        let (out, _) = run("exact test screens/Card.contract", files);
        assert_eq!(out.exit_code == 0, allowed, "{out:?}");
        if !allowed {
            assert!(
                out.findings
                    .iter()
                    .any(|f| f.message.contains("clipboard.write")),
                "{out:?}"
            );
        }
    }
}

#[test]
fn check_pairs_unsupported_bindings_with_their_own_repairs() {
    let source = r#"component App:
  view:
    column wakelock="screen" orientationlock="current":
      textarea aria-label="Message" field-sizing="content" resize="vertical"
      button "Save" -exact-control-size="small"
      list virtualized=true height=100 scroll-start="end":
        for i in range(80) key=i:
          text i
"#;
    for host in ["ios", "macos", "android"] {
        let (report, _) = run(
            &format!("exact check {host}"),
            &[("app.contract", source.as_bytes())],
        );
        let field = if matches!(host, "ios" | "macos") {
            (
                "value.style.field_sizing",
                "field-sizing",
                "`input` handler",
                true,
            )
        } else {
            ("style.field_sizing", "field-sizing", "rows", true)
        };
        for (key, spelling, hint, refused) in [
            (
                "style.control_size",
                "-exact-control-size",
                "default size",
                host != "ios",
            ),
            (
                "list.window-policy",
                "scroll-start",
                "scroll-start=\"start\"",
                host != "ios",
            ),
            ("prop.wakelock", "wakelock", "awake", host == "macos"),
            (
                "prop.orientationlock",
                "orientationlock",
                "orientation",
                true,
            ),
            field,
        ]
        .into_iter()
        .chain((host == "macos").then_some((
            "value.style.resize",
            "resize",
            "textarea",
            true,
        ))) {
            let finding = report.findings.iter().find(|d| {
                d.actual.as_deref().is_some_and(|actual| {
                    actual == key || actual.strip_prefix("value.") == Some(key)
                })
            });
            assert_eq!(finding.is_some(), refused, "{host} {key} {report:?}");
            let Some(diagnostic) = finding else { continue };
            assert_eq!(diagnostic.actual.as_deref(), Some(key));
            let range = diagnostic.range.as_ref().unwrap();
            assert_eq!(&source[range.start..range.end], spelling, "{host} {key}");
            let repair = diagnostic.expected.as_deref().unwrap_or_default();
            assert!(
                repair.contains(hint) && diagnostic.message.contains(repair),
                "{host} {key} {diagnostic:?}"
            );
        }
    }
}

#[test]
fn native_clipboard_package_write_uses_the_app_grant() {
    let source = br#"use writeText from "@exact/clipboard"
component App:
  action copy:
    writeText(text="hi")
  view:
    button "Copy" press=copy
"#;
    for host in ["ios", "macos", "android", "linux"] {
        let manifest = br#"{"app":{"id":"org.example.notes","name":"Notes"},"packages":["@exact/clipboard"],"grants":["clipboard.write"]}"#;
        let (out, _) = run(
            &format!("exact check {host} app.contract"),
            &[("app.contract", source), ("app.json", manifest)],
        );
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
        let ungranted =
            br#"{"app":{"id":"org.example.notes","name":"Notes"},"packages":["@exact/clipboard"]}"#;
        let (denied, _) = run(
            &format!("exact check {host} app.contract"),
            &[("app.contract", source), ("app.json", ungranted)],
        );
        assert_ne!(denied.exit_code, 0);
        assert!(
            denied
                .findings
                .iter()
                .any(|f| f.message.contains("clipboard.write")),
            "{host}: {:?}",
            denied.findings
        );
    }
}

#[test]
fn seeded_linux_clipboard_writer_needs_an_explicit_write_grant() {
    let source = br#"component App:
  action copy:
    copyText("lime")
  view:
    button "Copy" press=copy
"#;
    for (grant, allowed) in [("clipboard.write", true), ("clipboard.read", false)] {
        let json =
            format!(r#"{{"app":{{"id":"org.example.clip","name":"Clip"}},"grants":["{grant}"]}}"#);
        let (out, _) = run(
            "exact check linux",
            &[("app.contract", source), ("app.json", json.as_bytes())],
        );
        assert_eq!(out.exit_code == 0, allowed, "{out:?}");
        if !allowed {
            assert!(out
                .findings
                .iter()
                .any(|f| f.message.contains("clipboard.write")));
        }
    }
}

#[test]
fn ios_vector_refusals_locate_each_dynamic_operand() {
    let source = r#"component App:
  state d = "M0 0 L100 100"
  state w = 7
  state on = true
  view:
    svg width=40 height=40 viewBox="0 0 100 100":
      path fill="gray" d=d stroke-width=w stroke-opacity=(on ? 0.4 : 1) stroke-miterlimit=w
      circle cx=w cy=50 r=w fill=(on ? "red" : "blue")
"#;
    let (report, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    let mut operands = Vec::new();
    for diagnostic in &report.findings {
        if diagnostic.actual.as_deref() != Some("host.ios.vector") {
            continue;
        }
        let range = diagnostic.range.as_ref().unwrap();
        let attr = &source[range.start..range.end];
        assert!(
            diagnostic.message.contains(&format!("dynamic {attr}")),
            "{diagnostic:?}"
        );
        assert!(diagnostic.expected.as_ref().unwrap().contains("literal"));
        operands.push(attr);
    }
    operands.sort_unstable();
    assert_eq!(operands, ["cx", "stroke-miterlimit"], "{report:?}");
}

#[test]
fn conditional_root_drawing_names_a_parent_that_admits_the_same_shapes() {
    let source = r#"component App:
  state on = true
  view:
    svg width=40 height=40 viewBox="0 0 100 100":
      if on:
        circle cx=50 cy=50 r=8 fill="gray"
"#;
    let check = |src: &str| run("exact check ios", &[("app.contract", src.as_bytes())]).0;
    let refused = check(source);
    let issue = refused
        .findings
        .iter()
        .find(|f| f.actual.as_deref() == Some("regions.container"))
        .unwrap();
    let span = issue.range.as_ref().unwrap();
    assert_eq!(&source[span.start..span.end], "svg");
    assert!(issue.message.contains("column"), "{issue:?}");
    let (view, drawing) = source.split_once("    svg").unwrap();
    let inside = drawing.trim_end().replace('\n', "\n  ");
    let fixed = format!("{view}    column:\n      svg{inside}\n");
    let accepted = check(&fixed);
    assert_eq!(accepted.exit_code, 0, "{accepted:?}");
    // An unrelated region failure must not blame the already-parented drawing.
    let sibling = format!("{fixed}      svg width=20 height=20:\n        g:\n          if on:\n            circle cx=5 cy=5 r=4\n");
    let nested = check(&sibling);
    assert_ne!(nested.exit_code, 0);
    assert!(
        nested
            .findings
            .iter()
            .all(|f| !f.message.contains("Wrap the root")),
        "{nested:?}"
    );
}

#[test]
fn preview_locates_only_the_refused_literal_link_properties() {
    let source = b"component App:\n  view:\n    column:\n      link href=\"/\":\n        text \"Home\"\n      link href=\"settings\":\n        text \"Settings\"\n      link href=\"details\":\n        text \"Details\"\n";
    let (check, _) = run("exact check --strict", &[("app.contract", source)]);
    let [finding] = check.findings.as_slice() else {
        panic!("{:?}", check.findings)
    };
    assert_eq!(finding.actual.as_deref(), Some("value.prop.href"));
    let ranges: Vec<_> = finding
        .range
        .iter()
        .chain(finding.related.iter().map(|r| &r.range))
        .map(|r| {
            assert_eq!(&source[r.start as usize..r.end as usize], b"href");
            (r.line, r.column)
        })
        .collect();
    assert_eq!(ranges, [(6, 12), (8, 12)]);
    let text = exact_cli::render::envelope(&check);
    for entry in [
        finding.message.as_str(),
        "app.contract:6:12",
        "app.contract:8:12",
    ] {
        assert_eq!(text.matches(entry).count(), 1, "{text}");
    }
}

#[test]
fn check_prints_each_compiler_diagnostic_once_with_its_fix() {
    for source in [
        include_str!("../../../diag/fixtures/check.warning/input/app.contract"),
        include_str!("../../../diag/fixtures/check.finding/input/app.contract"),
    ] {
        let (check, _) = run("exact check", &[("app.contract", source.as_bytes())]);
        let [finding] = check.findings.as_slice() else {
            panic!("{:?}", check.findings)
        };
        let text = exact_cli::render::envelope(&check);
        assert_eq!(text.matches(&finding.message).count(), 1, "{text}");
        assert!(text.contains(&finding.fixes[0].title), "{text}");
    }
}

#[test]
fn hostless_tests_build_imported_data_in_the_cli() {
    let files: Files = &[
        (
            "app.contract",
            br#"type Item = { title: string }
component App:
  resource item = load() as shape Item else empty(title="Loading")
  view:
    text item.title testId="status"
"#,
        ),
        (
            "app.json",
            br#"{"app":{"id":"dev.exact.items","name":"Items"}}"#,
        ),
        (
            "app.test.contract",
            br#"test "read imported item"
  clock settle
  expect text "status" == "Hill"
  expect state item.title == "Hill"
"#,
        ),
        ("app.ts", b"export { load } from './items';"),
        (
            "items.ts",
            b"import item from './item.json'; export const load = () => item;",
        ),
        ("item.json", br#"{"title":"Hill"}"#),
    ];
    let (out, _) = run("exact test app.test.contract", files);
    if exact_js_ts_build::Tools::resolve().is_err() {
        assert_ne!(out.exit_code, 0);
        let message = &out.findings[0].message;
        assert!(
            message.contains("EXACT_TS_TOOLS_DIR") && message.contains("./items"),
            "{message}"
        );
        return;
    }
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    let (missing, _) = run("exact test app.test.contract", &files[..files.len() - 1]);
    assert_ne!(missing.exit_code, 0);
    assert!(
        missing.findings[0].message.contains("item.json"),
        "{missing:?}"
    );
}

#[test]
fn seeded_linux_service_planning_reads_declarations_without_running_rust() {
    let source = br#"use read from "local/meter"
component App:
  mutation reading as shape string
  action start:
    send reading = read(value="sample")
  view:
    button "Read" press=start
"#;
    let mut files: Vec<(&str, &[u8])> = vec![
        ("app.contract", source),
        (
            "app.json",
            br#"{"app":{"id":"org.exact.meter","name":"Meter"},"packages":["local/meter"]}"#,
        ),
        (
            "modules/meter/module.contract",
            b"module:\n  async read(value: string) -> string\n",
        ),
        (
            "modules/meter/linux/lib.rs",
            br#"compile_error!("only a build compiles Rust");"#,
        ),
    ];
    for command in ["exact check linux", "exact build linux --plan"] {
        if command.contains("build") && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        let (out, dir) = run(command, &files);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        assert!(!dir.0.join("target").exists());
        if command.contains("build") {
            assert_eq!(out.result["build_mode"], "local-cargo");
        }
    }
    let mixed = std::str::from_utf8(source).unwrap().replace(
        "component App:",
        r#"source upload() -> string:
  url "https://meter.example/sample"
  method "POST"

component App:
  mutation receipt as shape string
  action uploadReading:
    send receipt = upload()"#,
    );
    let refused = mixed.replace("https://", "http://");
    files[0].1 = mixed.as_bytes();
    let (out, _) = run("exact check linux", &files);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    files[0].1 = refused.as_bytes();
    let (out, _) = run("exact check linux", &files);
    assert_ne!(out.exit_code, 0);
    assert!(out.findings[0].message.contains("HTTPS"));
    files[0].1 = source;
    files[2].1 = b"module:\n  present read(value: string) -> string\n";
    let (present, dir) = run("exact check linux", &files);
    assert_eq!(present.exit_code, 0, "{:?}", present.findings);
    assert!(!dir.0.join("target").exists());
    files[2].1 =
        b"module:\n  async read(value: string) -> string\n  stream events: string lossless(4)\n";
    let (stream, _) = run("exact check linux", &files);
    assert_ne!(stream.exit_code, 0);
    assert!(
        stream.findings[0].message.contains("Linux has no streams"),
        "{:?}",
        stream.findings
    );
}

#[test]
fn seeded_linux_widget_planning_checks_the_declared_surface() {
    let schema =
        "module:\n  view meter-view:\n    prop prompt: string\n    event entered(value: string)\n";
    let once = format!("{schema}    command clear() once\n");
    let replay = once.replace("once", "replay-safe");
    for (schema, expected) in [(schema, true), (&once, true), (&replay, false)] {
        let files: Files = &[
            (
                "app.contract",
                br#"use meter-view from "local/meter"
component App:
  state status = ""
  action accept(value: string):
    status = value
  view:
    column:
      meter-view prompt="Search" entered=accept width=200 height=44
      text status
"#,
            ),
            (
                "app.json",
                br#"{"app":{"id":"org.exact.meter","name":"Meter"},"packages":["local/meter"]}"#,
            ),
            ("modules/meter/module.contract", schema.as_bytes()),
            (
                "modules/meter/linux/lib.rs",
                br#"compile_error!("check must not run Rust");"#,
            ),
        ];
        let (out, dir) = run("exact check linux", files);
        assert_eq!(out.exit_code == 0, expected, "{:?}", out.findings);
        assert!(!dir.0.join("target").exists());
        if !expected {
            assert!(
                out.findings[0].message.contains("command"),
                "{:?}",
                out.findings
            );
        }
    }
}

#[test]
fn seeded_linux_calls_need_a_matching_typescript_export() {
    let source = include_bytes!("../../../apps/web-fixture/data/app.contract").as_slice();
    let manifest = include_bytes!("../../../apps/web-fixture/data/app.json").as_slice();
    let implementation = include_bytes!("../../../apps/web-fixture/data/app.ts").as_slice();
    let entry = br#"import type { TypeScriptSources } from "./app.contract";
import { countLetters as count } from "./count";
export const countLetters: TypeScriptSources["countLetters"] = count;"#;
    for sample in ["notes/fixtures/local", "notes/release"] {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../apps")
            .join(sample);
        let contract = std::fs::read(project.join("app.contract")).unwrap();
        let config = std::fs::read(project.join("app.json")).unwrap();
        let files: Files = &[
            ("app.contract", &contract),
            ("app.json", &config),
            ("app.ts", implementation),
        ];
        let (answer, _) = run("exact check linux", files);
        assert!(
            answer.findings.iter().any(|d| d.message.contains("app.ts")),
            "{answer:?}"
        );
    }
    let tools = exact_js_ts_build::Tools::resolve().is_ok();
    for (module, valid) in [
        (implementation, true),
        (
            b"export const countLetters = (text: string): number => text;",
            false,
        ),
        (b"export const anotherFunction = () => 1;", false),
    ] {
        let files: Files = &[
            ("app.contract", source),
            ("app.json", manifest),
            ("app.ts", entry),
            ("count.ts", module),
        ];
        let (result, project) = run("exact check linux", files);
        assert_eq!(result.exit_code == 0, valid && tools, "{result:?}");
        assert!(!project.0.join("target/exact-linux").exists());
        if !tools {
            assert!(
                result
                    .findings
                    .iter()
                    .any(|d| d.message.contains("EXACT_TS_TOOLS_DIR")),
                "{result:?}"
            );
        }
    }
}

#[test]
fn seeded_linux_account_requires_matching_authority_before_output() {
    let source = include_str!("../../../apps/notes/release/app.contract");
    let manifest = include_str!("../../../apps/notes/release/app.json");
    let cases = [
        (manifest.to_string(), true),
        (manifest.replace(":/oauth", ":/other"), false),
        (manifest.replace("auth.access_token", "wrong.key"), false),
        (manifest.replace("127.0.0.1:8787", "127.0.0.1:8788"), false),
        (manifest.replace("\"auth\":", "\"ignored\":"), false),
    ];
    for (json, valid) in cases {
        let files: Files = &[
            ("app.contract", source.as_bytes()),
            ("app.json", json.as_bytes()),
        ];
        for verb in [
            "check linux",
            "build linux --plan --release",
            "dev linux --once",
        ] {
            if !verb.starts_with("check")
                && (!cfg!(all(target_os = "linux", target_arch = "x86_64"))
                    || valid && verb.starts_with("dev"))
            {
                continue;
            }
            let (answer, dir) = run(&format!("exact {verb}"), files);
            assert_eq!(
                answer.verdict == exact_op::Verdict::Pass,
                valid,
                "{verb} {:?}",
                answer.findings
            );
            if valid && verb.starts_with("build") {
                assert_eq!(answer.result["host"]["runner"], "exact-linux-account");
                assert!(answer.result["host"]["debian_depends"]
                    .as_str()
                    .unwrap()
                    .contains("libsecret-1-0"));
            }
            assert!(!dir.0.join("target/exact-linux").exists());
        }
    }
}

#[test]
fn seeded_linux_admission_precedes_output() {
    let files: Files = &[(
        "app.contract",
        b"component App:\n  view:\n    text \"Ready\"\n",
    )];
    let (checked, _) = run("exact check linux", files);
    assert_eq!(
        checked.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        checked.findings
    );
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let (preview, dir) = run("exact build linux --plan", files);
        assert_eq!(
            preview.verdict,
            exact_op::Verdict::Pass,
            "{:?}",
            preview.findings
        );
        assert_eq!(preview.result["target"], "linux");
        assert!(!dir.0.join("target/exact-linux").exists());
    }
    let remote: Files = &[(
        "app.contract",
        b"component App:\n  view:\n    image \"https://image.example/logo.png\"\n",
    )];
    assert_eq!(
        run("exact check linux", remote).0.verdict,
        exact_op::Verdict::Pass
    );
    let unsupported: Files = &[(
        "app.contract",
        b"component App:\n  view:\n    image \"http://image.example/logo.png\"\n",
    )];
    for verb in ["check linux", "build linux --plan", "dev linux --once"] {
        let (answer, dir) = run(&format!("exact {verb}"), unsupported);
        assert_ne!(answer.verdict, exact_op::Verdict::Pass);
        if verb.starts_with("build") {
            assert!(answer
                .findings
                .iter()
                .all(|d| d.id != "build.stamp-refused"));
        }
        assert!(!dir.0.join("target/exact-linux").exists());
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            assert!(
                answer.findings.iter().any(|d| d.message.contains("Image")),
                "{verb}: {:?}",
                answer.findings
            );
        }
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn seeded_linux_theme_icons_require_the_svg_loader() {
    for (element, themed) in [
        ("text \"Ready\"", false),
        ("image \"https://image.example/logo.png\"", false),
        ("image \"symbol:sf/star.fill\"", true),
    ] {
        let source = format!("component App:\n  view:\n    {element}\n");
        let files: Files = &[("app.contract", source.as_bytes())];
        let (preview, _) = run("exact build linux --plan", files);
        assert_eq!(
            preview.verdict,
            exact_op::Verdict::Pass,
            "{:?}",
            preview.findings
        );
        let deps = preview.result["host"]["debian_depends"].as_str().unwrap();
        assert_eq!(deps.contains("librsvg2-common"), themed, "{element}");
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn seeded_linux_only_links_capture_for_a_selected_camera_provider() {
    let app = br#"use { enable, lens-finder } from "local/lens"
component App:
  mutation access as shape bool
  action ask:
    send access = enable()
  view:
    column:
      button("Enable", press=ask)
      lens-finder(active=true, width=144, height=144)
"#;
    for camera in [false, true] {
        let grant = if camera {
            "  requires media.camera\n"
        } else {
            ""
        };
        let module = format!("module:\n{grant}  present enable() -> bool\n  view lens-finder:\n    prop active: boolean\n");
        let files: Files = &[
            ("app.contract", app),
            ("app.json",br#"{"app":{"id":"test.lens","name":"Lens"},"packages":["local/lens"],"grants":["media.camera"]}"#),
            ("modules/lens/module.contract",module.as_bytes()),
            ("modules/lens/linux/lib.rs", b""),
        ];
        let (preview, dir) = run("exact build linux --plan", files);
        assert_eq!(
            preview.verdict,
            exact_op::Verdict::Pass,
            "{:?}",
            preview.findings
        );
        let deps = preview.result["host"]["debian_depends"].as_str().unwrap();
        for package in [
            "xdg-desktop-portal",
            "gstreamer1.0-pipewire",
            "gstreamer1.0-plugins-bad",
        ] {
            assert_eq!(deps.contains(package), camera, "{deps}");
        }
        assert!(!dir.0.join("target/exact-linux").exists());
    }
}

#[test]
fn seeded_linux_regions_report_the_private_provider_and_artifact_limit() {
    let files: Files = &[
        (
            "app.json",
            include_bytes!("../../../apps/sdui-demo/app.json"),
        ),
        (
            "app.contract",
            include_bytes!("../../../apps/sdui-demo/app.contract"),
        ),
    ];
    for command in ["exact check linux", "exact build linux --plan"] {
        if command.contains("build") && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        let (out, dir) = run(command, files);
        assert_eq!(out.verdict, exact_op::Verdict::Pass, "{:?}", out.findings);
        let regions = &out.result["regions"];
        assert_eq!(regions["transport"], "private-sample");
        assert_eq!(regions["artifacts"], "native-preview");
        assert_eq!(regions["connected"], false);
        assert_eq!(regions["arbitrary_widgets"], false);
        assert!(!dir.0.join("target/exact-linux").exists());
    }
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn seeded_linux_document_builds_require_a_linked_store() {
    let manifest = serde_json::json!({
        "app": {"id": "com.exact.fieldbook", "name": "Fieldbook"},
        "host": {"linux": {"store": {
            "adapter": "fieldbook", "version": 1,
            "sources": ["listNotes", "saveNote", "removeNote", "libraryVersion", "checkpointDraft", "discardDraft"]
        }}}
    }).to_string();
    let files: Files = &[
        (
            "app.contract",
            include_bytes!("../../../apps/fieldbook/app.contract"),
        ),
        ("app.json", manifest.as_bytes()),
        ("app.ts", include_bytes!("../../../apps/fieldbook/app.ts")),
        (
            "writing.ts",
            include_bytes!("../../../apps/fieldbook/writing.ts"),
        ),
        (
            "store.rs",
            br#"compile_error!("must never be compiled by the CLI");"#,
        ),
    ];
    for command in [
        "exact check linux",
        "exact build linux --plan",
        "exact dev linux --once",
    ] {
        let (answer, dir) = run(command, files);
        assert_ne!(answer.exit_code, 0);
        assert!(
            answer
                .findings
                .iter()
                .any(|d| d.message.contains("store.rs") && d.message.contains("toolchain")),
            "{command} {:?}",
            answer.findings
        );
        assert!(!dir.0.join("target/exact-linux").exists());
    }
}

#[test]
fn seeded_linux_rust_answers_require_the_current_inputs() {
    let contract = include_str!("../../../apps/web-fixture/data/app.contract");
    let manifest = include_bytes!("../../../apps/web-fixture/data/app.rust.json");
    let entry = include_bytes!("../../../apps/web-fixture/data/rust/src/lib.rs");
    let cargo = include_bytes!("../../../apps/web-fixture/data/rust/Cargo.toml");
    let mut files: Vec<(&str, &[u8])> = vec![
        ("app.contract", contract.as_bytes()),
        ("app.json", manifest),
        ("rust/Cargo.toml", cargo),
        ("rust/src/lib.rs", entry),
    ];
    let refuse = |files: Files| {
        for verb in ["check linux", "build linux --plan", "dev linux --once"] {
            if !cfg!(all(target_os = "linux", target_arch = "x86_64")) && !verb.starts_with("check")
            {
                continue;
            }
            let (answer, dir) = run(&format!("exact {verb}"), files);
            assert_ne!(answer.exit_code, 0);
            assert!(
                answer
                    .findings
                    .iter()
                    .any(|f| f.message.contains("snapshot")),
                "{verb} {:?}",
                answer.findings
            );
            assert!(!dir.0.join("target/exact-linux").exists());
        }
    };
    refuse(&files);
    let raw = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../apps/web-fixture/data/rust/answers.json"),
    )
    .unwrap();
    files.push(("rust/answers.json", &raw));
    let (answer, dir) = run("exact check linux", &files);
    assert_eq!(answer.exit_code, 0, "{:?}", answer.findings);
    assert!(!dir.0.join("target").exists());
    files.push(("app.ts", b""));
    refuse(&files);
    files.pop();
    let changed = contract.replace("aaaaaabc", "new");
    files[0].1 = changed.as_bytes();
    refuse(&files);
    files[0].1 = contract.as_bytes();
    files[3].1 = br#"compile_error!("must not compile");"#;
    refuse(&files);
}

#[test]
fn seeded_live_rust_queries_cannot_be_repaired_by_generating_a_snapshot() {
    let contract = br#"component App:
  resource answer = countLetters("a") as shape number
  action reload:
    refresh answer
  view:
    column:
      button "Refresh" press=reload
      text answer.toString()
"#;
    let (answer, _) = run(
        "exact check linux",
        &[
            ("app.contract", contract),
            (
                "app.json",
                include_bytes!("../../../apps/web-fixture/data/app.rust.json"),
            ),
        ],
    );
    assert_ne!(answer.exit_code, 0);
    assert!(
        answer
            .findings
            .iter()
            .any(|d| d.message.contains("live Rust")
                && d.message.contains("countLetters")
                && !d.message.contains("exact-web-bake")),
        "{:?}",
        answer.findings
    );
}

pub(super) fn live_files<'a>(contract: &'a [u8], app: &'a [u8]) -> Vec<(&'a str, &'a [u8])> {
    let logic = br#"[package]
name="sample-logic"
version="0.1.0"
[lib]
crate-type=["cdylib"]
[dependencies]
sample-data={path="../data"}
exact-logic-abi={path="../../sdk/logic/abi"}"#;
    let data = br#"[package]
name="sample-data"
version="0.1.0"
[dependencies]
exact-data-seam={path="../../sdk/data/seam"}"#;
    vec![
        ("app.contract", contract),
        ("app.json", app),
        ("logic/Cargo.toml", logic),
        ("data/Cargo.toml", data),
        (
            "data/src/lib.rs",
            br#"compile_error!("check must not compile application code");"#,
        ),
        (
            "logic/src/lib.rs",
            b"exact_logic_abi::export!(sample_data::Queries,sample_data::Queries);",
        ),
    ]
}

#[test]
fn seeded_live_rust_queries_select_the_declared_export_without_building() {
    let contract = br#"component App:
  state n = 0
  resource result = twice(n) as shape number
  action increment:
    n = n + 1
  view:
    column:
      button "Add" press=increment
      text result.toString()
"#;
    let app = br#"{
        "app": {"id":"org.example.live","name":"Live"},
        "rust": {"module":{"package":"sample-logic"}}
    }"#;
    let mut files = live_files(contract, app);
    let (answer, dir) = run("exact check linux", &files);
    assert_eq!(answer.exit_code, 0, "{:?}", answer.findings);
    assert!(!dir.0.join("target").exists());
    for bad in [
        "exact_logic_abi::export!(sample_data::r#type,sample_data::r#type);",
        "exact_logic_abi::export!(other::Queries,other::Queries);",
        "exact_logic_abi::export!(sample_data::Queries,sample_data::Other);",
        "#[cfg(any())] exact_logic_abi::export!(sample_data::Queries,sample_data::Queries);",
        "exact_logic_abi::export!(sample_data::Queries,sample_data::Queries); mod extra;",
        "// exact_logic_abi::export!(sample_data::Queries,sample_data::Queries);",
    ] {
        let mut variant = files.clone();
        variant.last_mut().unwrap().1 = bad.as_bytes();
        assert_ne!(run("exact check linux", &variant).0.exit_code, 0, "{bad}");
    }
    for prefix in ["sdk/", "../../sdk", ""] {
        let mut variant = files.clone();
        let manifests = [2, 3].map(|i| {
            std::str::from_utf8(files[i].1)
                .unwrap()
                .replace("../../sdk/", prefix)
        });
        variant[2].1 = manifests[0].as_bytes();
        variant[3].1 = manifests[1].as_bytes();
        assert_ne!(
            run("exact check linux", &variant).0.exit_code,
            0,
            "{prefix}"
        );
    }
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        let mut release = files.clone();
        release[0].1 = br#"type Delivery = { version: string, buildNumber: string }
component App:
  resource delivery = exactDelivery() as shape Delivery
  resource result = twice(1) as shape number
  view:
    text `${delivery.version} ${delivery.buildNumber} ${result}`
"#;
        release[1].1 = br#"{
          "app":{"id":"org.example.live","name":"Live","version":"0.0.1","buildNumber":"9"},
          "host":{"linux":{"buildNumber":"007"}},
          "rust":{"module":{"package":"sample-logic"}}
        }"#;
        let (check, _) = run("exact check linux", &release);
        assert_eq!(check.exit_code, 0, "{:?}", check.findings);
        let plan = "exact build linux --release --plan";
        for (flags, version, number) in [
            ("", env!("CARGO_PKG_VERSION"), "007"),
            ("--version 2.0 --build-number 010", "2.0", "010"),
        ] {
            let (answer, dir) = run(&format!("{plan} {flags}"), &release);
            assert_eq!(answer.exit_code, 0, "{:?}", answer.findings);
            let facts = &answer.result["host"]["delivery"];
            assert_eq!(facts["version"], version);
            assert_eq!(facts["buildNumber"], number);
            assert!(!dir.0.join("target").exists());
        }
        for command in [
            "exact build linux --plan --build-number 1",
            "exact build linux --plan --release --build-number ../1",
            "exact build linux --plan --release --version 1..2",
        ] {
            assert_ne!(run(command, &release).0.exit_code, 0);
        }
        assert_ne!(
            run(&format!("{plan} --build-number 1"), &files).0.exit_code,
            0
        );
    }
    files.push(("rust/answers.json", b"[]"));
    assert_ne!(run("exact check linux", &files).0.exit_code, 0);
}

#[test]
fn apple_missing_view_sources_locate_each_used_tag_once() {
    let source = br#"component App:
  view:
    column:
      demo-reply width=80 height=20
      demo-marks width=80 height=20
      demo-reply width=100 height=20
"#;
    let manifest = br#"{"name":"View Check","app":{"id":"dev.example.viewcheck","name":"View Check"},"host":{"macos":{"minimumOS":"14.0"}},"modules":["demo-reply","demo-marks","demo-unused"]}"#;
    for host in ["macos", "ios"] {
        let (out, _) = run(
            &format!("exact check {host} app.contract --json"),
            &[("app.contract", source), ("app.json", manifest)],
        );
        assert_eq!(out.findings.len(), 2, "{host}: {:?}", out.findings);
        for (tag, line) in [("demo-reply", 4), ("demo-marks", 5)] {
            let finding = out
                .findings
                .iter()
                .find(|f| f.message.contains(tag))
                .unwrap();
            assert!(finding.message.contains("modules/apple/*.swift"));
            assert_eq!(finding.range.as_ref().unwrap().line, line);
        }
    }
}

#[test]
fn seeded_linux_local_activity_planning_checks_the_entire_declaration() {
    let app = include_bytes!("../../../host/linux/trials/gtk/departure/app.contract");
    let placement = include_bytes!("../../../host/linux/trials/gtk/departure/activities.contract");
    let json = include_str!("../../../host/linux/trials/gtk/departure/app.json");
    let push = json.replace("\"title\":", "\"push\": true, \"title\":");
    for command in ["exact check linux", "exact build linux --plan"] {
        if command.contains("build") && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        let mut files: Vec<(&str, &[u8])> = vec![
            ("app.contract", app),
            ("activities.contract", placement),
            ("app.json", json.as_bytes()),
        ];
        let (out, dir) = run(command, &files);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        assert_eq!(out.result["activities"]["lifetime"], "session");
        assert!(!dir.0.join("target").exists());
        if command.contains("build") {
            assert_eq!(out.result["host"]["runner"], "exact-linux-activities");
        }
        let timed = std::str::from_utf8(app).unwrap().replace(
            "      text \"Mountain View\"",
            "      time datetime=departure.at format=\"countdown\"",
        );
        assert_ne!(timed.as_bytes(), app);
        let mut countdown = files.clone();
        countdown[0].1 = timed.as_bytes();
        let (out, _) = run(command, &countdown);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        files[2].1 = push.as_bytes();
        let (out, _) = run(command, &files);
        assert_ne!(out.exit_code, 0);
        assert!(
            out.findings.iter().any(|f| f.message.contains("push")),
            "{:?}",
            out.findings
        );
        files[2].1 = json.as_bytes();
        files.push(("app.ts", b"export function unused() {}"));
        let (out, _) = run(command, &files);
        assert_ne!(out.exit_code, 0);
    }
}

#[test]
fn seeded_linux_activity_queries_require_both_services_without_running_cargo() {
    let source = include_str!("../../../host/linux/trials/gtk/departure/app.contract");
    let placement = include_bytes!("../../../host/linux/trials/gtk/departure/activities.contract");
    let app = source
        .replace(
            "component App:",
            "component App:\n  resource train = twice(55) as shape number",
        )
        .replace("train=101", "train=train");
    let json = include_str!("../../../host/linux/trials/gtk/departure/app.json").replace(
        "\"live_activities\":",
        r#""rust":{"module":{"package":"sample-logic"}},"live_activities":"#,
    );
    let push = json.replace("\"title\":", "\"push\": true, \"title\":");
    for command in ["exact check linux", "exact build linux --plan"] {
        if command.contains("build") && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        let mut files = live_files(app.as_bytes(), json.as_bytes());
        files.push(("activities.contract", placement));
        let (out, dir) = run(command, &files);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        assert_eq!(out.result["activities"]["lifetime"], "session");
        if command.contains("build") {
            assert_eq!(out.result["host"]["runner"], "exact-linux-activity-queries");
        }
        assert!(!dir.0.join(".exact/linux-queries").exists());
        for (index, invalid) in [(0, source), (1, push.as_str())] {
            let mut variant = files.clone();
            variant[index].1 = invalid.as_bytes();
            assert_ne!(run(command, &variant).0.exit_code, 0);
        }
        files.push(("rust/answers.json", b"[]"));
        assert_ne!(run(command, &files).0.exit_code, 0);
    }
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn seeded_linux_embedded_release_needs_no_worker() {
    let source = br#"type Release = { version: string, buildNumber: string }
component App:
  resource release = exactDelivery() as shape Release
  view:
    text `${release.version} ${release.buildNumber}`
"#;
    let files: Files = &[
        ("app.contract", source),
        (
            "app.json",
            br#"{"app":{"name":"Version","id":"org.example.version","buildNumber":"007"}}"#,
        ),
    ];
    let plan = "exact build linux --release --plan";
    for (flags, version, number) in [
        ("", env!("CARGO_PKG_VERSION"), "007"),
        ("--version 2.3 --build-number 009", "2.3", "009"),
    ] {
        let (result, dir) = run(&format!("{plan} {flags}"), files);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let host = &result.result["host"];
        assert_eq!(host["runner"], "exact-linux-facts");
        assert_eq!(host["delivery"]["version"], version);
        assert_eq!(host["delivery"]["buildNumber"], number);
        assert!(!dir.0.join("target").exists());
    }
    let missing: Files = &[
        files[0],
        (
            "app.json",
            br#"{"app":{"name":"Version","id":"org.example.version"}}"#,
        ),
    ];
    assert_ne!(run(plan, missing).0.exit_code, 0);
    assert_eq!(
        run(&format!("{plan} --build-number 0"), missing)
            .0
            .exit_code,
        0
    );
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn seeded_linux_desktop_clock_selects_time_without_queries() {
    let app = br#"{"app":{"id":"org.example.clock","name":"Clock"}}"#;
    let clock = r#"type Clock = { timeZone: string }
component App:
  resource clock = exactTime() as shape Clock
  view:
    text clock.timeZone
"#;
    let countdown = r#"component App:
  view:
    time datetime=1700000300000 format="countdown"
"#;
    for source in [clock, countdown] {
        let files: Files = &[("app.contract", source.as_bytes()), ("app.json", app)];
        let (check, _) = run("exact check linux", files);
        assert_eq!(check.exit_code, 0, "{:?}", check.findings);
        let (plan, dir) = run("exact build linux --release --plan", files);
        assert_eq!(plan.exit_code, 0, "{:?}", plan.findings);
        let host = &plan.result["host"];
        assert_eq!(host["runner"], "exact-linux-timed-facts");
        assert!(host.get("delivery").is_none());
        assert!(!dir.0.join("target").exists());
    }
    let bad = clock.replace("timeZone: string", "timeZone: number");
    let files: Files = &[("app.contract", bad.as_bytes()), ("app.json", app)];
    for cmd in ["exact check linux", "exact build linux --plan"] {
        assert_ne!(run(cmd, files).0.exit_code, 0);
    }
}

pub(super) fn drawing_sample() -> (String, String, &'static [u8]) {
    let source=include_str!("../../../host/linux/trials/gtk/departure/app.contract")
        .replace("component App:", "component App:\n  resource train = twice(55) as shape number")
        .replace("train=101", "train=train")
        .replace("      text \"Mountain View\" font-size=24","      canvas surface=chart(train, delay) width=120 height=40\n      canvas surface=deck(train) width=120 height=80");
    let placement = include_bytes!("../../../host/linux/trials/gtk/departure/activities.contract");
    let app=include_str!("../../../host/linux/trials/gtk/departure/app.json").replace(
        "\"live_activities\":",
        r#""rust":{"module":{"package":"sample-logic"}},"host":{"linux":{"drawing":{"drawers":["chart"],"projector":"deck"}}},"live_activities":"#,
    );
    (source, app, placement)
}

#[test]
fn seeded_linux_drawing_uses_the_declared_roles_without_compiling_them() {
    let (source, app, placement) = drawing_sample();
    let boot =
        super::mobile::linux_bootstrap(&mut super::mobile::common::Fixture::new()).to_string();
    let logic=b"exact_logic_abi::export!(sample_data::Queries,sample_data::Queries); exact_logic_abi::export_draw!(sample_data::Queries);";
    let projector = (
        "projector/src/lib.rs",
        b"compile_error!(\"must not run the projector during check or plan\");".as_slice(),
    );
    for command in [
        "exact check linux",
        "exact build linux --plan",
        "exact build linux --release --plan",
    ] {
        if command.contains("build") && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            continue;
        }
        let mut files = live_files(source.as_bytes(), app.as_bytes());
        files.push(("activities.contract", placement));
        files.push(projector);
        let original = files
            .iter()
            .position(|(p, _)| *p == "logic/src/lib.rs")
            .unwrap();
        let mut missing = files.clone();
        files[original].1 = logic;
        let (out, dir) = run(command, &files);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        assert!(!dir.0.join("target").exists());
        assert!(!dir.0.join(".exact").exists());
        if command.contains("build") {
            let host = &out.result["host"];
            assert_eq!(out.result["build_mode"], "local-cargo");
            assert_eq!(host["runner"], "exact-linux-drawing-activities");
            assert_eq!(
                host["drawing"]["drawers"],
                serde_json::json!([["chart", 2]])
            );
            assert_eq!(host["drawing"]["projector"], serde_json::json!(["deck", 1]));
            assert!(host["debian_depends"]
                .as_str()
                .unwrap()
                .contains("libvulkan1"));
            assert!(!host["debian_depends"].as_str().unwrap().contains("webkit"));
            assert_eq!(out.result["signed"], false);
        }
        let sky = source.replace(
            "canvas surface=deck(train) width=120 height=80",
            "canvas surface=deck(train) width=120 height=80\n      canvas surface=sky(delay, train) width=120 height=80:\n        scroll width=120 height=80:\n          text \"Weather\"",
        );
        let art = app.replace("\"projector\":", r#""artwork":"sky","projector":"#);
        let mut wrapped = files.clone();
        wrapped[0].1 = sky.as_bytes();
        wrapped[1].1 = art.as_bytes();
        let (result, dir) = run(command, &wrapped);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        assert!(!dir.0.join("target").exists());
        if command.contains("build") {
            assert_eq!(
                result.result["host"]["drawing"]["artwork"],
                serde_json::json!(["sky", 2])
            );
        }
        let invalid_child =
            sky.replace("scroll width=120 height=80:", "column width=120 height=80:");
        let mut invalid = wrapped.clone();
        invalid[0].1 = invalid_child.as_bytes();
        assert_ne!(run(command, &invalid).0.exit_code, 0);
        for invalid in [art.replace("\"sky\"", "\"deck\""), app.clone()] {
            let mut variant = wrapped.clone();
            variant[1].1 = invalid.as_bytes();
            assert_ne!(run(command, &variant).0.exit_code, 0);
        }

        assert_ne!(run(command, &missing).0.exit_code, 0);
        missing = files.clone();
        missing.pop();
        assert_ne!(run(command, &missing).0.exit_code, 0);
        for bad in [
            app.replace("\"deck\"", "\"chart\""),
            app.replace("\"chart\"", "\"other\""),
            app.replace("\"drawers\"", "\"drawer\""),
            app.replace("\"title\":", "\"push\":true,\"title\":"),
            app.replace(
                "\"drawing\":",
                r#""updates":{"mode":"live","slots":{}},"drawing":"#,
            ),
        ] {
            let mut variant = files.clone();
            variant[1].1 = bad.as_bytes();
            assert_ne!(run(command, &variant).0.exit_code, 0, "{bad}");
        }
        let mut script = files.clone();
        script.push(("projector/build.rs", b"fn main(){}"));
        assert_ne!(run(command, &script).0.exit_code, 0);
        if !command.contains("build") || command.contains("--release") {
            let signed = app.replace("org.example.departure", "test.app").replace(
                "\"drawing\":",
                r#""updates":{"mode":"nextLaunch"},"drawing":"#,
            );
            let mut signed_files = files.clone();
            signed_files[1].1 = signed.as_bytes();
            assert_ne!(run(command, &signed_files).0.exit_code, 0);
            signed_files.push(("delivery.json", boot.as_bytes()));
            let (out, dir) = run(command, &signed_files);
            assert_eq!(out.exit_code, 0, "{:?}", out.findings);
            assert!(!dir.0.join("target").exists());
            if command.contains("build") {
                let host = &out.result["host"];
                assert_eq!(host["runner"], "exact-linux-drawing-activities");
                assert_eq!(host["updates"]["mode"], "nextLaunch");
                assert!(host["updates"]["target"].is_null());
                assert!(host["updates"]["embedded_bundle_id"].is_null());
            }
            let live = signed.replace(r#""nextLaunch""#, r#""live","slots":{}"#);
            signed_files[1].1 = live.as_bytes();
            assert_ne!(run(command, &signed_files).0.exit_code, 0);
        }
        let page = app.replace(
            r#""projector":"deck""#,
            r#""projector":"deck","page":["deck/index.html"]"#,
        );
        let mut web = files.clone();
        web[1].1 = page.as_bytes();
        let source=source.replace("  view:","  action receive(payload):\n    delay = 1\n  view:").replace("      canvas surface=chart", "      iframe src=\"/deck/index.html\" sandbox=\"allow-scripts allow-same-origin\" message=receive\n      canvas surface=chart");
        web[0].1 = source.as_bytes();
        assert_ne!(run(command, &web).0.exit_code, 0);
        web.push(("deck/index.html", b"<html>Test</html>"));
        let (out, _) = run(command, &web);
        assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        if command.contains("build") {
            assert!(out.result["host"]["debian_depends"]
                .as_str()
                .unwrap()
                .contains("libwebkitgtk-6.0"));
        }
        if !command.contains("build") || command.contains("--release") {
            web.push(("delivery.json", boot.as_bytes()));
            assert_ne!(run(command, &web).0.exit_code, 0);
            let signed = page.replace("org.example.departure", "test.app").replace(
                "\"drawing\":",
                r#""updates":{"mode":"nextLaunch"},"drawing":"#,
            );
            web[1].1 = signed.as_bytes();
            let (out, _) = run(command, &web);
            assert_eq!(out.exit_code, 0, "{:?}", out.findings);
        }
    }
}
