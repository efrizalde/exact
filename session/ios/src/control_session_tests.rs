//! Drives the shared control sequences through real UIKit input.
use crate::pool::Device;
use exact_apple_tool::simulator::{pin, simctl, Simulator, INVENTORY_ARGS};
use exact_apple_tool::{build, root, run, strings};
use exact_session_host::lease::Holder;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

#[path = "control_session_tests/outer_journal_tests.rs"]
mod outer_journal;

#[path = "control_session_tests/secure_fields_tests.rs"]
mod secure_fields;

fn launch_isolated(session: &str, app: &Path, out: &Path) -> Result<crate::Ios, String> {
    crate::Ios::launch_with_device(
        session,
        app,
        out,
        exact_session::CarrierStarts::default(),
        || crate::socket_path(session),
        |holder, identifier, stage| Device::lease_isolated(out, holder, identifier, stage),
    )
}

pub(super) fn resident_change_only_field_commits_on_blur() {
    use crate::Ios;
    use exact_session_host::{Answered, Host, Record, Verdict};

    let out = root().join(format!("target/resident-change-{}", std::process::id()));
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::copy(root().join("apps/hello/app.json"), app.join("app.json")).unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App
  state value = "A"
  state count = 0
  action finish(draft: string)
    value = draft
    count = count + 1
  view
    column
      input value=value change=finish testId="change" aria-label="Change"
      input readonly=false testId="other" aria-label="Other"
      text `${value}:${count}` testId="result"
"#,
    )
    .unwrap();
    let mut host = Ios::launch("core-change", &app, &out).unwrap();
    eprintln!(
        "core-change: executable {} bytes, bundle {} bytes",
        host.product.executable_bytes, host.product.bundle_bytes
    );
    assert!(matches!(
        host.send(Record::Open("/".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    let type_in = |host: &mut Ios, id: &str, value: &str| {
        let typed = host.send(Record::Type {
            test_id: id.into(),
            text: value.into(),
        });
        assert!(
            matches!(
                typed.result,
                Ok(Answered::Input {
                    verdict: Verdict::Accepted,
                    ..
                })
            ),
            "{typed:?}"
        );
    };
    let result = |host: &mut Ios| host.send(Record::Texts("result".into())).result.unwrap();
    type_in(&mut host, "change", "B");
    assert!(matches!(result(&mut host), Answered::Texts(texts) if texts == ["A:0"]));
    type_in(&mut host, "other", "blur");
    let settled = result(&mut host);
    assert!(
        matches!(&settled, Answered::Texts(texts) if texts == &["B:1"]),
        "{settled:?}"
    );
}

pub(super) fn resident_type_obeys_the_field_policy_before_mutating() {
    use crate::Ios;
    use exact_session_host::{Answered, Host, Record, Verdict};

    let out = root().join(format!("target/resident-policy-{}", std::process::id()));
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::copy(root().join("apps/hello/app.json"), app.join("app.json")).unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App
  view
    column
      input testId="unread" aria-label="Unread"
      input readonly=false testId="editable" aria-label="Editable"
"#,
    )
    .unwrap();
    let mut host = Ios::launch("field-policy", &app, &out).unwrap();
    for omit in [false, true] {
        if omit {
            host.seed = "field-ignores-policy".into();
            host.send(Record::Relaunch).result.unwrap();
        }
        assert!(matches!(
            host.send(Record::Open("/".into())).result,
            Ok(Answered::Opened(Ok(_)))
        ));
        let editor = |host: &mut Ios, name: &str| {
            let Answered::Texts(texts) = host.send(Record::Texts(name.into())).result.unwrap()
            else {
                panic!("the host did not report the mounted field");
            };
            texts
        };
        let before = editor(&mut host, "unread");
        assert!(before.iter().all(String::is_empty));
        let journal = host.journal.len();
        let typed = host.send(Record::Type {
            test_id: "unread".into(),
            text: "Changed".into(),
        });
        if omit {
            assert!(
                matches!(
                    typed.result,
                    Ok(Answered::Input {
                        verdict: Verdict::Accepted,
                        ..
                    })
                ),
                "{typed:?}"
            );
            assert_eq!(editor(&mut host, "unread"), ["Changed"]);
        } else {
            let error = typed.result.unwrap_err();
            assert!(error.message.contains("editable field"), "{error:?}");
            assert_eq!(editor(&mut host, "unread"), before);
            assert_eq!(host.journal.len(), journal);
            let editable = host.send(Record::Type {
                test_id: "editable".into(),
                text: "Allowed".into(),
            });
            assert!(matches!(
                editable.result,
                Ok(Answered::Input {
                    verdict: Verdict::Accepted,
                    ..
                })
            ));
            assert_eq!(editor(&mut host, "editable"), ["Allowed"]);
        }
    }
}

pub(super) fn resident_type_preserves_readonly_marked_text() {
    use crate::Ios;
    use exact_session_host::{Answered, Host, Record};

    let out = root().join(format!(
        "target/resident-composition-{}",
        std::process::id()
    ));
    let app = out.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::copy(root().join("apps/hello/app.json"), app.join("app.json")).unwrap();
    fs::write(
        app.join("app.contract"),
        r#"component App
  state locked = false
  action lock
    locked = true
  view
    column
      input readonly=locked testId="composing" aria-label="Composing"
      button "Lock" press=lock testId="lock"
      text (locked ? "Locked" : "Editable") testId="policy"
"#,
    )
    .unwrap();
    let mut host = Ios::launch("field-composition", &app, &out).unwrap();
    let replace = |host: &mut Ios, text: &str| {
        host.send(Record::Type {
            test_id: "composing".into(),
            text: text.into(),
        })
    };
    let read = |host: &mut Ios, id: &str| {
        let Answered::Texts(texts) = host.send(Record::Texts(id.into())).result.unwrap() else {
            panic!("the resident did not report the mounted text");
        };
        texts
    };
    for (seed, bypass) in [
        ("field-holds-composition", false),
        ("field-holds-composition-ignores-policy", true),
    ] {
        host.seed = seed.into();
        host.send(Record::Relaunch).result.unwrap();
        assert!(matches!(
            host.send(Record::Open("/".into())).result,
            Ok(Answered::Opened(Ok(_)))
        ));
        replace(&mut host, "Marked").result.unwrap();
        assert_eq!(read(&mut host, "composing"), ["Marked"]);
        host.send(Record::Press("lock".into())).result.unwrap();
        assert_eq!(read(&mut host, "policy"), ["Locked"]);
        assert_eq!(read(&mut host, "composing"), ["Marked"]);
        let journal = host.journal.len();
        let answer = replace(&mut host, "Overwrite");
        let after = read(&mut host, "composing");
        if bypass {
            assert!(answer.result.is_ok(), "{answer:?}");
            assert_eq!(
                after,
                ["Overwrite"],
                "the seed must replace the marked value"
            );
        } else {
            assert!(
                matches!(&answer.result, Err(error) if error.message.contains("editable field"))
                    && after == ["Marked"]
                    && host.journal.len() == journal,
                "resident type during readonly composition: {answer:?}, editor {after:?}"
            );
        }
    }
}

fn control_test_command(test: &str, developer: &str) -> Result<Command, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = Command::new(executable);
    command
        .args(["--include-ignored", "--exact", "--show-output"])
        .args(["--color", "never"])
        .arg(format!("control_session_tests::{test}"))
        .env("DEVELOPER_DIR", developer);
    Ok(command)
}

fn control_developer_directory(test: &str) -> Result<Option<String>, String> {
    if let Ok(developer) = std::env::var("DEVELOPER_DIR") {
        if !developer.is_empty() {
            return Ok(Some(developer));
        }
    }
    let xcodebuild =
        run("xcrun", &strings(&["--find", "xcodebuild"])).map_err(|error| error.to_string())?;
    let developer = Path::new(&xcodebuild)
        .ancestors()
        .nth(3)
        .and_then(Path::to_str)
        .ok_or("xcrun returned no developer directory; set DEVELOPER_DIR")?;
    // Start the row with the resolved environment so tool libraries and their own
    // subprocesses inherit it without mutating the test harness's environment.
    let output = control_test_command(test, developer)?
        .output()
        .map_err(|error| format!("cannot restart the control check with DEVELOPER_DIR: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let name = format!("control_session_tests::{test}");
    if !output.status.success() {
        return Err(format!(
            "the restarted control check {name} refused ({}):\n{stdout}\n{stderr}",
            output.status
        ));
    }
    let success = format!("test {name} ... ok");
    if !stdout.lines().any(|line| line == success) {
        return Err(format!(
            "the restarted control check did not run {name}:\n{stdout}\n{stderr}"
        ));
    }
    print!("{stdout}");
    eprint!("{stderr}");
    Ok(None)
}

pub(super) fn xcode_command(
    developer: &str,
    project: &Path,
    derived: &Path,
    destination: &str,
    action: &str,
) -> Result<Command, String> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let tools = Path::new(developer).join("usr/bin");
    // Xcode's diagnostic subprocess can look up simctl with DEVELOPER_DIR unset.
    let path =
        std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(&inherited)))
            .map_err(|error| format!("cannot add the selected developer tools to PATH: {error}"))?;
    let mut command = Command::new("xcodebuild");
    command.env("DEVELOPER_DIR", developer);
    command.env("PATH", path);
    command.current_dir(root()).args([
        "-project",
        project.to_str().unwrap(),
        "-scheme",
        "Observe",
        "-derivedDataPath",
        derived.to_str().unwrap(),
        "-jobs",
        "6",
        "-parallel-testing-enabled",
        "NO",
        "ARCHS=arm64",
        "CODE_SIGNING_ALLOWED=NO",
        "-destination",
        destination,
        action,
    ]);
    Ok(command)
}

