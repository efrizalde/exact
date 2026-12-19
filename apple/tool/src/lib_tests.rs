use super::*;

#[test]
fn plain_label_styles_agree_in_per_app_and_stamped_hosts() {
    for (style, accepts_passive_view) in [
        (r#"visibility="hidden""#, false),
        (r#"user-select="none""#, true),
        (r#"outline-style="none""#, true),
        (r#"outline="none""#, true),
    ] {
        for (element, accepted) in [
            (r#"text "hello""#, true),
            ("view", accepts_passive_view),
            ("view tabindex=0", false),
        ] {
            let source = format!("component App:\n  view:\n    {element} {style}\n");
            let plan = contract::compile(&source).unwrap();
            let per_app = selection::style_refusals(&plan);
            let stamped = exact_apple_stamp::classify::uikit_style_refusals(&plan);
            assert_eq!(per_app.is_empty(), accepted, "{source}");
            assert_eq!(stamped, per_app, "{source}");
        }
    }
}

#[cfg(unix)]
#[test]
fn apple_tool_refusals_keep_the_status_and_both_streams() {
    use std::os::unix::process::ExitStatusExt;
    let output = |code| Output {
        status: std::process::ExitStatus::from_raw(code << 8),
        stdout: b" ready\n".to_vec(),
        stderr: b"FAIL: changed selection\n".to_vec(),
    };
    let args = ["spawn", "device", "probe"];
    assert_eq!(checked_output("simctl", &args, output(0)).unwrap(), "ready");
    let error = checked_output("simctl", &args, output(2)).unwrap_err();
    let Failure::Internal(message) = error else {
        panic!("expected a tool refusal, got {error}");
    };
    assert_eq!(
        message,
        "simctl spawn device probe refused (exit status: 2):\n ready\n\nFAIL: changed selection\n"
    );
}

#[test]
fn apple_tools_directory_replaces_only_xcrun_and_codesign() {
    let cwd = Path::new("/work");
    let tools = Some(OsStr::new("/opt/apple-tools"));
    for (program, expected) in [
        ("xcrun", "/opt/apple-tools/xcrun"),
        ("/usr/bin/codesign", "/opt/apple-tools/codesign"),
        ("cargo", "cargo"),
        ("/usr/bin/lipo", "/usr/bin/lipo"),
    ] {
        assert_eq!(
            tool_program(OsStr::new(program), tools, cwd),
            Path::new(expected)
        );
    }
    assert_eq!(
        tool_program(OsStr::new("xcrun"), Some(OsStr::new("bin")), cwd),
        Path::new("/work/bin/xcrun")
    );
    assert_eq!(
        tool_program(OsStr::new("xcrun"), None, cwd),
        Path::new("xcrun")
    );
}

/// Every Apple tool the build's own code runs goes through `tool_command`, so the override
/// reaches it; tests may run the system's.
#[test]
fn production_code_runs_apple_tools_only_through_tool_command() {
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.to_string_lossy().ends_with("_tests.rs")
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut bypasses = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        // A file's inline test module is test code.
        let production = text.split("#[cfg(test)]\nmod ").next().unwrap();
        for tool in ["xcrun", "codesign"] {
            for spelling in [
                format!("Command::new(\"{tool}\")"),
                format!("Command::new(\"/usr/bin/{tool}\")"),
            ] {
                if production.contains(&spelling) {
                    bypasses.push(format!("{}: {spelling}", file.display()));
                }
            }
        }
    }
    assert!(bypasses.is_empty(), "{bypasses:#?}");
}

#[cfg(target_os = "macos")]
const LIMIT_PROBE: &str = "EXACT_TEST_OPEN_FILE_LIMIT";

#[cfg(target_os = "macos")]
fn soft_open_file_limit() -> (libc::rlim_t, libc::rlim_t) {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) },
        0
    );
    (limit.rlim_cur, limit.rlim_max.min(10_240))
}

/// Runs one test of this binary again from a shell whose soft limit of open files is 256,
/// and requires that it ran and passed there.
#[cfg(target_os = "macos")]
fn passes_from_a_limit_of_256(test: &str) {
    let child = Command::new("/bin/sh")
        .args(["-c", "ulimit -S -n 256 && exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--test-threads=1"])
        .env(LIMIT_PROBE, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&child.stderr)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn tool_children_inherit_a_raised_open_file_limit() {
    if std::env::var_os(LIMIT_PROBE).is_none() {
        return passes_from_a_limit_of_256("tests::tool_children_inherit_a_raised_open_file_limit");
    }
    let (soft, target) = soft_open_file_limit();
    assert_eq!(soft, 256);
    let observed = run("/bin/sh", &strings(&["-c", "ulimit -n"])).unwrap();
    assert_eq!(
        observed.parse::<libc::rlim_t>().unwrap(),
        target,
        "child reported a soft open-file limit of {observed}"
    );
}

/// A carrier build starts Cargo from another crate, outside the tool's own child launcher.
#[cfg(target_os = "macos")]
#[test]
fn a_carrier_build_starts_under_a_raised_open_file_limit() {
    if std::env::var_os(LIMIT_PROBE).is_none() {
        return passes_from_a_limit_of_256(
            "tests::a_carrier_build_starts_under_a_raised_open_file_limit",
        );
    }
    let (soft, target) = soft_open_file_limit();
    assert_eq!(soft, 256);
    let missing = std::env::temp_dir().join("exact-no-such-app");
    assert!(crate::selection::drawing_worker(&missing, None).is_err());
    assert_eq!(soft_open_file_limit().0, target);
}

#[test]
fn failed_qualification_keeps_its_artifacts() {
    let evidence =
        serde_json::json!({"cases": [{"name": "url", "pass": false, "error": "no delivery"}]});
    let outcome = qualification_outcome(
        evidence.clone(),
        vec![Artifact {
            path: "tree.json".into(),
            revision: "sha256:test".into(),
            bytes: 19,
        }],
    );
    assert_eq!(outcome.result, evidence);
    assert_eq!(outcome.artifacts[0].bytes, 19);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].class, exact_diag::Class::Finding);
}

