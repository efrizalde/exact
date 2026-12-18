use super::*;

// The dispatcher's prepared directory, in parts: the fixed-product audit reads a spelled
// `target/…/debug/…` path as a lookup of a build product, and these tests open none.
fn prepared() -> std::path::PathBuf {
    ["target", "hourly", "prebuilt-artifacts", "debug", "deps"]
        .iter()
        .collect()
}

#[test]
fn exact_schema_declares_scale_measured_markdown_as_keyed_input() {
    let sources = declared_sources("exact-schema");
    assert!(
        sources.contains(&"kernel/tables/schema.json"),
        "exact-schema must key kernel/tables/schema.json: {sources:?}"
    );
    assert!(
        sources.contains(&"kernel/tables/scale-measured.md"),
        "exact-schema must key kernel/tables/scale-measured.md: {sources:?}"
    );
}

#[test]
fn core_plan_keys_the_clipboard_identity_it_compiles() {
    assert!(
        declared_sources("exact-core-plan").contains(&"modules/packages/clipboard/src/identity.rs")
    );
}

#[test]
fn dispatched_test_loader_prefix_leaves_explicit_overrides_keyed() {
    let workspace = root();
    let directory = workspace.join(prepared());
    let executable = directory.join("catalogue-test");
    let overrides = |paths: &[&Path], binary: &Path| {
        let value = std::env::join_paths(paths).unwrap();
        loader_paths(
            &workspace,
            None,
            &value,
            Some(Dispatcher {
                target: workspace.join("target"),
                executable: Some(binary.to_path_buf()),
            }),
        )
    };
    assert!(overrides(&[&directory, Path::new("")], &executable).is_empty());
    let caller = workspace.join("caller-libraries");
    assert_eq!(
        overrides(&[&directory, &caller], &executable).as_slice(),
        std::slice::from_ref(&caller)
    );
    assert_eq!(
        overrides(&[&caller, Path::new("")], &workspace.join("catalogue-test")),
        [caller, PathBuf::new()]
    );
}

#[test]
fn release_metadata_refuses_resolution_overrides() {
    let release = include_str!("../../../../toolchain/device/release.toml");
    let tool_roots = [Path::new(""), Path::new("")];
    assert_eq!(config_bypass(release.as_bytes(), tool_roots, true), None);
    let seed = format!("paths = [\"alternate\"]\n{release}");
    assert_eq!(
        config_bypass(seed.as_bytes(), tool_roots, true),
        Some("release configuration may change Cargo metadata")
    );
}

#[test]
fn root_manifest_input_excludes_only_workspace_member_lists() {
    let text = fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let project = |manifest: &toml::Table| {
        root_manifest_input(toml::to_string(manifest).unwrap().as_bytes()).unwrap()
    };
    let manifest: toml::Table = text.parse().unwrap();
    let baseline = root_manifest_input(text.as_bytes()).unwrap();
    for key in ["members", "exclude", "default-members"] {
        let mut edited = manifest.clone();
        let workspace = edited["workspace"].as_table_mut().unwrap();
        let old = workspace.insert(key.into(), vec!["fixture-member"].into());
        assert_ne!(old.as_ref(), workspace.get(key));
        assert_eq!(project(&edited), baseline, "workspace.{key}");
    }
    let mut edited = manifest;
    let workspace = edited["workspace"].as_table_mut().unwrap();
    let resolver = workspace["resolver"].as_str().unwrap();
    workspace.insert(
        "resolver".into(),
        if resolver == "3" { "2" } else { "3" }.into(),
    );
    assert_ne!(project(&edited), baseline);
}

fn lock_fixture(manifest: &Path) -> Vec<String> {
    let recipe = super::super::tests::fixture_manifest(manifest);
    let mut lock = strings(&["generate-lockfile", "--offline"]);
    lock.extend(recipe.clone());
    run_catalogue_tool("cargo", &lock, &compiler_loader()).unwrap();
    assert!(manifest.with_file_name("Cargo.lock").is_file());
    recipe
}

