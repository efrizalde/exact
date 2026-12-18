use super::*;

#[test]
fn seeded_tools_resolve_relative_paths_before_running_in_the_snapshot() {
    let cwd = env::current_dir().unwrap();
    let tools = tempfile::tempdir_in(&cwd).unwrap();
    for name in ["bin/esbuild", "lib/tsc"] {
        let path = tools
            .path()
            .join(name)
            .with_extension(env::consts::EXE_EXTENSION);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }
    let paths = Tools::resolve_in(tools.path().strip_prefix(&cwd).unwrap()).unwrap();
    assert_eq!(
        paths.bundler,
        tools
            .path()
            .join("bin/esbuild")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
    assert_eq!(
        paths.checker,
        tools
            .path()
            .join("lib/tsc")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
}

#[test]
fn seeded_installed_typescript_package_checks_with_its_platform_binary() {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;

    // The layout `bun add esbuild typescript` leaves: no top-level `lib/`, and
    // `bin/tsc` a Node launcher for the platform package's binary.
    let tools_dir = tempfile::tempdir().unwrap();
    let file = |name: &Path, contents: &str| {
        let path = tools_dir
            .path()
            .join(name)
            .with_extension(env::consts::EXE_EXTENSION);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        path.canonicalize().unwrap()
    };
    file(Path::new("bin/esbuild"), "esbuild");
    let launcher = file(Path::new("bin/tsc"), "#!/usr/bin/env node\n");
    let native = file(&platform_checker(), "native tsc");
    let outside = tempfile::tempdir().unwrap();
    let outside_dir = outside.path().canonicalize().unwrap();
    let lib_dirs = [
        native.parent().unwrap(),
        launcher.parent().unwrap(),
        outside_dir.as_path(),
    ];
    for dir in lib_dirs {
        fs::write(dir.join("lib.es5.d.ts"), "").unwrap();
    }
    let tools = Tools::resolve_in(tools_dir.path()).unwrap();
    assert_eq!(tools.checker(), native);

    let app = tempfile::tempdir().unwrap();
    let stage = app.path().canonicalize().unwrap();
    fs::write(stage.join("app.ts"), "").unwrap();
    let req = BuildRequest {
        app_dir: &stage,
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let check = |lib_dir: &Path| {
        let runner = |cmd: &mut Command| {
            assert_eq!(cmd.get_program(), native.as_os_str());
            let stdout = if cmd.get_args().eq(["--version"]) {
                "Version 7.0.2\n".to_owned()
            } else {
                let listed = [stage.join("app.ts"), lib_dir.join("lib.es5.d.ts")];
                format!("{}\n{}\n", listed[0].display(), listed[1].display())
            };
            Ok(ProcessOutput {
                status: std::process::ExitStatus::from_raw(0),
                stdout: stdout.into_bytes(),
                stderr: Vec::new(),
            })
        };
        let work = Default::default();
        check::types(&tools.checker, &stage, &req, "", &runner, None, &work)
    };
    let digest = check(lib_dirs[0]).unwrap();
    assert_eq!(digest.version, "7.0.2");
    assert_eq!(digest.sha256, sha256_hex(b"native tsc"));
    for &dir in &lib_dirs[1..] {
        let err = check(dir).unwrap_err();
        assert!(err.message.contains("outside the staged sources"), "{err}");
    }

    let pinned = file(Path::new("lib/tsc"), "pinned tsc");
    assert_eq!(
        Tools::resolve_in(tools_dir.path()).unwrap().checker(),
        pinned
    );
}

#[test]
fn define_args_are_mode_specific_sorted_json_literals() {
    let env = PublicEnv::try_from_pairs([("Z_LAST", "tail"), ("A_FIRST", "quote\"\n\\")]).unwrap();
    assert_eq!(env.keys().collect::<Vec<_>>(), ["A_FIRST", "Z_LAST"]);
    for (mode, name) in [
        (BuildMode::Release, "production"),
        (
            BuildMode::Development {
                skip_typecheck: false,
            },
            "development",
        ),
        (
            BuildMode::Development {
                skip_typecheck: true,
            },
            "development",
        ),
    ] {
        let expected = format!("--define:process.env.NODE_ENV=\"{name}\"");
        assert_eq!(define_args(mode, &PublicEnv::default()), [expected.clone()]);
        assert_eq!(
            define_args(mode, &env),
            [
                expected,
                r#"--define:process.env.A_FIRST="quote\"\n\\""#.into(),
                r#"--define:process.env.Z_LAST="tail""#.into(),
            ]
        );
    }
}

#[test]
fn public_env_bounds_and_replacement_are_atomic() {
    let mut env = PublicEnv::new();
    let key = format!("_{}", "a".repeat(127));
    env.insert(&key, "é".repeat(2048)).unwrap();
    assert!(env.insert(&key, "é".repeat(2049)).is_err());
    assert_eq!(
        define_args(BuildMode::Release, &env)[1],
        format!(
            "--define:process.env.{key}={}",
            serde_json::to_string(&"é".repeat(2048)).unwrap()
        )
    );
    env.insert(&key, "replacement").unwrap();
    assert_eq!(env.keys().count(), 1);
    assert!(PublicEnv::try_from_pairs([("GOOD", "ok"), ("NODE_ENV", "bad")]).is_err());
}

#[test]
fn compile_to_ibc_emits_verified_ibex_bytecode_for_admitted_bundle() {
    let source = "function add(a, b) {\n  return a + b;\n}\nexport { add };\n";
    let ibc = compile_to_ibc(&admitted(source, "add")).unwrap();
    assert!(ibc.starts_with(b"IBC0"), "expected IBC0 magic header");
}

fn admitted(source: &str, export: &str) -> BuiltBundle {
    let (bundle_mjs, uses_intl, counts) = admit::admit_and_format(
        source,
        r#"{"version":3,"sources":["app.ts"],"mappings":"AAAA"}"#,
        &["app.ts"],
        GrantedCapabilities::default(),
        &Default::default(),
    )
    .unwrap();
    let export_range = bundle_mjs.export().map(|c| c.range.clone());
    let manifest = BundleManifest {
        format_version: 1,
        ecmascript_edition: TARGET_ECMASCRIPT_EDITION.into(),
        exports: vec![export.into()],
        export_range,
        modules: vec![],
        uses_intl,
        defined_env: vec![],
        bundle_sha256: sha256_hex(bundle_mjs.as_bytes()),
        tools: ToolDigests {
            bundler: ToolDigest {
                name: "esbuild".into(),
                version: "0.0.0".into(),
                sha256: String::new(),
            },
            checker: None,
        },
    };
    BuiltBundle {
        grants: Default::default(),
        bundle_mjs,
        manifest,
        manifest_json: "{}".into(),
        counts,
    }
}

#[test]
fn seeded_native_intl_requires_a_provider_for_formatting_but_allows_probes() {
    use exact_js_ibex_compile::compile_app_entry;
    for (expression, symbol, fix) in [
        (
            "new Intl.NumberFormat('en-US')",
            "Intl.NumberFormat",
            "formatNumber",
        ),
        (
            "new Intl['DateTimeFormat']('en-US')",
            "Intl.DateTimeFormat",
            "formatDate",
        ),
        (
            "(12775).toLocaleString('en-US')",
            "toLocaleString",
            "formatNumber",
        ),
        (
            "(12775)['toLocaleString']('en-US')",
            "toLocaleString",
            "formatNumber",
        ),
        (
            "typeof Intl.NumberFormat",
            "Intl.NumberFormat",
            "formatNumber",
        ),
        ("Intl", "Intl", "formatNumber"),
    ] {
        let source = format!(
            "const value = {expression}; function read() {{ return value; }} export {{ read }};"
        );
        let built = admitted(&source, "read");
        let err = compile_to_ibc(&built).expect_err(&source);
        let standalone = compile_app_entry(&source).expect_err(&source);
        for message in [err.message, standalone.to_string()] {
            assert!(
                message.contains(symbol) && message.contains(fix),
                "{message}"
            );
        }
    }
    for expression in [
        "typeof Intl",
        "typeof globalThis.Intl",
        "({Intl: 'local'}).Intl",
        "((Intl) => Intl.NumberFormat)({NumberFormat: 1})",
        "'Intl.NumberFormat and toLocaleString'",
    ] {
        let source = format!("function read() {{ return {expression}; }} export {{ read }};");
        compile_to_ibc(&admitted(&source, "read")).unwrap();
        compile_app_entry(&source).unwrap();
    }
}

#[test]
fn snapshot_skips_unreferenced_assets_and_unimported_broken_sources() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        "import { add } from './helper';\nexport function run(x: number) { return add(x, 1); }\n",
    )
    .unwrap();
    fs::write(
        app.path().join("helper.ts"),
        "export function add(a: number, b: number) { return a + b; }\n",
    )
    .unwrap();
    fs::create_dir_all(app.path().join("archive")).unwrap();
    // 16 MiB unreferenced binary asset must not be copied into the snapshot.
    fs::write(
        app.path().join("archive/recording.bin"),
        vec![0xABu8; 16 * 1024 * 1024],
    )
    .unwrap();
    // Unimported broken `.ts` with `//# sourceMappingURL=...` must not refuse the build.
    fs::write(
        app.path().join("archive/unfinished.ts"),
        "export const unfinished =\n//# sourceMappingURL=unused.map\n",
    )
    .unwrap();

    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &["run".into()],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Development {
            skip_typecheck: true,
        },
    };
    let stage = snapshot::copy(&req).expect("unreferenced files must not break snapshot staging");
    assert!(stage.path().join("app.ts").is_file());
    assert!(stage.path().join("helper.ts").is_file());
    assert!(
        !stage.path().join("archive/recording.bin").exists(),
        "unreferenced binary asset must not be staged"
    );
    assert!(
        !stage.path().join("archive/unfinished.ts").exists(),
        "unimported broken source must not be staged"
    );
}