pub(super) fn xcode(mut command: Command) -> Result<String, String> {
    let output = command.output().map_err(|error| {
        format!("cannot start {command:?}: {error}; check the Xcode installation")
    })?;
    if !output.status.success() {
        return Err(format!(
            "{command:?} refused ({}):\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

#[test]
fn xcodebuild_inherits_resolved_developer_directory() {
    let developer = "/Test Xcode.app/Contents/Developer";
    let command = xcode_command(
        developer,
        Path::new("Observe.xcodeproj"),
        Path::new("Derived"),
        "generic/platform=iOS Simulator",
        "build-for-testing",
    )
    .unwrap();
    assert!(
        command.get_envs().any(|(key, value)| {
            key == "DEVELOPER_DIR" && value == Some(std::ffi::OsStr::new(developer))
        }),
        "xcodebuild must receive the resolved DEVELOPER_DIR"
    );
    let tools = command
        .get_envs()
        .find(|(key, _)| *key == "PATH")
        .and_then(|(_, value)| value)
        .and_then(|path| std::env::split_paths(path).next());
    assert_eq!(tools, Some(Path::new(developer).join("usr/bin")));
}

#[cfg(target_os = "macos")]
#[test]
fn control_row_passes_the_directory_to_a_non_xcodebuild_child() {
    const PROBE: &str = "EXACT_CONTROL_DEVELOPER_PROBE";
    const TEST: &str = "control_row_passes_the_directory_to_a_non_xcodebuild_child";
    if let Ok(probe) = std::env::var(PROBE) {
        let test = if probe == "missing-test" {
            "missing_control_child"
        } else {
            TEST
        };
        if let Some(developer) = control_developer_directory(test).unwrap() {
            let child = run("/usr/bin/printenv", &strings(&["DEVELOPER_DIR"]));
            assert_eq!(child.as_deref().ok(), Some(developer.as_str()), "{child:?}");
            assert!(
                Path::new(&developer).join("usr/bin/xcodebuild").is_file(),
                "{developer}"
            );
        }
        return;
    }
    let probe = |value| {
        let mut command = control_test_command(TEST, "").unwrap();
        command.env_remove("DEVELOPER_DIR").env(PROBE, value);
        command.output().unwrap()
    };
    let control = probe("control");
    assert!(control.status.success(), "{control:?}");
    let seed = probe("missing-test");
    assert!(
        !seed.status.success(),
        "the missing child test seed escaped: {seed:?}"
    );
    assert!(
        String::from_utf8_lossy(&seed.stdout)
            .contains("did not run control_session_tests::missing_control_child"),
        "{seed:?}"
    );
}

const KEYBOARDS: [&str; 3] = [
    "en_US@sw=QWERTY;hw=Automatic",
    "ja_JP-Kana@sw=Kana;hw=Automatic",
    "ja_JP-Romaji@sw=QWERTY-Japanese;hw=Automatic",
];

fn keyboard_defaults(
    id: &str,
    operation: &str,
    values: &[&str],
) -> exact_apple_tool::Result<String> {
    simctl(
        &[
            &[
                "spawn",
                id,
                "defaults",
                operation,
                "NSGlobalDomain",
                "AppleKeyboards",
            ][..],
            values,
        ]
        .concat(),
    )
}

fn missing_keyboard_list(error: &str) -> bool {
    error.lines().any(|line| {
        line.trim()
            == "The domain/default pair of (kCFPreferencesAnyApplication, AppleKeyboards) does not exist"
    })
}

fn read_keyboard_list(id: &str) -> Result<Option<Vec<String>>, String> {
    let text = match keyboard_defaults(id, "read", &[]) {
        Ok(text) => text,
        Err(error) if missing_keyboard_list(&error.to_string()) => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let mut plutil = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "--", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("start plutil to read AppleKeyboards: {error}"))?;
    let input = plutil.stdin.take().unwrap().write_all(text.as_bytes());
    let converted = plutil
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    input.map_err(|error| format!("send AppleKeyboards to plutil: {error}"))?;
    if !converted.status.success() {
        return Err(format!(
            "parse AppleKeyboards as a property list: {}{}",
            String::from_utf8_lossy(&converted.stdout),
            String::from_utf8_lossy(&converted.stderr)
        ));
    }
    serde_json::from_slice(&converted.stdout)
        .map(Some)
        .map_err(|error| format!("AppleKeyboards must be an array of strings: {error}"))
}

fn write_keyboard_list(id: &str, entries: &[&str]) -> exact_apple_tool::Result<String> {
    keyboard_defaults(id, "write", &[&["-array"][..], entries].concat())
}

fn set_keyboard_list(id: &str, entries: Option<&[&str]>) -> Result<(), String> {
    match entries {
        Some(entries) => write_keyboard_list(id, entries),
        None if read_keyboard_list(id)?.is_some() => keyboard_defaults(id, "delete", &[]),
        None => return Ok(()),
    }
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn preserving_keyboard_list<T>(
    id: &str,
    test: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let previous = read_keyboard_list(id)?;
    let result = test();
    let entries = previous
        .as_ref()
        .map(|list| list.iter().map(String::as_str).collect::<Vec<_>>());
    let restore = set_keyboard_list(id, entries.as_deref());
    match (result, restore) {
        (result, Ok(())) => result,
        (Ok(_), Err(error)) => Err(format!("restore simulator keyboard preferences: {error}")),
        (Err(test), Err(error)) => Err(format!(
            "{test}\nrestore simulator keyboard preferences: {error}"
        )),
    }
}

fn with_test_keyboards<T>(id: &str, test: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    preserving_keyboard_list(id, || {
        // Preferences cannot load its Keyboard pane on every simulator runtime.
        set_keyboard_list(id, Some(&KEYBOARDS))?;
        test()
    })
}

fn check_keyboard_preferences(id: &str) -> Result<(), String> {
    const ORIGINAL: [&str; 2] = ["fr_FR@sw=AZERTY;hw=Automatic", KEYBOARDS[0]];
    const REFUSAL: &str = "the test refused after reading the installed list";
    let observe = || -> Result<(), String> {
        let installed = read_keyboard_list(id)?;
        if installed.as_ref().is_some_and(|list| list == &KEYBOARDS) {
            Ok(())
        } else {
            Err(format!(
                "expected the installed keyboard array, found {installed:?}"
            ))
        }
    };
    preserving_keyboard_list(id, || {
        for start in [None, Some(ORIGINAL.as_slice())] {
            set_keyboard_list(id, start)?;
            let expected = start.map(|list| list.iter().map(|&entry| entry.to_owned()).collect());
            let restored = |after| {
                let found = read_keyboard_list(id)?;
                if found == expected {
                    Ok(())
                } else {
                    Err(format!(
                        "AppleKeyboards after {after}: expected {expected:?}, found {found:?}"
                    ))
                }
            };
            restored("setup")?;
            with_test_keyboards(id, observe)?;
            restored("success")?;
            let refused = with_test_keyboards(id, || {
                observe()?;
                Err::<(), _>(REFUSAL.to_owned())
            });
            if refused.as_ref().err().map(String::as_str) != Some(REFUSAL) {
                return Err(format!(
                    "expected the observation to refuse, got {refused:?}"
                ));
            }
            restored("refusal")?;
            eprintln!("restored {expected:?} after a passing and a refused observation");
        }
        Ok(())
    })
}

#[test]
fn missing_simulator_tools_stop_the_row_before_building() {
    // Neither path can be a directory. The diagnostic tells us which one ran first.
    let file = std::env::current_exe().unwrap();
    let output = control_test_command("native_control_sequences", "/Test Xcode")
        .unwrap()
        .env_remove("EXACT_TEST_BOOTED_SIMULATOR")
        .env("EXACT_APPLE_TOOLS", &file)
        .env("EXACT_HOURLY_PRODUCTS", &file)
        .output()
        .unwrap();
    let report = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
    assert!(!output.status.success(), "{report}");
    assert!(report.contains("cannot start simctl list"), "{report}");
}

#[test]
fn keyboard_preflight_retries_boot_on_the_same_device() {
    let mut watches = Vec::new();
    let result = keyboard_bootstatus("owned-device", |args| {
        watches.push(args.map(str::to_owned));
        if watches.len() == 1 {
            Err(exact_apple_tool::Failure::environment(
                "simctl bootstatus owned-device -b exceeded its 90s deadline",
            ))
        } else {
            Ok(String::new())
        }
    });
    assert_eq!(watches, [["bootstatus", "owned-device", "-b"]; 2]);
    result.unwrap();

    let mut watches = 0;
    let error = keyboard_bootstatus("owned-device", |_| {
        watches += 1;
        Err(exact_apple_tool::Failure::environment("seeded timeout"))
    })
    .unwrap_err();
    assert_eq!(watches, 2);
    assert!(
        error.contains("native-controls keyboard precondition"),
        "{error}"
    );
    assert!(error.contains("owned-device"), "{error}");
}

fn keyboard_bootstatus(
    id: &str,
    mut wait: impl FnMut([&str; 3]) -> exact_apple_tool::Result<String>,
) -> Result<(), String> {
    let mut watch = || wait(["bootstatus", id, "-b"]);
    let result = match watch() {
        Err(exact_apple_tool::Failure::Environment(first)) => {
            eprintln!("{first}; continuing bootstatus on the same simulator");
            watch().map_err(|second| format!("{first}; {second}"))
        }
        result => result.map_err(|error| error.to_string()),
    };
    result
        .map(drop)
        .map_err(|error| format!("native-controls keyboard precondition: boot {id}: {error}"))
}

fn observe(developer: &str) -> Result<(Value, Vec<Value>), Box<dyn std::error::Error>> {
    if std::env::var_os("EXACT_TEST_BOOTED_SIMULATOR").is_some() {
        return Err(
            "native-controls keyboard setup requires an owned simulator; unset EXACT_TEST_BOOTED_SIMULATOR"
                .into(),
        );
    }
    // Check the runtime before either build, without leasing a device during compilation.
    let precondition = |error| format!("native-controls keyboard precondition: {error}");
    simctl(INVENTORY_ARGS)
        .and_then(|list| pin().validate(&list))
        .map_err(precondition)?;
    let root = root();
    let fixture = root.join("apple/tool/tests/control_session");
    let base = std::env::var_os("EXACT_HOURLY_PRODUCTS")
        .map(Into::into)
        .unwrap_or_else(|| root.join("target"));
    let scratch = base.join("native-control-observer");
    let source = scratch.join("fixture");
    fs::create_dir_all(&source)?;
    fs::copy(root.join("apps/hello/app.json"), source.join("app.json"))?;
    let script = fixture.join("fixtures.mjs");
    let args = [script.to_str().unwrap(), source.to_str().unwrap()];
    run("bun", &strings(&args)).map_err(|e| e.to_string())?;
    let project = scratch.join("Observe.xcodeproj");
    let scheme = "xcshareddata/xcschemes/Observe.xcscheme";
    fs::create_dir_all(project.join(scheme).parent().unwrap())?;
    let template = root.join("apple/tool/tests/dialog_access/Observe.xcodeproj");
    for file in ["project.pbxproj", scheme] {
        fs::copy(template.join(file), project.join(file))?;
    }
    let mut swift = fs::read(fixture.join("Observe.swift"))?;
    swift.extend(fs::read(source.join("cases.swift"))?);
    fs::write(scratch.join("Observe.swift"), swift)?;
    let derived = scratch.join("Derived");
    let command =
        |target: &str, action: &str| xcode_command(developer, &project, &derived, target, action);
    let simulator = "generic/platform=iOS Simulator";
    xcode(command(simulator, "build-for-testing")?)?;

    build::prebuild(true).map_err(|e| e.to_string())?;
    let publish = |development| {
        build::build_app_from(
            build::Options {
                reference: false,
                simulator: true,
                development,
            },
            "native-controls",
            &source.join("app.contract"),
        )
        .map_err(|error| error.to_string())
    };
    let release = publish(false)?;
    let development = publish(true)?;
    let mut device =
        Simulator::named_for_automation(&format!("native-controls-{}", std::process::id()))
            .map_err(precondition)?;
    let report = (|| {
        // Wait for migration on this device before writing keyboard preferences.
        keyboard_bootstatus(&device.id, |args| simctl(&args))?;
        let setup_error = |error| format!("native-controls keyboard precondition: {error}");
        check_keyboard_preferences(&device.id).map_err(setup_error)?;
        device.install(&release)?;
        device.install(&development)?;
        const KEYBOARD_CHECK: &str = "Observe/ControlSession/testInstalledKeyboards";
        let destination = format!("id={}", device.id);
        let run_tests = || command(&destination, "test-without-building");
        let check_keyboards = || {
            let mut command = run_tests()?;
            command.args([
                &format!("-only-testing:{KEYBOARD_CHECK}"),
                "-test-timeouts-enabled",
                "YES",
                "-maximum-test-execution-time-allowance",
                "90",
            ]);
            let report = xcode(command)?;
            let witnesses = report
                .lines()
                .filter(|line| *line == "CONTROL-KEYBOARDS english kana romaji")
                .count();
            if witnesses != 1 {
                return Err(format!(
                    "XCTest reported the installed layouts {witnesses} times, expected once"
                ));
            }
            Ok(())
        };
        let started = std::time::Instant::now();
        preserving_keyboard_list(&device.id, || {
            set_keyboard_list(&device.id, Some(&KEYBOARDS[..1]))?;
            let seed = check_keyboards();
            let refused = seed.as_ref().is_err_and(|error| {
                error.lines().any(|line| line.ends_with(
                    "native-controls keyboard precondition: expected english kana romaji; observed english",
                ))
            });
            if !refused {
                return Err(format!("keyboard seed did not refuse the missing layouts: {seed:?}"));
            }
            Ok(())
        })
        .map_err(setup_error)?;
        eprintln!(
            "English-only keyboard seed refused in {:?}",
            started.elapsed()
        );
        with_test_keyboards(&device.id, || {
            let started = std::time::Instant::now();
            check_keyboards().map_err(setup_error)?;
            eprintln!(
                "English, kana and romaji observed in {:?}",
                started.elapsed()
            );
            let mut test = run_tests()?;
            test.arg(format!("-skip-testing:{KEYBOARD_CHECK}"));
            xcode(test)
        })
    })();
    let returned = device.delete();
    let report = report?;
    returned.map_err(|error| error.to_string())?;
    for witness in report
        .lines()
        .filter_map(|line| line.strip_prefix("CONTROL-READERS "))
    {
        eprintln!("{witness}");
    }
    let observations = report
        .lines()
        .filter_map(|line| line.strip_prefix("CONTROL-CENSUS "))
        .map(serde_json::from_str)
        .collect::<Result<Vec<_>, _>>()?;
    let census = serde_json::from_slice(&fs::read(source.join("census.json"))?)?;
    Ok((census, observations))
}

#[test]
#[ignore = "drives both native publications with XCTest on an owned simulator"]
fn native_control_sequences() {
    let Some(developer) = control_developer_directory("native_control_sequences").unwrap() else {
        return;
    };
    let (census, mut observed) = observe(&developer).unwrap_or_else(|error| panic!("{error}"));
    let seeds = observed
        .extract_if(.., |row| {
            row["flavor"] != "release" && row["flavor"] != "development"
        })
        .collect::<Vec<_>>();
    if let Some(path) = std::env::var_os("EXACT_NATIVE_CONTROL_CENSUS") {
        let report = json!({ "classification": census, "observations": observed, "seeds": seeds });
        fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    let [seed, composition, policy] = seeds.as_slice() else {
        panic!("the three seeds produced {} observations", seeds.len());
    };
    assert_eq!(policy["flavor"], "field-ignores-policy");
    assert_eq!(policy["id"], "end-unread-text");
    let policy_steps = policy["steps"].as_array().unwrap();
    assert!(
        policy_steps.iter().any(|step| {
            step["kind"] == "type"
                && step["host"] != step["expectedHost"]
                && step["app"] == step["expectedApp"]
        }),
        "the policy seed leaves an edit in a readonly field: {policy}"
    );
    eprintln!("field policy seed refused: the editor accepted readonly input");
    assert_eq!(seed["flavor"], "field-keeps-rejected");
    let seed_steps = seed["steps"].as_array().unwrap();
    let (edit, preceding) = seed_steps.split_last().unwrap();
    assert!(
        preceding.iter().all(|step| step["agrees"] == true),
        "{seed}"
    );
    assert!(
        edit["kind"] == "type"
            && edit["host"] != edit["expectedHost"]
            && edit["app"] == edit["expectedApp"],
        "the seed must leave a rejected edit in the editor: {seed}"
    );
    eprintln!("rejected edit seed refused at type: {}", edit["host"]);

    assert_eq!(composition["flavor"], "field-repeats-composition-end");
    assert_eq!(composition["id"], "ime-cancel-heard");
    let steps = composition["steps"].as_array().unwrap();
    let (end, preceding) = steps.split_last().unwrap();
    assert!(
        preceding.iter().all(|step| step["agrees"] == true),
        "{composition}"
    );
    assert!(
        end["kind"] == "abandon"
            && end["agrees"] == false
            && end["host"] == end["expectedHost"]
            && end["expectedApp"] == "Read | t=A | n=0 | t_input_n=2 | t_input_v=A"
            && end["app"] == "Read | t=A | n=0 | t_input_n=3 | t_input_v=A",
        "the composition seed must repeat the cancellation: {composition}"
    );
    eprintln!("composition seed refused at cancellation: {}", end["app"]);
    eprintln!(
        "seed refused: field-repeats-composition-end :: {}",
        end["app"]
    );

    let driven = census
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["status"] == "driven");
    let mut failures = Vec::new();
    let mut expected = 0;
    let mut matched = 0;
    let mut checkpoints = 0;
    for row in driven {
        let id = row["id"].as_str().unwrap();
        for flavor in ["release", "development"] {
            expected += 1;
            let hits: Vec<_> = observed
                .iter()
                .filter(|w| w["id"] == id && w["flavor"] == flavor)
                .collect();
            let [hit] = hits.as_slice() else {
                panic!(
                    "{flavor} {id} produced {} observations, expected 1",
                    hits.len()
                );
            };
            let steps = hit["steps"].as_array().unwrap();
            assert!(!steps.is_empty(), "{hit}");
            checkpoints += steps.len();
            let before = failures.len();
            for (index, step) in control_mismatches(steps) {
                failures.push(format!("{flavor} {id} at {index}: {step}"));
            }
            if failures.len() == before {
                matched += 1;
            }
        }
    }
    assert_eq!(expected, 72, "sequence and publication pairs");
    assert_eq!(observed.len(), expected, "unexpected sequence observations");
    eprintln!(
        "{matched}/{expected} sequence and publication pairs agree across {checkpoints} checkpoints; {} unexpected mismatches",
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn control_mismatches(steps: &[Value]) -> impl Iterator<Item = (usize, &Value)> {
    steps.iter().enumerate().filter(|(_, step)| {
        step["host"] != step["expectedHost"] || step["app"] != step["expectedApp"]
    })
}

#[test]
fn control_census_reports_every_disagreement_even_after_an_editor_only_difference() {
    let steps = [
        json!({"kind":"type", "host":{"t":"B"}, "expectedHost":{"t":"B"}, "app":"Read | t=A | n=0 | t_change_n=0 | t_change_v=", "expectedApp":"Read | t=A | n=0 | t_change_n=0 | t_change_v="}),
        json!({"kind":"turn", "host":{"t":"B"}, "expectedHost":{"t":"X"}, "app":"Read | t=X | n=0 | t_change_n=0 | t_change_v=", "expectedApp":"Read | t=X | n=0 | t_change_n=0 | t_change_v="}),
        json!({"kind":"blur", "host":{"t":"B"}, "expectedHost":{"t":"X"}, "app":"Read | t=B | n=0 | t_change_n=1 | t_change_v=B", "expectedApp":"Read | t=X | n=0 | t_change_n=0 | t_change_v="}),
    ];
    assert_eq!(
        control_mismatches(&steps)
            .map(|(index, _)| index)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

fn field_work_exceeds_bound(counts: [u64; 4], queue_questions: u64, marked: bool) -> bool {
    counts != [0; 4] || (marked && queue_questions != 0)
}

#[test]
fn marked_field_bound_refuses_queue_questions_without_other_work() {
    assert!(field_work_exceeds_bound([0; 4], 1, true));
    assert!(!field_work_exceeds_bound([0; 4], 0, true));
    assert!(!field_work_exceeds_bound([0; 4], 1, false));
    assert!(field_work_exceeds_bound([8, 0, 0, 0], 8, true));
    assert!(field_work_exceeds_bound([64, 0, 0, 0], 64, true));
}

fn retained_field_seed_grows(small: [u64; 2], large: [u64; 2]) -> bool {
    small
        .into_iter()
        .zip(large)
        .all(|(small, large)| large > small)
}

#[test]
fn retained_field_seed_refuses_size_independent_work() {
    let flat = [64, 64];
    assert!(field_work_exceeds_bound([flat[0], 0, 0, 0], flat[1], true));
    assert!(!retained_field_seed_grows(flat, flat));
    assert!(!retained_field_seed_grows([16, 16], [128, 16]));
    assert!(!retained_field_seed_grows([16, 16], [16, 128]));
    assert!(retained_field_seed_grows([16, 16], [128, 128]));
}

#[test]
#[ignore = "measures settlement work on pooled UIKit publications"]
fn unrelated_turns_skip_pending_fields() {
    use std::time::{Duration, Instant};

    if control_developer_directory("unrelated_turns_skip_pending_fields")
        .unwrap()
        .is_none()
    {
        return;
    }
    let repo = root();
    let base = std::env::var_os("EXACT_HOURLY_PRODUCTS")
        .map(Into::into)
        .unwrap_or_else(|| repo.join("target"));
    let source = base.join("native-control-work");
    fs::create_dir_all(&source).unwrap();
    fs::copy(repo.join("apps/hello/app.json"), source.join("app.json")).unwrap();
    build::prebuild(true).unwrap();
    let steps = [
        json!({"probe-field-writes":"yes", "compose-undelivered":"marked", "press":"Replace"}),
        json!({"press":"Other"}),
        json!({"unmark":"yes"}),
        json!({"edits":"a", "buffer-before-ack":"ab"}),
        json!({"press":"Other"}),
        json!({"edits":"ab"}),
    ];
    let mut failures = Vec::new();
    for tabs in [false, true] {
        let mut seed_work = [[None; 2]; 2];
        for (size, count) in [8, 64].into_iter().enumerate() {
            let mut text = "routes nav\n  tab home \"/\"\n".to_owned();
            if tabs {
                text.push_str("  tab away \"/away\"\n");
            }
            text.push_str(include_str!(
                "../../../apple/tool/tests/navigation/field_turn.contract"
            ));
            for index in 1..count {
                text.push_str(&format!(
                    "              input value=\"Other\" aria-label=\"Field {index}\"\n"
                ));
            }
            let path = source.join("app.contract");
            fs::write(&path, text).unwrap();
            for development in [false, true] {
                let product = build::build_app_from(
                    build::Options {
                        simulator: true,
                        development,
                        reference: false,
                    },
                    "native-control-work",
                    &path,
                )
                .unwrap();
                fs::write(
                    product.bundle.join("walk.json"),
                    serde_json::to_vec(&steps).unwrap(),
                )
                .unwrap();
                run(
                    "/usr/bin/codesign",
                    &strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
                )
                .unwrap();
                let holder = Holder::current("native-control-work", &source).unwrap();
                let mut device =
                    Device::lease(holder, &product.identifier, false, |_| Ok(())).unwrap();
                device.install(&product).unwrap();
                let documents = device.documents(&product).unwrap();
                let seeds: &[&str] = match (development, tabs, count) {
                    (true, false, 8) => &["", "field-extra-work", "field-drops-postponed"],
                    (true, _, _) => &["", "field-extra-work"],
                    _ => &[""],
                };
                for &seed in seeds {
                    let name = format!("work-{count}-{tabs}-{development}-{seed}.json");
                    let pid = device
                        .start(
                            &product,
                            &[
                                "--tree",
                                &name,
                                "--navigation-walk",
                                "walk.json",
                                "--applier-seed",
                                seed,
                            ],
                        )
                        .unwrap();
                    let mut last = Value::Null;
                    for index in 0..=steps.len() {
                        let checkpoint = if index == steps.len() {
                            name.clone()
                        } else {
                            format!("{name}.{index}")
                        };
                        let started = Instant::now();
                        let bytes = loop {
                            match fs::read(documents.join(&checkpoint)) {
                                Ok(bytes) => break bytes,
                                Err(e)
                                    if e.kind() == std::io::ErrorKind::NotFound
                                        && started.elapsed() < Duration::from_secs(30) =>
                                {
                                    std::thread::sleep(Duration::from_millis(20));
                                }
                                Err(e) => {
                                    panic!("UIKit did not write checkpoint {checkpoint}: {e}")
                                }
                            }
                        };
                        last = serde_json::from_slice(&bytes).unwrap();
                        assert_eq!(last["walk"].as_array().unwrap().len(), index + 1, "{last}");
                        if index != steps.len() {
                            fs::write(documents.join(format!("{checkpoint}.advance")), b"")
                                .unwrap();
                        }
                    }
                    device.stop(pid).unwrap();
                    let walk = last["walk"].as_array().unwrap();
                    let shown = |index: usize, label: &str| {
                        walk[index]["labels"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|row| row["shown"] == true && row["text"] == label)
                    };
                    let prefix = format!(
                        "{count} fields tabs={tabs} development={development} seed={seed:?}"
                    );
                    assert_eq!(walk[1]["retainedFields"], count, "{prefix}");
                    if seed == "field-drops-postponed" {
                        assert_eq!(walk[2]["edit"]["marked"], true, "{walk:?}");
                        assert_eq!(walk[3]["edit"]["marked"], false, "{walk:?}");
                        assert_eq!(walk[3]["edit"]["text"], walk[2]["edit"]["text"]);
                        assert_ne!(walk[3]["edit"]["text"], "App");
                        assert!(shown(3, "Model: App"));
                        assert_eq!(walk[3]["fieldWrites"], walk[2]["fieldWrites"]);
                        eprintln!("{prefix}: deferred write seed refused at composition end");
                        continue;
                    }
                    let setup = walk[1]["edit"]["marked"] == true
                        && walk[2]["edit"]["marked"] == true
                        && walk[2]["edit"]["text"] == walk[1]["edit"]["text"]
                        && shown(2, "Model: App")
                        && shown(2, "Tick: 1")
                        && walk[3]["edit"]["text"] == "App"
                        && walk[3]["edit"]["marked"] == false
                        && walk[3]["ackBeforeBuffer"] == true
                        && walk[4]["edit"]["text"] == "ab"
                        && shown(4, "Model: a")
                        && walk[5]["edit"]["text"] == "ab"
                        && shown(5, "Model: a")
                        && shown(5, "Tick: 2")
                        && walk[6]["edit"]["text"] == "ab"
                        && shown(6, "Model: ab");
                    if !setup {
                        let values: Vec<_> = walk.iter().map(|row| &row["edit"]).collect();
                        failures.push(format!(
                            "{prefix}: the deferred write or newer edit disagrees: {values:?}"
                        ));
                    }
                    let before = walk[2]["fieldWrites"].as_u64().unwrap();
                    let after = walk[3]["fieldWrites"].as_u64().unwrap();
                    if before != walk[1]["fieldWrites"].as_u64().unwrap() || after != before + 1 {
                        failures.push(format!(
                            "{prefix}: UIKit observed {before} writes before unmark and {after} after"
                        ));
                    }
                    eprintln!(
                        "{prefix}: {} UIKit writes at unmark",
                        after.saturating_sub(before)
                    );
                    if development && seed.is_empty() {
                        let writes = &walk[3]["work"]["field-write"];
                        eprintln!(
                            "{prefix} composition end: {writes} writes; {} ms",
                            walk[3]["milliseconds"]
                        );
                        if writes != 1 {
                            failures
                                .push(format!("{prefix}: the deferred write ran {writes} times"));
                        }
                    }
                    for (checkpoint, index) in [2, 5].into_iter().enumerate() {
                        if !development {
                            continue;
                        }
                        let work = &walk[index]["work"];
                        let read_count = |key: &str| work[key].as_u64().unwrap_or(0);
                        let counts = [
                            "field-read",
                            "field-edit-read",
                            "field-write",
                            "field-settle",
                        ]
                        .map(read_count);
                        let queue_questions = read_count("field-answer");
                        let turns = read_count("input-turn");
                        let attempts = read_count("publication-attempt");
                        eprintln!("{prefix} checkpoint {index}: reads, input reads, writes, settlements {counts:?}; queue questions {queue_questions}; turns {turns}; attempts {attempts}; {} ms", walk[index]["milliseconds"]);
                        let excess = field_work_exceeds_bound(counts, queue_questions, index == 2);
                        let agrees = if seed.is_empty() {
                            !excess
                        } else {
                            seed_work[size][checkpoint] = Some([counts[0], queue_questions]);
                            excess && counts[0] >= count as u64 && queue_questions >= count as u64
                        };
                        if turns != 1 || !(1..=4).contains(&attempts) || !agrees {
                            failures.push(format!("{prefix} checkpoint {index}: refuses work {counts:?}, {queue_questions} queue questions, {turns} turns, {attempts} publication attempts"));
                        } else if !seed.is_empty() {
                            eprintln!("{prefix} checkpoint {index}: retained-field seed refused");
                        }
                    }
                }
                device.delete().unwrap();
            }
        }
        let [small, large] = seed_work;
        for (index, (small, large)) in [2, 5].into_iter().zip(small.into_iter().zip(large)) {
            if !matches!((small, large), (Some(small), Some(large)) if retained_field_seed_grows(small, large))
            {
                failures.push(format!("tabs={tabs} checkpoint {index}: retained-field seed must grow in reads and queue questions: 8 fields {small:?}, 64 fields {large:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
