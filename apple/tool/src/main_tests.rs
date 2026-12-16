use super::*;

fn class(args: &[&str]) -> exact_diag::Class {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    operation(&args).unwrap_err().class()
}

/// A core product is not the engine-free reference app, and its pair is two builds: each
/// combination is refused by the options it names, before anything is built.
#[test]
fn a_core_build_refuses_the_options_it_cannot_combine() {
    let refused = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        match operation(&args).unwrap_err() {
            Failure::Usage(_, message) => message,
            other => panic!("{other:?}"),
        }
    };
    for (args, named) in [
        (
            ["build", "device", "reference", "core"],
            ["reference", "core"],
        ),
        (
            ["build", "device", "core-seed", "reference"],
            ["reference", "core-seed"],
        ),
        (
            ["build", "simulator", "reference", "core"],
            ["reference", "core"],
        ),
        (
            ["build", "device", "core", "core-seed"],
            ["core", "core-seed"],
        ),
    ] {
        let message = refused(&args);
        assert!(named.iter().all(|name| message.contains(name)), "{message}");
    }
}

#[test]
fn a_wrong_command_is_usage() {
    use exact_diag::Class::Usage;
    assert_eq!(class(&[]), Usage);
    assert_eq!(class(&["build", "watch"]), Usage);
    assert_eq!(class(&["build", "device", "fast"]), Usage);
    assert_eq!(class(&["deploy", "device"]), Usage);
}

/// The phone's commands are the core pair's on a device, and each refuses what it lacks
/// before anything is built or launched.
#[test]
fn a_phone_command_without_its_arguments_is_usage() {
    use exact_diag::Class::Usage;
    for args in [
        &["stage", "simulator", "core", "out"][..],
        &[
            "launch",
            "simulator",
            "core",
            "org.example.a",
            "org.example.b",
        ],
        &["stage", "device", "core"],
        &["stage", "device", "core", "one", "two"],
        &["stage", "device", "reference", "out"],
        &["launch", "device"],
        &["launch", "device", "core"],
        &["launch", "device", "core", "org.example.a"],
        &["launch", "device", "core", "org.example.a", "org.example.a"],
        &["launch", "device", "core", "org.example.a", "a phone"],
        &["launch", "device", "core", "org.example.a", "/a/path.app"],
        &["pack-dev-sim"],
        &["pack-dev-sim", "out", "--commit"],
        &["pack-dev-device"],
        &["pack-dev-device", "out", "--commit"],
    ] {
        assert_eq!(class(args), Usage, "{args:?}");
    }
}

#[test]
fn app_flag_refuses_missing_duplicate_and_incompatible_combinations() {
    use exact_diag::Class::Usage;
    for args in [
        &["build", "simulator", "--app"][..],
        &["build", "simulator", "--app", ""][..],
        &["build", "simulator", "--app", "../escape"][..],
        &[
            "build",
            "simulator",
            "--app",
            "plant-life",
            "--app",
            "hello",
        ][..],
        &["build", "simulator", "--app", "plant-life", "reference"][..],
        &["build", "simulator", "--app", "plant-life", "tier2"][..],
        &[
            "build",
            "simulator",
            "--app",
            "apps/plant-life/app.contract",
            "core-seed",
        ][..],
        &["prebuild", "simulator", "--app", "plant-life"][..],
    ] {
        assert_eq!(class(args), Usage, "{args:?}");
    }
    assert!(matches!(
        parse_app_target("plant-life").unwrap(),
        AppTarget::Named(ref name) if name == "plant-life"
    ));
    assert!(matches!(
        parse_app_target("apps/plant-life/app.contract").unwrap(),
        AppTarget::Path(ref name, ref path)
            if name == "plant-life" && path == std::path::Path::new("apps/plant-life/app.contract")
    ));
}

#[cfg(windows)]
#[test]
fn native_archive_commands_report_the_required_build_host() {
    for target in ["host", "device", "simulator"] {
        let failure = operation(&["prebuild".into(), target.into()]).unwrap_err();
        assert!(
            matches!(failure, Failure::Environment(ref message) if message.contains("Mac with Xcode")),
            "{target}: {failure}"
        );
    }
    assert!(matches!(
        build::prebuild_resident(),
        Err(Failure::Environment(_))
    ));
}

#[test]
fn manifest_id_requires_an_explicit_simulator_app_identity() {
    use exact_diag::Class::Usage;
    let flag = "--manifest-id";
    let path = "example/app.contract";
    for args in [
        &["prebuild", "simulator", flag][..],
        &["build", "simulator", "core", flag],
        &["build", "simulator", "core", "--app", "hello", flag],
        &["build", "simulator", "--app", path, flag],
        &["build", "device", "core", "--app", path, flag],
        &["build", "simulator", "core", "--app", path, flag, flag],
        &[
            "build",
            "simulator",
            "core",
            "--app",
            path,
            flag,
            "development",
        ],
    ] {
        assert_eq!(class(args), Usage, "{args:?}");
    }
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("app.contract");
    let args = [
        "build",
        "simulator",
        "--app",
        source.to_str().unwrap(),
        flag,
        "core",
    ]
    .map(String::from);
    let error = operation(&args).unwrap_err();
    assert!(error.to_string().contains("app.id"), "{error}");
}