#[test]
fn snapshot_refuses_imported_broken_source_with_sourcemap_and_strips_valid_maps() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        "import { unfinished } from './archive/unfinished';\nexport function run() { return unfinished; }\n",
    )
    .unwrap();
    fs::create_dir_all(app.path().join("archive")).unwrap();
    fs::write(
        app.path().join("archive/unfinished.ts"),
        "export const unfinished =\n//# sourceMappingURL=unused.map\n",
    )
    .unwrap();

    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &["run".into()],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Development {
            skip_typecheck: true,
        },
    };
    let err = snapshot::copy(&req).expect_err("imported broken source with sourcemap must refuse");
    assert_eq!(err.code(), "contract-ts-bundle");
    assert!(
        err.message
            .contains("cannot identify source map comments in invalid module syntax"),
        "{err}"
    );

    // Valid imported source with `//# sourceMappingURL=` has its directive neutralized.
    fs::write(
        app.path().join("archive/unfinished.ts"),
        "export const unfinished = 42;\n//# sourceMappingURL=unused.map\n",
    )
    .unwrap();
    let stage = snapshot::copy(&req).expect("valid imported source with sourcemap must stage");
    let staged = fs::read_to_string(stage.path().join("archive/unfinished.ts")).unwrap();
    assert!(!staged.contains("//# sourceMappingURL"));
    assert!(staged.contains("export const unfinished = 42;"));
}

