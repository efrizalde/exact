use super::{finding, finding_sites, run};

#[test]
fn ios_suggests_one_svg_per_independent_series() {
    let chart = r##"component App:
  state paths = ["M0 0L10 10"]
  view:
    svg width=20 height=20 viewBox="0 0 20 20":
      for d in paths key=d:
        path d=d stroke="#127654" fill="none"
"##;
    let grouped = chart
        .replace("      for", "      g opacity=0.5:\n        for")
        .replace("        path", "          path");
    let repair = |source: &str| {
        let files = &[("app.contract", source.as_bytes())];
        let (check, _) = run("exact check ios --json", files);
        assert_eq!(check.exit_code, 1);
        let issue = finding(&check, "host.ios.vector").unwrap();
        assert!(issue.message.contains("`for` loop inside an SVG"));
        let json = serde_json::to_value(issue).unwrap();
        let fix = json["expected"].as_str().unwrap();
        assert_eq!(exact_cli::render::envelope(&check).matches(fix).count(), 1);
        let (plan, _) = run("exact build ios --sdk simulator --plan --json", files);
        assert_eq!(plan.exit_code, 0);
        assert_eq!(plan.result["stampable"], false);
        let blockers = plan.result["native_reasons"].as_array().unwrap();
        let svg = blockers
            .iter()
            .find(|r| r["kind"] == "svg_bake_refused")
            .unwrap();
        assert!(svg["detail"].as_str().unwrap().contains(fix), "{svg}");
        (fix.to_owned(), exact_cli::render::envelope(&plan))
    };
    let (fix, text) = repair(chart);
    assert!(fix.contains("stable series ID"), "{fix}");
    assert_eq!(text.matches(&fix).count(), 1, "{text}");
    let (_, example) = fix.split_once('\n').unwrap();
    assert!(example.contains("for s in series key=s.id:"));
    assert!(example.contains(r#"svg position="absolute" inset=0"#));
    let repaired = format!(
        r#"type Series = {{ id: string, d: string }}
component App:
  state series = [Series(id="sales", d="M0 0L10 10")]
  view:
{example}
"#
    );
    let (out, _) = run("exact check ios", &[("app.contract", repaired.as_bytes())]);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);

    let (original, text) = repair(&grouped);
    assert_eq!(
        original,
        "Choose SVG children with literal component arguments and constants."
    );
    assert!(!text.contains(example));
}

fn android_vectors(source: &str, accepted: bool) -> [exact_op::Envelope; 2] {
    let manifest = br#"{"app":{"name":"Chart","id":"org.example.chart"},"host":{"android":{}}}"#;
    let files = [("app.contract", source.as_bytes()), ("app.json", manifest)];
    let (check, scratch) = run("exact check android", &files);
    let (build, _) = run("exact build android --profile app-drop --plan", &files);
    let path = scratch.0.join("app.contract");
    let contract::PortCompiled::Ordinary(plan, map) = contract::CompileSession::new()
        .compile_path_ported_for_target(&path, "android")
        .unwrap()
    else {
        panic!("expected a drawing without a collection")
    };
    let baked = exact_vector::bake_android(&plan);
    assert_eq!(baked.is_ok(), accepted, "{:?}", baked.as_ref().err());
    assert_eq!(
        check.exit_code,
        i32::from(!accepted),
        "{:?}",
        check.findings
    );
    assert_eq!(build.exit_code, check.exit_code);
    assert_eq!(build.findings, check.findings);
    let (_, refused) =
        exact_vector::lower::lower_catalogue(&plan, None, exact_vector::Catalogue::Android);
    let findings = check
        .findings
        .iter()
        .filter(|f| f.actual.as_deref() == Some("host.android.vector"))
        .collect::<Vec<_>>();
    assert_eq!(findings.len(), refused.len());
    let reasons = refused
        .iter()
        .map(|r| format!("svg plan node {}: {}; {}", r.site, r.what, r.fix))
        .collect::<Vec<_>>();
    assert_eq!(baked.err().unwrap_or_default(), reasons.join("\n"));
    for (finding, issue) in findings.into_iter().zip(refused) {
        let site = issue.site as usize;
        assert!(finding.message.contains(&issue.what), "{finding:?}");
        assert_eq!(finding.expected.as_ref(), Some(&issue.fix));
        let span = if let Some(id) = issue.binding {
            let binding = plan.binding(id);
            map.binding_source(site, binding.kind, binding.id)
                .unwrap()
                .1
        } else {
            let (_, (start, _)) = map.node(site).unwrap();
            start
        };
        let (start, end) = contract::edits::span_byte_range(source, span).unwrap();
        let range = finding.range.as_ref().unwrap();
        assert_eq!(
            (&*range.file, range.start, range.end),
            ("app.contract", start, end)
        );
    }
    [check, build]
}

#[test]
fn android_checks_the_vector_corpus_with_the_packager() {
    android_vectors(
        include_str!("../../../vector/tests/corpus/app.contract"),
        true,
    );
    android_vectors(
        include_str!("../../../vector/tests/arguments/app.contract"),
        true,
    );
}

#[test]
fn android_locates_every_catalogue_refusal_even_when_engine_admission_fails() {
    android_vectors(
        include_str!("../../../vector/tests/refused/app.contract"),
        false,
    );
}

#[test]
fn android_bakes_the_circle_radius_but_reads_the_name_and_fill_from_state() {
    let source = r#"component App:
  state label = "Food"
  state radius = 10
  view:
    svg width=30 height=30 viewBox="0 0 30 30" aria-label=label:
      circle cx=15 cy=15 r=radius fill=(radius > 5 ? "red" : "blue")
"#;
    let [check, _] = android_vectors(source, false);
    let issue = finding(&check, "host.android.vector").unwrap();
    let range = issue.range.as_ref().unwrap();
    assert_eq!(&source[range.start..range.end], "r");
    assert!(issue.expected.as_deref().unwrap().contains("literal"));
    android_vectors(&source.replace("r=radius", "r=10"), true);
    let (ios, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}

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
    let key = "host.android.vector";
    for out in android_vectors(&source, false) {
        assert_eq!(finding_sites(&out, key), [("app.contract", 8)]);
        let issue = finding(&out, key).unwrap();
        let range = issue.range.as_ref().unwrap();
        assert_eq!(&source[range.start..range.end], "d");
        let fix = issue.expected.as_deref().unwrap();
        assert!(fix.contains("literal"));
        assert!(issue.message.contains("dynamic d") && issue.message.contains(fix));
        let text = exact_cli::render::envelope(&out);
        for entry in [issue.message.as_str(), fix, "app.contract:8:14"] {
            assert_eq!(text.matches(entry).count(), 1, "{text}");
        }
    }
    let literal = r##"path d="M10 90 L90 10" stroke=(up ? "#2255CC" : "red")"##;
    android_vectors(&app(literal), true);
    let mixed = app(&format!("{literal}\n        {bound}"));
    let [out, _] = android_vectors(&mixed, false);
    assert_eq!(finding_sites(&out, key), [("app.contract", 9)]);
    let (ios, _) = run("exact check ios", &[("app.contract", source.as_bytes())]);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}

#[test]
fn ios_svg_paint_refuses_a_system_role_token_and_accepts_an_explicit_pair() {
    let source = br#"component App:
  view:
    column background-color="surface.card":
      svg width=20 height=20 viewBox="0 0 20 20":
        rect width=20 height=20 fill="surface.card"
"#;
    let check = |value: &str| {
        let theme = format!("forma sample\n\ntheme\n  surface.card = {value}\n");
        run(
            "exact check ios --json",
            &[("app.contract", source), ("app.forma", theme.as_bytes())],
        )
        .0
    };
    let role = "-exact-secondary-grouped-background";
    let pair = "light-dark(#FFFFFF, #1C1C1E)";
    let fixed = check(pair);
    assert_eq!(fixed.exit_code, 0, "{:?}", fixed.findings);

    let report = check(role);
    assert_eq!(report.exit_code, 1);
    assert!(finding(&report, "theme.contextual").is_some());
    let key = "host.ios.vector";
    assert_eq!(finding_sites(&report, key), [("app.contract", 5)]);
    let issue = serde_json::to_value(finding(&report, key).unwrap()).unwrap();
    let message = issue["message"].as_str().unwrap();
    let fix = issue["expected"].as_str().unwrap();
    for detail in [
        "UIKit",
        "theme token",
        "surface.card",
        "SVG paint",
        "system role",
        role,
    ] {
        assert!(message.contains(detail), "{message}");
    }
    assert!(
        fix.contains("surface.card") && fix.contains(pair) && !fix.contains("or a theme token"),
        "{fix}"
    );
    let text = exact_cli::render::envelope(&report);
    for line in [message, fix] {
        assert_eq!(text.matches(line).count(), 1, "{text}");
    }
}
