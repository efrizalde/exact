use super::{finding, finding_sites, run};

#[test]
fn android_flags_a_bound_svg_path_at_its_d_before_packaging() {
    let app = |paths: &str| {
        format!(
            r#"component App:
  state up = false
  action flip:
    up = !up
  view:
    column padding=48:
      svg width=100 height=100 viewBox="0 0 100 100":
        {paths}
      button "Flip" press=flip
"#
        )
    };
    let bound =
        r##"path d=(up ? "M10 90 L90 10" : "M10 10 L90 90") stroke="#2255CC" stroke-width=4"##;
    let source = app(bound);
    let manifest = br#"{"app":{"name":"Line","id":"org.example.boundline"},"host":{"android":{}}}"#;
    let check = |command: &str, text: &str| {
        run(
            command,
            &[("app.contract", text.as_bytes()), ("app.json", manifest)],
        )
        .0
    };
    let plan = contract::compile(&source).unwrap();
    let refusal = exact_vector::bake(&plan).unwrap_err();
    let key = "host.android.vector";
    for command in [
        "exact check android",
        "exact build android --profile app-drop --plan",
    ] {
        let out = check(command, &source);
        assert_ne!(out.exit_code, 0, "{command}");
        assert_eq!(finding_sites(&out, key), [("app.contract", 8)]);
        let issue = finding(&out, key).unwrap();
        let range = issue.range.as_ref().unwrap();
        assert_eq!(&source[range.start..range.end], "d");
        let fix = issue.expected.as_deref().unwrap();
        assert!(
            fix.contains("literal") && refusal.contains(fix),
            "{refusal}"
        );
        assert!(issue.message.contains("dynamic d") && issue.message.contains(fix));
        let text = exact_cli::render::envelope(&out);
        for entry in [issue.message.as_str(), fix, "app.contract:8:14"] {
            assert_eq!(text.matches(entry).count(), 1, "{command}: {text}");
        }
    }
    let literal = r##"path d="M10 90 L90 10" stroke=(up ? "#2255CC" : "red")"##;
    let repaired = app(literal);
    exact_vector::bake(&contract::compile(&repaired).unwrap()).unwrap();
    let out = check("exact check android", &repaired);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
    let mixed = app(&format!("{literal}\n        {bound}"));
    let out = check("exact check android", &mixed);
    assert_eq!(finding_sites(&out, key), [("app.contract", 9)]);
    let (ios, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}