#[test]
fn a_tool_that_will_not_start_is_the_environment() {
    use exact_diag::Class::{Environment, Internal};
    let class = |result: Result<String>| result.unwrap_err().class();
    assert_eq!(class(run("exact-no-such-tool", &[])), Environment);
    assert_eq!(class(sdk_tool("/usr/bin/false", &[])), Environment);
    assert_eq!(class(run("/usr/bin/false", &[])), Internal);
}

#[test]
fn terminating_an_exited_process_is_done_and_a_refused_signal_is_not() {
    let refused = |message: &str| termination_result(Err(Failure::Internal(message.into())));
    assert!(termination_result(Ok(String::new())).is_ok());
    assert!(refused("kill: (42): No such process").is_ok());
    let error = refused("Operation not permitted").unwrap_err();
    assert!(matches!(error, Failure::Internal(message) if message == "Operation not permitted"));
}

#[test]
fn build_request_checks_the_plan_before_prebuilding() {
    const PREBUILD: &str = "catalogue preparation reached";
    fn prebuild_probe(_: bool) -> Result<PathBuf> {
        Err(PREBUILD.into())
    }

    let request = Request {
        verb: "build",
        host: Some("ios"),
        target: Some("hello".into()),
        flags: [
            ("simulator", true),
            ("development", false),
            ("reference", false),
        ]
        .into(),
        args: Default::default(),
        argv: Vec::new(),
        cwd: root(),
    };
    let refusing = root().join("apps/caltrain/app.contract");
    let accepted = root().join("apps/hello/app.contract");
    let refused = build_request_from(&request, &refusing, prebuild_probe);
    let [finding] = refused.findings.as_slice() else {
        panic!("{:?}", refused.findings);
    };
    assert!(
        finding
            .message
            .starts_with("iOS release cannot answer app-source calls from "),
        "{finding:?}"
    );
    let real = build_request_from(&request, &refusing, build::prepare_catalogue);
    assert_eq!(real.findings[0].message, finding.message);
    let staging = root().join(format!("target/build-admission-{}", std::process::id()));
    fs::create_dir(&staging).unwrap();
    fs::copy(
        accepted.with_file_name("app.json"),
        staging.join("app.json"),
    )
    .unwrap();
    let unsupported = staging.join("app.contract");
    fs::write(
        &unsupported,
        "component Hello\n  view\n    text \"Hello\" corner-shape=\"bevel\"\n",
    )
    .unwrap();
    let invalid = build_request_from(&request, &unsupported, prebuild_probe);
    assert_eq!(invalid.findings[0].class, exact_diag::Class::Finding);
    assert_eq!(invalid.findings[0].id, "apple.check-failed");
    assert_eq!(
        invalid.findings[0].message,
        "UIKit cannot present corner_shape on plan node 0; remove those styles or add their scene and applier translation"
    );

    let details = r#"component App:
  state expanded = false
  action show:
    expanded = true
  view:
    column:
      button "Show details" press=show
      if expanded:
        p testId="details":
          text "Details"
"#;
    fs::write(&unsupported, details).unwrap();
    let refused = build_request_from(&request, &unsupported, prebuild_probe);
    let [paragraph] = refused.findings.as_slice() else {
        panic!("{:?}", refused.findings);
    };
    assert_eq!(
        paragraph.actual.as_deref(),
        Some("host.ios.unpresented-role.paragraph"),
        "{paragraph:?}"
    );
    let site = paragraph.range.as_ref().unwrap();
    assert_eq!((site.line, site.column), (9, 9));
    assert_eq!(&details[site.start..site.end], "p");
    assert!(paragraph.expected.as_deref().unwrap().contains("`text`"));
    fs::write(&unsupported, details.replace("p testId", "text testId")).unwrap();
    let repaired = build_request_from(&request, &unsupported, prebuild_probe);
    assert_eq!(repaired.findings[0].message, PREBUILD);

    let frame = r#"component App:
  view:
    iframe "data:text/html,Hello" sandbox=""
"#;
    fs::write(&unsupported, frame).unwrap();
    let resident = build::resident::Resident::preflight("frame", &staging).unwrap_err();
    let plan = contract::compile(frame).unwrap();
    let issues = admit_ios_plan(&plan, &staging, false).unwrap_err();
    let [issue] = issues.as_slice() else {
        panic!("{issues:?}");
    };
    assert_eq!(issue.nodes, [exact_plan::NodesId(0)]);
    assert_eq!(issue.key.as_deref(), Some("host.ios.unpresented-iframe"));
    assert!(issue.message.contains("iframe"), "{issue:?}");
    assert_eq!(resident.to_string(), issue.message);
    let refused = build_request_from(&request, &unsupported, prebuild_probe);
    assert_eq!(refused.findings[0].id, "apple.check-failed");
    assert_eq!(refused.findings[0].message, issue.message);

    let menu = r#"component App:
  state picked = false
  action pick:
    picked = true
  view:
    column:
      button "Add" popovertarget="picker"
      column id="picker" popover="auto" role="menu":
        button "Photo" press=pick popovertarget="picker" popovertargetaction="hide"
"#;
    for source in [
        menu.to_owned(),
        menu.replace(
            "button \"Add\" popovertarget",
            "button \"Add\" press=pick contextmenu=pick contextPopover",
        ),
    ] {
        fs::write(&unsupported, source).unwrap();
        let resident = build::resident::Resident::preflight("picker", &staging).unwrap_err();
        assert!(resident.to_string().contains("popover"), "{resident}");
        let refused = build_request_from(&request, &unsupported, prebuild_probe);
        assert_eq!(refused.findings[0].id, "apple.check-failed");
        assert!(
            refused.findings[0].message.contains("popover"),
            "{:?}",
            refused.findings
        );
    }

    // Cross-platform styles (cursor, text-transform, box-shadow, content-visibility,
    // contain-intrinsic-height) must pass both UIKit and core-plan admission on iOS.
    let cross_platform = staging.join("app.contract");
    fs::write(
        &cross_platform,
        "component Hello:\n  view:\n    column cursor=\"pointer\" box-shadow=\"0 1px 3px rgba(0,0,0,0.08)\" content-visibility=\"auto\" contain-intrinsic-height=\"auto 320px\":\n      text \"Hello\" text-transform=\"uppercase\" user-select=\"none\" outline-style=\"none\"\n",
    )
    .unwrap();
    let admitted = build_request_from(&request, &cross_platform, prebuild_probe);
    let clipboard_app = staging.join("app.json");
    let source = "component App:\n  action copy:\n    copyText(\"diary entry\")\n  view:\n    button \"Copy\" press=copy\n";
    fs::write(&cross_platform, source).unwrap();
    fs::write(
        &clipboard_app,
        r#"{"app":{"id":"org.example.diary","name":"Diary"},"grants":["clipboard.read"]}"#,
    )
    .unwrap();
    let denied = build_request_from(&request, &cross_platform, prebuild_probe);
    assert!(
        denied
            .findings
            .iter()
            .any(|f| f.message.contains("clipboard.write")),
        "{:?}",
        denied.findings
    );
    fs::write(&cross_platform, source.replace(" press=copy", "")).unwrap();
    let unused = build_request_from(&request, &cross_platform, prebuild_probe);
    assert_eq!(
        unused.findings[0].message, PREBUILD,
        "{:?}",
        unused.findings
    );
    fs::remove_dir_all(staging).unwrap();
    assert_eq!(
        admitted.findings[0].message, PREBUILD,
        "cross-platform styles should reach prebuild: {:?}",
        admitted.findings
    );

    let prepared = build_request_from(&request, &accepted, prebuild_probe);
    assert_eq!(prepared.findings[0].message, PREBUILD);
}

