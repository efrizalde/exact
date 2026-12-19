use super::{finding, finding_sites, run, Files, Verdict};

#[test]
fn press_detail_requires_a_host_that_counts_clicks() {
    let app = br#"component App:
  state count = 0
  action pick(e: MouseEvent):
    count = e.detail
  view:
    button "Talk" press=pick
"#;
    let files: Files = &[
        (
            "app.json",
            br#"{"name":"Talk","app":{"name":"Talk","id":"org.example.talk"}}"#,
        ),
        ("app.contract", app),
    ];
    for cmd in ["exact check web", "exact check macos"] {
        let (out, _) = run(cmd, files);
        assert_eq!(out.verdict, Verdict::Pass, "{cmd} {:?}", out.findings);
    }
    for cmd in ["exact check ios", "exact check android"] {
        let (out, _) = run(cmd, files);
        assert_eq!(
            finding_sites(&out, "[mouse-detail-target]"),
            [("app.contract", 4)]
        );
        let point = std::str::from_utf8(app)
            .unwrap()
            .replace("e.detail", "e.clientX");
        let (out, _) = run(cmd, &[("app.contract", point.as_bytes())]);
        assert_eq!(out.verdict, Verdict::Pass, "{cmd} {:?}", out.findings);
    }
}

#[test]
fn macos_locates_unpresented_roles_and_field_types_before_packaging() {
    let source = r##"component App:
  state hex = "#7C5CFF"
  action picked(next: string):
    hex = next
  view:
    column role="marquee" aria-label="Steps":
      input type="color" value=hex aria-label="Text color" change=picked
      column role=(hex == "" ? "group" : "marquee"):
        text hex
"##;
    let files: Files = &[("app.contract", source.as_bytes())];
    let (check, _) = run("exact check macos --strict", files);
    let keys = [
        ("host.macos.unpresented-role.marquee", &[6, 8][..]),
        ("host.macos.unpresented-field.color", &[7][..]),
    ];
    assert_eq!(check.exit_code, 1, "{check:?}");
    for (key, lines) in keys {
        let expected: Vec<_> = lines.iter().map(|&line| ("app.contract", line)).collect();
        assert_eq!(finding_sites(&check, key), expected);
        assert!(finding(&check, key).unwrap().expected.is_some());
    }
    if cfg!(target_os = "macos") {
        let (build, scratch) = run("exact build macos --unsigned", files);
        assert_eq!(build.exit_code, 1, "{build:?}");
        for (key, _) in keys {
            let actual = finding(&build, key).unwrap();
            let expected = finding(&check, key).unwrap();
            assert_eq!(actual.range, expected.range);
            assert_eq!(actual.related, expected.related);
            assert_eq!(actual.message, expected.message);
            assert_eq!(actual.expected, expected.expected);
        }
        assert!(!scratch.0.join(".exact/build/macos").exists());
    }
    let shown = source.replace("marquee", "group");
    for ty in ["text", "email", "password"] {
        let app = shown.replace("type=\"color\"", &format!("type=\"{ty}\""));
        let (out, _) = run(
            "exact check macos --strict",
            &[("app.contract", app.as_bytes())],
        );
        assert_eq!(out.exit_code, 0, "{ty}: {:?}", out.findings);
    }
}

#[test]
fn macos_check_and_build_locate_the_vector_catalogue_refusal() {
    let refused = r#"component App:
  state pts = "0,0 4,4"
  view:
    svg(width=24, height=24):
      polyline(points=pts)
"#;
    let key = "host.macos.vector";
    let check = |command: &str, text: &str, token: &str, repair: &str| {
        let (out, scratch) = run(command, &[("app.contract", text.as_bytes())]);
        assert_ne!(out.exit_code, 0, "{command}");
        let issue = finding(&out, key).unwrap_or_else(|| panic!("{command}: {:?}", out.findings));
        let span = issue.range.as_ref().unwrap();
        assert_eq!(span.line, 5);
        assert_eq!(span.column, if token == "points" { 16 } else { 7 });
        assert_eq!(&text[span.start..span.end], token);
        let fix = issue.expected.as_deref().unwrap();
        assert!(
            fix.contains(repair) && issue.message.contains(fix),
            "{issue:?}"
        );
        let rendered = exact_cli::render::envelope(&out);
        assert!(rendered.contains(&issue.message), "{rendered}");
        assert_eq!(exact_diag::render(issue).matches(fix).count(), 1);
        assert!(!scratch.0.join(".exact/build/macos").exists());
    };
    let bound_path = r#"component App:
  state d = "M0 0L4 4"
  view:
    svg(width=24, height=24):
      path(d=d)
"#;
    let invalid = bound_path.replace("d=d", r#"d="M0 0Lbroken""#);
    let command = "exact check macos --strict";
    let check_refusals = |cmd| {
        check(cmd, refused, "points", "Use literal geometry");
        check(cmd, &invalid, "path", "Correct the path data");
    };
    check_refusals(command);
    if cfg!(target_os = "macos") {
        check_refusals("exact build macos --unsigned");
    }
    let literal = bound_path.replace("d=d", r#"d="M0 0L4 4", stroke=(d == "" ? "red" : "blue")"#);
    for (host, text) in [
        (command, bound_path),
        (command, literal.as_str()),
        ("exact check ios", bound_path),
    ] {
        let (out, _) = run(host, &[("app.contract", text.as_bytes())]);
        assert_eq!(out.exit_code, 0, "{host}: {:?}", out.findings);
    }
}

#[test]
fn macos_window_dimensions_are_manifest_findings() {
    for (width, height) in [(300, 300), (400, 200)] {
        let manifest = serde_json::json!({
            "app": {"id": "org.example.small", "name": "Probe"},
            "host": {"macos": {"window": {"width": width, "height": height}}}
        })
        .to_string();
        let files: Files = &[
            ("app.json", manifest.as_bytes()),
            (
                "app.contract",
                b"component App:\n  view:\n    text \"One\"\n",
            ),
        ];
        let (check, _) = run("exact check macos", files);
        assert_eq!(check.verdict, Verdict::Findings, "{check:?}");
        assert_eq!(check.exit_code, 1);
        assert_eq!(check.findings[0].id, "check.finding");
        let message = &check.findings[0].message;
        assert!(
            message.contains("host.macos.window minWidth/minHeight"),
            "{message}"
        );
        assert!(message.contains("fix app.json"));
        if cfg!(target_os = "macos") {
            let (build, scratch) = run("exact build macos --unsigned", files);
            assert_eq!(build.verdict, check.verdict, "{build:?}");
            assert_eq!(build.exit_code, 1);
            assert_eq!(build.findings[0].id, "check.finding");
            assert_eq!(&build.findings[0].message, message);
            assert!(!scratch.0.join(".exact/build/macos").exists());
        }
    }
}

#[test]
fn check_admits_video_controls_and_refuses_audio() {
    let app = br#"component App:
  state shown = false
  view:
    column:
      video src="https://media.example/clip.mp4" controls=shown width=320 height=180
      video src="https://media.example/clip.mp4" controls=false width=320 height=180
"#;
    let files: Files = &[("app.contract", app)];
    let (mac, _) = run("exact check macos", files);
    assert_eq!(mac.verdict, Verdict::Pass, "{:?}", mac.findings);
    let audio =
        b"component App:\n  view:\n    audio \"https://media.example/clip.mp3\" controls=true\n";
    let (refused, _) = run("exact check macos", &[("app.contract", audio)]);
    assert!(
        finding(&refused, "node.Audio").is_some(),
        "{:?}",
        refused.findings
    );
}