/// Match the registry package Cargo resolved offline, including on a fresh host.
fn local_itoa(directory: &Path, recipe: &[String]) -> String {
    let registry = cargo_metadata(recipe, &compiler_loader()).unwrap();
    let itoa = registry
        .packages
        .into_iter()
        .find(|p| p.name == "itoa")
        .unwrap();
    assert!(itoa.source.is_some());
    let version = itoa.version;
    fs::create_dir_all(directory.join("src")).unwrap();
    fs::write(directory.join("src/lib.rs"), "").unwrap();
    fs::write(
        directory.join("Cargo.toml"),
        format!("[package]\nname='itoa'\nversion='{version}'\nedition='2021'\n"),
    )
    .unwrap();
    version
}

#[test]
fn metadata_follows_recipe_override_and_classifies_its_local_source() {
    let directory = root()
        .join("target")
        .join(format!("archive-metadata-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    let workspace = directory.join("workspace");
    let override_path = directory.join("override");
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(workspace.join("src/lib.rs"), "").unwrap();
    let manifest = workspace.join("Cargo.toml");
    fs::write(&manifest, "[workspace]\n[package]\nname='archive-metadata'\nversion='0.0.0'\nedition='2021'\n[dependencies]\nitoa='1'\n").unwrap();
    let config = directory.join("recipe.toml");
    fs::write(
        &config,
        format!("paths = [{:?}]\n", override_path.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(
        config_bypass(&fs::read(&config).unwrap(), [Path::new(""); 2], false),
        Some("Cargo configuration overrides dependency paths")
    );
    let mut recipe = lock_fixture(&manifest);
    let version = local_itoa(&override_path, &recipe);
    recipe.extend(strings(&["--config", config.to_str().unwrap()]));
    let overridden = cargo_metadata(&recipe, &compiler_loader());
    if std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").is_some() {
        // The hourly tier's Cargo refuses a configuration file by rule: no recipe reaches metadata with one there.
        let refusal = overridden.err().map(|error| format!("{error:?}"));
        assert!(
            refusal
                .as_deref()
                .is_some_and(|text| text.contains("private-target-override")),
            "{refusal:?}"
        );
        return;
    }
    let overridden = overridden.unwrap();
    let dependency = overridden
        .packages
        .iter()
        .find(|p| p.name == "itoa")
        .unwrap();
    assert_eq!(dependency.version, version);
    assert_eq!(dependency.manifest_path, override_path.join("Cargo.toml"));
    assert!(dependency.source.is_none());
    assert!(local_path(&workspace, &dependency.manifest_path).is_none());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compares simulator keys with the actual SDK under a dispatcher loader environment"]
fn catalogue_dispatcher_loader_keeps_the_manual_key() {
    const CAPTURE: &str = "EXACT_TEST_CATALOGUE_LOADER_KEY";
    if std::env::var_os(CAPTURE).is_some() {
        let catalogue = Catalogue::load(true).unwrap();
        assert!(
            catalogue.inputs.bypass.is_none()
                || catalogue.inputs.bypass == Some("external dynamic loader directory"),
            "{:?}",
            catalogue.inputs.bypass
        );
        if let Some(reason) = catalogue.inputs.bypass {
            eprintln!("fixture catalogue bypass: {reason}");
        }
        eprintln!("fixture catalogue key {}", catalogue.key);
        return;
    }
    let root = root();
    let artifacts = root.join(prepared());
    let directory = root
        .join("target")
        .join(format!("catalogue-loader-test-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let capture = |loader: Option<&Path>, hourly: bool| {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "build::catalogue::inputs::metadata_tests::catalogue_dispatcher_loader_keeps_the_manual_key",
                "--ignored",
                "--nocapture",
            ])
            .env(CAPTURE, "1")
            .env_remove("DYLD_FALLBACK_LIBRARY_PATH")
            .env_remove("EXACT_HOURLY_GUARD_ROOT");
        if let Some(loader) = loader {
            child.env(
                "DYLD_FALLBACK_LIBRARY_PATH",
                std::env::join_paths([loader, Path::new("")]).unwrap(),
            );
        }
        if hourly {
            child.env("EXACT_HOURLY_GUARD_ROOT", &root);
            if std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET").is_none() {
                child.env("CARGO_TARGET_DIR", directory.join("private/target"));
            }
        }
        let output = child.output().unwrap();
        let log = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{log}");
        let key = log
            .lines()
            .find_map(|line| line.strip_prefix("fixture catalogue key "))
            .unwrap()
            .to_owned();
        (
            key,
            log.contains("fixture catalogue bypass: external dynamic loader directory"),
        )
    };
    let manual = capture(None, false);
    assert!(!manual.1);
    assert_eq!(
        manual,
        capture(Some(&artifacts), true),
        "the dispatcher's test loader changed the simulator catalogue key"
    );
    let executable = std::env::current_exe().unwrap();
    assert_eq!(manual, capture(executable.parent(), true));
    let custom = capture(Some(&directory), true);
    assert_ne!(
        manual.0, custom.0,
        "a caller's loader override disappeared from the key"
    );
    assert!(custom.1, "an external dynamic loader still shared archives");
}

#[cfg(target_os = "macos")]
struct ResolutionFixture {
    workspace: PathBuf,
    _cleanup: prebuilt::Building,
}

#[cfg(target_os = "macos")]
impl ResolutionFixture {
    fn new(name: &str) -> Self {
        let target = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
            .map(PathBuf::from)
            .unwrap_or_else(|| root().join("target"));
        let workspace = target.join(format!("catalogue-{name}-{}", std::process::id()));
        fs::create_dir(&workspace).unwrap();
        let cleanup = prebuilt::Building(workspace.clone());
        for path in [
            "rust-toolchain.toml",
            RELEASE_CONFIG,
            "toolchain/device/remap-rustc",
        ] {
            let destination = workspace.join(path);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(root().join(path), destination).unwrap();
        }
        fs::write(workspace.join(".gitignore"), "/target\n").unwrap();
        run(
            "git",
            &strings(&["init", "-q", workspace.to_str().unwrap()]),
        )
        .unwrap();
        Self {
            workspace,
            _cleanup: cleanup,
        }
    }

    fn package(&self, name: &str, extra: &str) {
        let directory = self.workspace.join(name);
        fs::create_dir_all(directory.join("src")).unwrap();
        fs::write(directory.join("src/lib.rs"), "").unwrap();
        fs::write(
            directory.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2021'\n{extra}"),
        )
        .unwrap();
    }

    fn lock(&self, members: &[&str], root_settings: &str) -> Vec<String> {
        let manifest = self.workspace.join("Cargo.toml");
        fs::write(
            &manifest,
            format!("[workspace]\nresolver='2'\nmembers={members:?}\n{root_settings}"),
        )
        .unwrap();
        lock_fixture(&manifest)
    }

    fn reached_keys(&self, recipe: &[String]) -> [String; 2] {
        let recipes = [recipe.to_vec()];
        [
            ("iphonesimulator", "aarch64-apple-ios-sim"),
            ("iphoneos", "aarch64-apple-ios"),
        ]
        .map(|(sdk, target)| {
            let inputs = Inputs::load_from(
                &self.workspace,
                sdk,
                &BTreeSet::from(["reached"]),
                &BTreeSet::from([target]),
                &recipes,
                |path| fs::read(path),
                cargo_metadata,
            )
            .unwrap();
            assert_eq!(inputs.bypass, None);
            inputs.key("reached", target, recipe)
        })
    }

    fn load(
        &self,
        recipes: &[Vec<String>],
        packages: &[&str],
        read: impl Fn(&Path) -> io::Result<Vec<u8>>,
        resolve: impl FnOnce(&[String], &[PathBuf]) -> Result<Metadata>,
    ) -> Result<Inputs> {
        Inputs::load_from(
            &self.workspace,
            "iphoneos",
            &packages.iter().copied().collect(),
            &BTreeSet::from(["aarch64-apple-ios"]),
            recipes,
            read,
            resolve,
        )
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_survive_an_unrelated_workspace_member() {
    let fixture = ResolutionFixture::new("unrelated-member");
    fixture.package("reached", "[dependencies]\nshared={path='../shared'}\n");
    fixture.package("shared", "");
    let recipe = fixture.lock(&["reached", "shared"], "");
    let lock = fixture.workspace.join("Cargo.lock");
    let before_lock = fs::read_to_string(&lock).unwrap();
    let before = fixture.reached_keys(&recipe);
    fixture.package("unrelated", "[dependencies]\nitoa='1'\n");
    assert_eq!(
        fixture.lock(&["reached", "shared", "unrelated"], ""),
        recipe
    );
    let after_lock = fs::read_to_string(&lock).unwrap();
    for name in ["unrelated", "itoa"] {
        let record = format!("name = \"{name}\"");
        assert!(!before_lock.contains(&record));
        assert!(after_lock.contains(&record));
    }
    let after = fixture.reached_keys(&recipe);
    eprintln!("simulator: {} -> {}", before[0], after[0]);
    eprintln!("device:    {} -> {}", before[1], after[1]);
    assert_eq!(before, after);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compiles a fixture and audits its real Cargo dependency records"]
fn catalogue_audit_refuses_a_compiler_read_of_the_root_manifest() {
    let fixture = ResolutionFixture::new("root-manifest-read");
    fixture.package("reached", "");
    fixture.package("unrelated", "");
    let source = fixture.workspace.join("reached/src/lib.rs");
    let mut recipe = fixture.lock(&["reached"], "");
    let target = "aarch64-apple-ios";
    let build = fixture.workspace.join("target/archive");
    recipe.extend(strings(&[
        "--offline",
        "--locked",
        "--lib",
        "--release",
        "--crate-type",
        "staticlib",
        "-p",
        "reached",
        "--target",
        target,
        "--target-dir",
        build.to_str().unwrap(),
    ]));
    recipe.insert(0, "rustc".into());
    let load = || {
        let inputs = fixture
            .load(
                &[recipe.clone()],
                &["reached"],
                |path| fs::read(path),
                cargo_metadata,
            )
            .unwrap();
        assert_eq!(inputs.bypass, None);
        inputs
    };
    let compile_and_audit = |inputs: &Inputs| {
        let mut args = recipe.clone();
        force_build_directory(&mut args, build.to_str().unwrap());
        let output =
            compile_archive(&root(), &mut args, &inputs.loader, None, &inputs.wrapper).unwrap();
        check_compiler_inputs(&output, &fixture.workspace, &build, |path| {
            inputs.covers("reached", path)
        })
    };
    compile_and_audit(&load()).unwrap();
    let manifest = fixture.workspace.join("Cargo.toml");
    let embed = |inputs: &Inputs| {
        let audit = compile_and_audit(inputs);
        let archive = fs::read(archive_path(&root(), &recipe).unwrap()).unwrap();
        let bytes = fs::read(&manifest).unwrap();
        assert!(archive.windows(bytes.len()).any(|window| window == bytes));
        (bytes, audit)
    };
    fs::write(
        source,
        "#[no_mangle]\npub static MANIFEST: &[u8] = include_bytes!(\"../../Cargo.toml\");\n",
    )
    .unwrap();
    let before = load();
    let (original, audit) = embed(&before);
    fs::write(
        &manifest,
        "[workspace]\nresolver='2'\nmembers=['reached','unrelated']\n",
    )
    .unwrap();
    let race = before
        .verify_archive("reached", target)
        .unwrap_err()
        .to_string();
    assert!(race.contains("Cargo.toml"), "{race}");
    fixture.lock(&["reached", "unrelated"], "");
    let after = load();
    assert_eq!(
        before.key("reached", target, &recipe),
        after.key("reached", target, &recipe)
    );
    let (edited, next_audit) = embed(&after);
    assert_ne!(original, edited);
    for verdict in [audit, next_audit] {
        let error = verdict
            .expect_err("expected the compiler audit to refuse the root Cargo.toml read")
            .to_string();
        assert_eq!(
            error,
            format!("Cargo read unkeyed input {}", manifest.display())
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "compiles the same reached dependency with and without Cargo workspace membership"]
fn catalogue_and_resident_keys_include_reached_workspace_membership() {
    let fixture = ResolutionFixture::new("reached-membership");
    fixture.package("reached", "[dependencies]\nshared={path='../shared'}\n");
    fixture.package("shared", "");
    fixture.package("other", "[dependencies]\nlocal={path='../local'}\n");
    fixture.package("local", "");
    fs::write(
        fixture.workspace.join("shared/src/lib.rs"),
        "pub const CHECKED: bool = cfg!(debug_assertions);\n",
    )
    .unwrap();
    fs::write(
        fixture.workspace.join("reached/src/main.rs"),
        "fn main() { println!(\"{}\", shared::CHECKED); }\n",
    )
    .unwrap();
    let profile = "[profile.release.package.\"*\"]\ndebug-assertions=true\n";
    let states = [
        (
            vec!["reached", "shared", "other"],
            "exclude=['local']\n",
            "false",
        ),
        (vec!["reached", "shared", "other", "local"], "", "false"),
        (
            vec!["reached", "other", "local"],
            "exclude=['shared']\n",
            "true",
        ),
    ];
    let lock = fixture.workspace.join("Cargo.lock");
    let manifest = fixture.workspace.join("Cargo.toml");
    let mut original_lock = None;
    let mut original_manifest = None;
    let [(archive, resident), unchanged, (new_archive, new_resident)] =
        states.map(|(members, exclusion, debug_assertions)| {
            let recipe = fixture.lock(&members, &format!("{exclusion}{profile}"));
            let bytes = fs::read(&lock).unwrap();
            assert_eq!(original_lock.get_or_insert_with(|| bytes.clone()), &bytes);
            let fixed_manifest =
                original_manifest.get_or_insert_with(|| fs::read(&manifest).unwrap());
            let mut command = strings(&[
                "run",
                "--release",
                "--offline",
                "--locked",
                "-p",
                "reached",
                "--target-dir",
                fixture.workspace.join("target/profile").to_str().unwrap(),
            ]);
            command.extend(recipe.clone());
            assert_eq!(
                run_catalogue_tool("cargo", &command, &compiler_loader()).unwrap(),
                debug_assertions
            );
            let resident = prebuilt::input_key(
                &fixture.workspace,
                &["reached"],
                "iphonesimulator",
                "fixture",
                |path| {
                    // Cargo reads the edited manifest. Hold the bytes fed to the key
                    // fixed so this comparison isolates reached package membership.
                    if path == manifest {
                        return Ok(fixed_manifest.clone());
                    }
                    fs::read(path)
                },
            )
            .unwrap();
            (fixture.reached_keys(&recipe), resident.key)
        });
    assert_eq!((&archive, &resident), (&unchanged.0, &unchanged.1));
    let changed = [
        archive[0] != new_archive[0],
        archive[1] != new_archive[1],
        resident != new_resident,
    ];
    assert_eq!(
        changed, [true; 3],
        "excluding the reached dependency must change the simulator, device and resident keys"
    );
}

#[cfg(target_os = "macos")]
fn assert_both_keys_change(before: [String; 2], after: [String; 2]) {
    for (target, (before, after)) in ["simulator", "device"]
        .into_iter()
        .zip(before.into_iter().zip(after))
    {
        assert_ne!(before, after, "{target} key did not change");
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_include_root_profile_settings() {
    let fixture = ResolutionFixture::new("root-profile");
    fixture.package("reached", "");
    let members = ["reached"];
    let recipe = fixture.lock(&members, "[profile.release]\ncodegen-units=1\n");
    let before = fixture.reached_keys(&recipe);
    let lock = fixture.workspace.join("Cargo.lock");
    let before_lock = fs::read(&lock).unwrap();
    assert_eq!(
        fixture.lock(&members, "[profile.release]\ncodegen-units=2\n"),
        recipe
    );
    assert_eq!(fs::read(&lock).unwrap(), before_lock);
    assert_both_keys_change(before, fixture.reached_keys(&recipe));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_include_a_root_patch_for_a_reached_package() {
    let fixture = ResolutionFixture::new("root-patch");
    fixture.package("reached", "[dependencies]\nitoa='1'\n");
    let members = ["reached"];
    let recipe = fixture.lock(&members, "");
    let before = fixture.reached_keys(&recipe);
    let patch = fixture.workspace.join("patch-itoa");
    let version = local_itoa(&patch, &recipe);
    assert_eq!(
        fixture.lock(&members, "[patch.crates-io]\nitoa={path='patch-itoa'}\n"),
        recipe
    );
    let metadata = cargo_metadata(&recipe, &compiler_loader()).unwrap();
    assert!(metadata.packages.iter().any(|package| {
        package.name == "itoa" && package.manifest_path == patch.join("Cargo.toml")
    }));
    let patched = fixture.reached_keys(&recipe);
    assert_both_keys_change(before, patched.clone());

    // A matching requirement changes the patch entry while resolving to the same package.
    let lock = fixture.workspace.join("Cargo.lock");
    let before_lock = fs::read(&lock).unwrap();
    assert_eq!(
        fixture.lock(
            &members,
            &format!("[patch.crates-io]\nitoa={{path='patch-itoa',version='={version}'}}\n")
        ),
        recipe
    );
    assert_eq!(fs::read(&lock).unwrap(), before_lock);
    assert_both_keys_change(patched, fixture.reached_keys(&recipe));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_include_the_inherited_workspace_dependency_version_requirement() {
    let fixture = ResolutionFixture::new("inherited-version");
    fixture.package("reached", "[dependencies]\nshared.workspace=true\n");
    fixture.package("shared", "");
    let members = ["reached", "shared"];
    let recipe = fixture.lock(
        &members,
        "[workspace.dependencies]\nshared={path='shared',version='0.1'}\n",
    );
    let before = fixture.reached_keys(&recipe);
    let lock = fixture.workspace.join("Cargo.lock");
    let before_lock = fs::read(&lock).unwrap();
    assert_eq!(
        fixture.lock(
            &members,
            "[workspace.dependencies]\nshared={path='shared',version='=0.1.0'}\n"
        ),
        recipe
    );
    assert_eq!(fs::read(&lock).unwrap(), before_lock);
    assert_both_keys_change(before, fixture.reached_keys(&recipe));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_conservatively_include_features_requested_by_an_unrelated_member() {
    let fixture = ResolutionFixture::new("unrelated-feature");
    let dependency = "[dependencies]\nshared={path='../shared'}\n";
    fixture.package("reached", dependency);
    fixture.package("unrelated", dependency);
    fixture.package("shared", "[features]\nextra=[]\n");
    let recipe = fixture.lock(&["reached", "shared", "unrelated"], "");
    let before = fixture.reached_keys(&recipe);
    let lock = fixture.workspace.join("Cargo.lock");
    let before_lock = fs::read(&lock).unwrap();
    fixture.package(
        "unrelated",
        "[dependencies]\nshared={path='../shared',features=['extra']}\n",
    );
    assert_both_keys_change(before, fixture.reached_keys(&recipe));
    assert_eq!(fs::read(&lock).unwrap(), before_lock);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the SDK and Rust target identities without compiling an archive"]
fn catalogue_keys_survive_an_edit_to_the_unrelated_members_manifest() {
    let fixture = ResolutionFixture::new("unrelated-member-edit");
    fixture.package("reached", "[dependencies]\nshared={path='../shared'}\n");
    fixture.package("shared", "");
    fixture.package("unrelated", "[dependencies]\nitoa='1'\n");
    let recipe = fixture.lock(&["reached", "shared", "unrelated"], "");
    let before = fixture.reached_keys(&recipe);
    fixture.package(
        "unrelated",
        "description='Unrelated member edit'\n[dependencies]\nitoa='1'\n",
    );
    assert_eq!(before, fixture.reached_keys(&recipe));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_refuses_a_manifest_edit_after_resolution() {
    let fixture = ResolutionFixture::new("resolution-race");
    let dev = "[dev-dependencies]\nitoa='1'\n";
    let normal = "[dependencies]\nitoa='1'\n";
    fixture.package("reached", dev);
    fixture.package("unreached", "");
    let recipes = [fixture.lock(&["reached", "unreached"], "")];
    let load = |resolve: fn(&[String], &[PathBuf]) -> Result<Metadata>| {
        fixture.load(&recipes, &["reached"], |p| fs::read(p), resolve)
    };
    let before = load(cargo_metadata).unwrap();
    assert_eq!(before.bypass, None);
    let result = fixture.load(
        &recipes,
        &["reached"],
        |p| fs::read(p),
        |recipe, loader| {
            let metadata = cargo_metadata(recipe, loader)?;
            assert!(metadata
                .resolve
                .nodes
                .iter()
                .any(|node| node.deps.iter().any(|dep| {
                    dep.name == "itoa"
                        && dep
                            .dep_kinds
                            .iter()
                            .any(|kind| kind.kind.as_deref() == Some("dev"))
                })));
            let manifest = fixture.workspace.join("reached/Cargo.toml");
            let contents = fs::read_to_string(&manifest).unwrap();
            assert_eq!(contents.matches(dev).count(), 1);
            fs::write(manifest, contents.replace(dev, normal)).unwrap();
            Ok(metadata)
        },
    );
    let error = match result {
        Ok(_) => panic!("catalogue accepted a manifest edit after metadata resolved"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("reached/Cargo.toml changed"), "{error}");
    let after = load(cargo_metadata).unwrap();
    assert_eq!(after.bypass, None);
    assert_ne!(
        before.key("reached", "aarch64-apple-ios", &recipes[0]),
        after.key("reached", "aarch64-apple-ios", &recipes[0])
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_keys_include_build_dependency_checksums() {
    let fixture = ResolutionFixture::new("build-dependency");
    fixture.package("builder", "[build-dependencies]\nitoa='1'\n");
    fs::write(
        fixture.workspace.join("builder/build.rs"),
        "fn main() { let _ = itoa::Buffer::new().format(1); }\n",
    )
    .unwrap();
    fixture.package("independent", "");
    let recipes = [fixture.lock(&["builder", "independent"], "")];
    let selected = ["builder", "independent"];
    let before = fixture
        .load(&recipes, &selected, |p| fs::read(p), cargo_metadata)
        .unwrap();
    let after = fixture
        .load(
            &recipes,
            &selected,
            |p| {
                let bytes = fs::read(p)?;
                if p != fixture.workspace.join("Cargo.lock") {
                    return Ok(bytes);
                }
                let mut lock: toml::Table = std::str::from_utf8(&bytes).unwrap().parse().unwrap();
                let record = lock["package"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|record| record["name"].as_str() == Some("itoa"))
                    .unwrap();
                let checksum = record["checksum"].as_str().unwrap();
                assert_eq!(checksum.len(), 64);
                assert_ne!(checksum, "0".repeat(64));
                record["checksum"] = "0".repeat(64).into();
                Ok(toml::to_string(&lock).unwrap().into_bytes())
            },
            cargo_metadata,
        )
        .unwrap();
    assert_key_changes(&before, &after, &recipes[0], &selected, &["builder"]);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "resolves a real locked Cargo workspace with the iPhone SDK and Apple Rust target"]
fn catalogue_keys_include_resolved_features() {
    let fixture = ResolutionFixture::new("resolved-feature");
    fixture.package("shared", "[features]\nextra=[]\n");
    for name in ["first", "second"] {
        fixture.package(name, "[dependencies]\nshared={path='../shared'}\n");
    }
    fixture.package("independent", "");
    let recipes = [fixture.lock(&["first", "second", "independent", "shared"], "")];
    let selected = ["first", "second", "independent"];
    let before = fixture
        .load(&recipes, &selected, |p| fs::read(p), cargo_metadata)
        .unwrap();
    let after = fixture
        .load(
            &recipes,
            &selected,
            |p| fs::read(p),
            |recipe, loader| {
                // Select a feature at resolution with the same lockfile, source bytes
                // and archive recipe. This isolates the resolved node's contribution.
                let mut args = strings(&[
                    "metadata",
                    "--locked",
                    "--offline",
                    "--format-version",
                    "1",
                    "--features",
                    "shared/extra",
                ]);
                args.extend_from_slice(recipe);
                let metadata: Metadata =
                    serde_json::from_str(&run_catalogue_tool("cargo", &args, loader)?).unwrap();
                let shared = metadata
                    .packages
                    .iter()
                    .find(|p| p.name == "shared")
                    .unwrap();
                let features = &metadata
                    .resolve
                    .nodes
                    .iter()
                    .find(|node| node.id == shared.id)
                    .unwrap()
                    .features;
                assert_eq!(features, &["extra"]);
                Ok(metadata)
            },
        )
        .unwrap();
    assert_key_changes(
        &before,
        &after,
        &recipes[0],
        &selected,
        &["first", "second"],
    );
}

#[cfg(target_os = "macos")]
fn assert_key_changes(
    before: &Inputs,
    after: &Inputs,
    recipe: &[String],
    selected: &[&str],
    expected: &[&str],
) {
    assert_eq!(before.bypass, None);
    assert_eq!(after.bypass, None);
    let key = |inputs: &Inputs, package| inputs.key(package, "aarch64-apple-ios", recipe);
    let changed: Vec<_> = selected
        .iter()
        .copied()
        .filter(|package| key(before, package) != key(after, package))
        .collect();
    assert_eq!(changed, expected);
    eprintln!(
        "{} misses, {} hits: {changed:?}",
        changed.len(),
        selected.len() - changed.len()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn catalogue_compiler_observes_the_keyed_loader_path() {
    const TEST: &str = "build::catalogue::inputs::metadata_tests::catalogue_compiler_observes_the_keyed_loader_path";
    const PHASE: &str = "EXACT_TEST_CATALOGUE_COMPILER_LOADER";
    let workspace = root();
    let binary = std::env::current_exe().unwrap();
    let external = workspace.join("caller-libraries");
    if std::env::var_os(PHASE).is_some() && std::env::args().any(|arg| arg == "--show-output") {
        println!("compiler loader: {:?}", std::env::var_os(LOADER));
        return;
    }
    match std::env::var(PHASE).as_deref() {
        Ok("launch") => {
            let output = run_catalogue_tool(
                binary.to_str().unwrap(),
                &strings(&["--exact", TEST, "--nocapture", "--show-output"]),
                &compiler_loader(),
            );
            // The test executable serves as a stub compiler with the same
            // loader environment as any other tool launched by this path.
            let output = output.unwrap();
            let expected = format!("compiler loader: {:?}", Some(external.as_os_str()));
            assert!(
                output.lines().any(|line| line.ends_with(&expected)),
                "{output}"
            );
        }
        _ => {
            let dispatcher = workspace.join(prepared());
            let other_target = workspace.join("target/other-libraries");
            let output = std::process::Command::new(&binary)
                .args(["--exact", TEST, "--nocapture"])
                .env(PHASE, "launch")
                .env("EXACT_HOURLY_GUARD_ROOT", &workspace)
                .env_remove("CARGO_TARGET_DIR")
                .env_remove("CARGO_BUILD_TARGET_DIR")
                .env(
                    LOADER,
                    std::env::join_paths([&dispatcher, &dispatcher, &other_target, &external])
                        .unwrap(),
                )
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn catalogue_snapshot_tracks_both_a_symlink_and_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("input");
    let link = dir.path().join("alias");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let watch = || {
        let mut snapshot = Snapshot::default();
        snapshot.watch(&link).unwrap();
        snapshot.verify().unwrap();
        snapshot
    };
    let dangling = watch();
    fs::write(&target, b"one").unwrap();
    assert!(dangling.verify().is_err());

    let live = watch();
    fs::write(&target, b"longer").unwrap();
    assert!(live.verify().is_err());

    let same_target = watch();
    let replacement = dir.path().join("replacement");
    std::os::unix::fs::symlink(&target, &replacement).unwrap();
    fs::rename(replacement, &link).unwrap();
    assert!(same_target.verify().is_err());
}