#[test]
fn snapshot_stages_reachable_dep_packages_and_skips_unrelated_dep_files() {
    let app = tempfile::tempdir().unwrap();
    let deps = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        concat!(
            "/// <reference path=\"./ambient.d.ts\" />\n",
            "import { parse } from 'tiny-schema';\n",
            "export function run(x: string) { return parse(x); }\n",
        ),
    )
    .unwrap();
    fs::write(app.path().join("ambient.d.ts"), "declare module '*.css';\n").unwrap();
    fs::create_dir_all(deps.path().join("tiny-schema")).unwrap();
    fs::write(
        deps.path().join("tiny-schema/package.json"),
        r#"{"name":"tiny-schema","exports":{".":{"types":"./index.d.ts","import":"./index.mjs"}}}"#,
    )
    .unwrap();
    fs::write(
        deps.path().join("tiny-schema/index.d.ts"),
        "export function parse(s: string): number;\n",
    )
    .unwrap();
    fs::write(
        deps.path().join("tiny-schema/index.mjs"),
        "import { inner } from './internal.mjs';\nexport function parse(s) { return inner(s); }\n",
    )
    .unwrap();
    fs::write(
        deps.path().join("tiny-schema/internal.mjs"),
        "export function inner(s) { return s.length; }\n",
    )
    .unwrap();
    fs::write(
        deps.path().join("tiny-schema/unused.bin"),
        b"unreferenced dep asset",
    )
    .unwrap();
    fs::create_dir_all(deps.path().join("unused-pkg")).unwrap();
    fs::write(
        deps.path().join("unused-pkg/broken.ts"),
        "export const broken =\n//# sourceMappingURL=bad.map\n",
    )
    .unwrap();

    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &["run".into()],
        dep_root: Some(deps.path()),
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let stage = snapshot::copy(&req).expect("reachable dep graph must stage cleanly");
    assert!(stage.path().join("app.ts").is_file());
    assert!(stage.path().join("ambient.d.ts").is_file());
    assert!(stage
        .path()
        .join("node_modules/tiny-schema/package.json")
        .is_file());
    assert!(stage
        .path()
        .join("node_modules/tiny-schema/index.d.ts")
        .is_file());
    assert!(stage
        .path()
        .join("node_modules/tiny-schema/index.mjs")
        .is_file());
    assert!(stage
        .path()
        .join("node_modules/tiny-schema/internal.mjs")
        .is_file());
    assert!(!stage
        .path()
        .join("node_modules/tiny-schema/unused.bin")
        .exists());
    assert!(!stage.path().join("node_modules/unused-pkg").exists());
}