#[path = "suspension_image_carrier_tests.rs"]
mod suspension_image_carrier;

#[path = "suspension_publication_tests.rs"]
mod suspension_publication;
#[path = "../../inputs/suspension_reply_fixture_tests.rs"]
mod suspension_reply_fixture;

#[cfg(unix)]
pub(crate) use std::os::unix::fs::symlink as link_directory;

#[cfg(windows)]
pub(crate) fn link_directory(
    target: impl AsRef<Path>,
    link: impl AsRef<Path>,
) -> std::io::Result<()> {
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "New-Item -ItemType Junction -Path $env:EXACT_TEST_LINK -Value $env:EXACT_TEST_TARGET -ErrorAction Stop | Out-Null"])
        .env("EXACT_TEST_LINK", link.as_ref())
        .env("EXACT_TEST_TARGET", target.as_ref())
        .output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}

use crate::sign::Signer;
use exact_apple_stamp::SdkTarget;

#[cfg(unix)]
#[test]
fn a_signer_is_explicit_then_rcodesign_on_the_path() {
    use crate::sign::{resolve, SIGNER_VARIABLE};
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let unusable = tmp.path().join("rcodesign");
    fs::write(&unusable, b"").unwrap();
    let rcodesign = bin.join("rcodesign");
    fs::write(&rcodesign, b"").unwrap();
    fs::set_permissions(&rcodesign, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths([tmp.path(), &bin]).unwrap();

    for program in [&unusable, &tmp.path().join("missing"), &bin] {
        let reason = resolve(Some(program.clone().into_os_string()), Some(&path)).unwrap_err();
        assert!(reason.contains(SIGNER_VARIABLE), "{reason}");
        assert!(reason.contains(&program.display().to_string()), "{reason}");
    }
    assert_eq!(
        resolve(None, Some(&path)).unwrap(),
        Signer::Rcodesign(rcodesign.clone())
    );
    let reason = resolve(None, Some(tmp.path().as_os_str())).unwrap_err();
    assert!(
        reason.contains(SIGNER_VARIABLE) && reason.contains("--unsigned"),
        "{reason}"
    );
    assert_eq!(
        resolve(Some(rcodesign.clone().into_os_string()), None).unwrap(),
        Signer::Rcodesign(rcodesign.clone())
    );
    let codesign = bin.join("codesign");
    fs::copy(rcodesign, &codesign).unwrap();
    assert_eq!(
        resolve(Some(codesign.clone().into_os_string()), Some(&path)).unwrap(),
        Signer::Codesign(codesign)
    );
}

#[test]
fn rcodesign_signs_where_codesign_takes_flags() {
    let bundle = Path::new("/build/App.app");
    let entitlements = Path::new("/build/entitlements.plist");
    let arguments = |signer: Signer, sdk: SdkTarget| {
        signer
            .command(sdk, bundle, entitlements)
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    let rcodesign = Signer::Rcodesign(std::path::PathBuf::from("/usr/local/bin/rcodesign"));
    assert_eq!(
        arguments(rcodesign.clone(), SdkTarget::Device),
        [
            "sign",
            "--entitlements-xml-file",
            "/build/entitlements.plist",
            "/build/App.app"
        ]
    );
    // The simulator reads its entitlements from the linker sections.
    assert_eq!(
        arguments(rcodesign, SdkTarget::Simulator),
        ["sign", "/build/App.app"]
    );
    assert_eq!(
        arguments(Signer::codesign(), SdkTarget::Device),
        [
            "--force",
            "--sign",
            "-",
            "--entitlements",
            "/build/entitlements.plist",
            "/build/App.app"
        ]
    );
}