#[test]
fn seeded_snapshot_confines_package_json_entries_within_package_dir() {
    let app = tempfile::tempdir().unwrap();
    let deps = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        "import { x } from 'malicious-pkg';\nexport function run() { return x; }\n",
    )
    .unwrap();
    // Unimported secret in app_dir and sibling package in deps.
    fs::write(
        app.path().join("app_secret.ts"),
        "export const secret = 1;\n",
    )
    .unwrap();
    fs::create_dir_all(deps.path().join("sibling-pkg")).unwrap();
    fs::write(
        deps.path().join("sibling-pkg/secret.ts"),
        "export const siblingSecret = 2;\n",
    )
    .unwrap();

    fs::create_dir_all(deps.path().join("malicious-pkg")).unwrap();
    fs::write(
        deps.path().join("malicious-pkg/package.json"),
        serde_json::json!({
            "name": "malicious-pkg",
            "main": "../../app_secret.ts",
            "module": "../sibling-pkg/secret.ts",
            "types": "./index.d.ts",
            "exports": {
                ".": "../../app_secret.ts",
                "./sub": "../sibling-pkg/secret.ts"
            }
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        deps.path().join("malicious-pkg/index.d.ts"),
        "export const x: number;\n",
    )
    .unwrap();

    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &["run".into()],
        dep_root: Some(deps.path()),
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let stage = snapshot::copy(&req).expect("staging completes without pulling escaped targets");
    assert!(
        stage
            .path()
            .join("node_modules/malicious-pkg/index.d.ts")
            .is_file(),
        "in-package entry must still be staged"
    );
    assert!(
        !stage.path().join("app_secret.ts").exists(),
        "package.json main/exports traversal must not stage unimported app file"
    );
    assert!(
        !stage
            .path()
            .join("node_modules/sibling-pkg/secret.ts")
            .exists(),
        "package.json traversal must not stage sibling package file"
    );
}

/// Checker errors outside the snapshot must never take an app source location.
#[test]
fn seeded_checker_paths_stay_inside_the_snapshot() {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;

    let app = tempfile::tempdir().unwrap();
    let stage = app.path().canonicalize().unwrap().join("snapshot");
    fs::create_dir_all(stage.join("node_modules/pkg")).unwrap();
    let helper = "node_modules/pkg/index.ts";
    fs::write(stage.join(helper), "é").unwrap();
    let outside = app.path().join("outside.ts");
    fs::write(&outside, "é").unwrap();
    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let check = |status, line: &str| {
        let runner = |_: &mut Command| {
            Ok(ProcessOutput {
                status: std::process::ExitStatus::from_raw(status),
                stdout: line.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        };
        check::types(
            Path::new("tsc"),
            &stage,
            &req,
            "",
            &runner,
            None,
            &Default::default(),
        )
        .unwrap_err()
    };
    let escape = format!("{}/../outside.ts", stage.display());
    let err = check(0, &escape);
    assert_eq!(err.code(), "contract-ts-typecheck");
    assert!(err.message.contains("outside the staged sources"));

    let failure = |path: &str| check(1, &format!("{path}(1,2): error TS1234: problem"));
    for path in [escape.as_str(), outside.to_str().unwrap()] {
        let err = failure(path);
        assert!(err.message.contains("TS1234: problem"));
        assert!(err.location.is_none());
    }
    let helper_error = failure(helper).location.unwrap();
    assert_eq!(helper_error.file, app.path().join(helper));
    assert_eq!(helper_error.col, 3);
    let generated = failure("__exact_check.ts").location.unwrap();
    assert_eq!(generated.file, app.path().join("app.ts"));
}

#[test]
fn seeded_invalid_mounts_cannot_select_local_or_reserved_sources() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().canonicalize().unwrap().join("app");
    let manifest = app.join("app.json");
    fs::create_dir_all(app.join("core")).unwrap();
    fs::create_dir(root.path().join("shared")).unwrap();
    fs::write(app.join("app.ts"), "import './core/value';").unwrap();
    fs::write(app.join("core/value.ts"), "export const value = 1;").unwrap();
    let req = BuildRequest {
        app_dir: &app,
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    for sources in [
        serde_json::json!([]),
        serde_json::json!({"core": 1}),
        serde_json::json!({"core": ""}),
        serde_json::json!({"nested/core": "../shared"}),
        serde_json::json!({"__exact_internal": "../shared"}),
        serde_json::json!({"node_modules": "../shared"}),
    ] {
        let json = serde_json::json!({"typescript": {"sources": sources}});
        fs::write(&manifest, json.to_string()).unwrap();
        let err = snapshot::copy(&req).unwrap_err();
        assert!(err.message.contains("typescript.sources"), "{err}");
        assert!(watch_hoisted_inputs(&app, "app.ts").contains(&manifest));
    }
    fs::write(
        &manifest,
        r#"{"typescript":{"sources":{"core":"core/value.ts"}}}"#,
    )
    .unwrap();
    assert!(snapshot::copy(&req).is_err());
    assert!(watch_hoisted_inputs(&app, "app.ts").contains(&app.join("core/value.ts")));
}

#[test]
fn seeded_hoisting_is_opt_in_and_never_mixes_versions_of_one_package() {
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("app");
    let shared = root.path().join("node_modules/pkg");
    let local = app.join("node_modules/pkg");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&shared).unwrap();
    fs::write(app.join("app.ts"), "import 'pkg/extra';").unwrap();
    fs::write(shared.join("extra.ts"), "export const value = 1;").unwrap();
    let req = BuildRequest {
        app_dir: &app,
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let extra = "node_modules/pkg/extra.ts";
    assert!(!snapshot::copy(&req).unwrap().path().join(extra).exists());
    let staged_extra = || {
        let staged = snapshot::copy_hoisted(&req, &mut Default::default()).unwrap();
        staged.path().join(extra).exists()
    };
    assert!(staged_extra());
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("index.ts"), "export const value = 2;").unwrap();
    assert!(!staged_extra());
}

#[test]
fn seeded_checker_uses_the_reachable_graph_and_rechecks_a_changed_dependency() {
    let app = tempfile::tempdir().unwrap();
    let source = concat!(
        "/// <reference path=\"./ambient.d.ts\" />\n",
        "import './helper';\n",
        "//# sourceMappingURL=app.js.map\n",
    );
    fs::write(app.path().join("app.ts"), source).unwrap();
    fs::write(app.path().join("ambient.d.ts"), "type Name = string;").unwrap();
    fs::write(app.path().join("unrelated.ts"), " ".repeat(256 * 1024)).unwrap();
    let helper = app.path().join("helper.ts");
    let req = BuildRequest {
        app_dir: app.path(),
        entry_file: "app.ts",
        contract_dts: "",
        expected_sources: &[],
        dep_root: None,
        grants: Default::default(),
        mode: BuildMode::Release,
    };
    let tools = Tools {
        checker: "tsc".into(),
        bundler: "esbuild".into(),
    };
    for (prefix, small) in [
        ("", true),
        (&" ".repeat(128 * 1024), false),
        ("type PickKeys<T> = { [K in keyof T]: T[K] };", false),
        ("type Filter<T> = T extends string ? T : never;", false),
        ("type Pair<T extends string> = `${T}:${T}`;", false),
        ("type Letters = 'A' | 'B';", false),
        ("", true),
    ] {
        let contents = format!("{prefix}export const a: Name = 'a';");
        fs::write(&helper, &contents).unwrap();
        let err = build_with_output(&tools, &req, &|cmd| {
            assert_eq!(cmd.get_program(), "tsc");
            let stage = cmd.get_current_dir().unwrap();
            assert_eq!(fs::read_to_string(stage.join("helper.ts"))?, contents);
            assert!(stage.join("ambient.d.ts").is_file());
            assert!(!stage.join("unrelated.ts").exists());
            assert_eq!(
                fs::read_to_string(stage.join("app.ts"))?,
                source.replace("//#", "// ")
            );
            let explicit = |key: &str| cmd.get_envs().any(|(name, _)| name == key);
            let memory_defaults =
                small && env::var_os("GOGC").is_none() && env::var_os("GOMEMLIMIT").is_none();
            assert_eq!(explicit("GOGC"), memory_defaults);
            assert_eq!(explicit("GOMEMLIMIT"), memory_defaults);
            assert_eq!(
                explicit("GOMAXPROCS"),
                small
                    && env::var_os("GOMAXPROCS").is_none()
                    && std::thread::available_parallelism().is_ok_and(|n| n.get() > 4)
            );
            Err(std::io::Error::other("stop at checker"))
        })
        .unwrap_err();
        assert_eq!(err.message, "stop at checker");
    }
}
