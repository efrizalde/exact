// Share the private build and verification paths with the library.
include!("../src/tool.rs");
#[path = "../src/delivery_fixture.rs"]
mod delivery_fixture;
#[path = "fixtures/modules.rs"]
mod modules_fixture;

#[path = "fixtures/probe_schedule.rs"]
mod probe_schedule;

use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

const CHECKED_ROUTER: &str = "exact_core_engine::routing::checked";
const FORMATTING: &str = "exact_core_eval::format";
const SHARED_NAMESPACES: [&str; 4] = ["serde_json::", "cssparser::", "exact_motion::", "url::"];

fn namespace_token(name: &str, namespace: &str) -> bool {
    name.match_indices(namespace)
        .any(|(index, _)| !name[..index].ends_with(|ch: char| ch == '_' || ch.is_alphanumeric()))
}

fn hello_symbols(symbols: &str) -> Result<()> {
    verify::no_driver(symbols)?;
    let names = symbols
        .lines()
        .filter_map(|line| line.splitn(3, ' ').nth(2));
    for prefix in ["gimli::", "exact_canvas::", "exact_vector::"] {
        if names.clone().any(|name| namespace_token(name, prefix)) {
            return Err(format!("Hello retained a symbol from {prefix}"));
        }
    }
    if symbols.contains(CHECKED_ROUTER) {
        return Err("core-only Hello retained the checked router".into());
    }
    let mut allowed = BTreeMap::new();
    for name in include_str!("hello-symbols.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        *allowed.entry(name).or_insert(0u32) += 1;
    }
    let unexpected: Vec<_> = names
        .filter(|name| SHARED_NAMESPACES.iter().any(|ns| namespace_token(name, ns)))
        .map(symbol_name)
        .filter(|name| {
            let count = allowed.entry(*name).or_default();
            let unexpected = *count == 0;
            *count = count.saturating_sub(1);
            unexpected
        })
        .collect();
    if unexpected.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Hello retained unlisted symbols: {}",
            unexpected.join(", ")
        ))
    }
}

fn symbol_name(name: &str) -> &str {
    // LLVM numbers local copies of a symbol. The census keeps their multiplicity.
    name.strip_suffix(')')
        .and_then(|name| name.rsplit_once(" (."))
        .filter(|(_, suffix)| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
        })
        .map_or(name, |(base, _)| base)
}

#[test]
fn seeded_new_optional_symbols_are_refused() {
    for namespace in SHARED_NAMESPACES {
        let name = format!("{namespace}unexpected_optional_link");
        let error = hello_symbols(&format!("0000000000004000 t {name}")).unwrap_err();
        assert!(error.contains(&name), "{error}");
        println!("{error}");
    }
}

#[test]
fn seeded_reference_receiver_symbol_is_refused() {
    let name = "<&mut serde_json::de::Deserializer<R> as serde_core::de::Deserializer>::unexpected";
    let refusal = hello_symbols(&format!("0000000000004000 t {name}")).unwrap_err();
    assert_eq!(refusal, format!("Hello retained unlisted symbols: {name}"));
    assert!(hello_symbols("0000000000004000 t <app_url::Resolver>::visit").is_ok());
    println!("{refusal}");
}

#[test]
fn forbidden_namespaces_match_whole_tokens() {
    hello_symbols("0000000000004000 t app::my_gimli::decode").unwrap();
    for namespace in ["gimli", "exact_canvas", "exact_vector"] {
        let symbol = format!("0000000000004000 t <&{namespace}::Item>::run");
        assert_eq!(
            hello_symbols(&symbol).unwrap_err(),
            format!("Hello retained a symbol from {namespace}::")
        );
    }
}

fn check_measured(actual: Sizes, measured: Sizes) -> Result<()> {
    let differences: Vec<_> = actual
        .parts()
        .into_iter()
        .zip(measured.parts())
        .filter(|((_, actual), (_, measured))| actual != measured)
        .map(|((part, actual), (_, measured))| format!("{part}: {actual} B, measured {measured} B"))
        .collect();
    if differences.is_empty() {
        Ok(())
    } else {
        Err(differences.join(", "))
    }
}

fn target_config_fixture(directory: &Path) -> PathBuf {
    use std::{env, os::unix::fs::symlink};

    let cargo_home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::home_dir().unwrap().join(".cargo"));
    let fixture = directory.join("cargo-home");
    fs::create_dir(&fixture).unwrap();
    for name in ["registry", "git"] {
        let source = cargo_home.join(name);
        if source.exists() {
            symlink(source, fixture.join(name)).unwrap();
        }
    }
    fixture
}

fn cargo_plan_setting(home: &Path, wrong_plan: &Path, force: bool) {
    let path = toml::Value::String(wrong_plan.to_str().unwrap().into());
    let setting = if force {
        format!("{{ value = {path}, force = true, relative = true }}")
    } else {
        path.to_string()
    };
    fs::write(
        home.join("config.toml"),
        format!(
            "[target.aarch64-linux-android]\nrustflags = ['-Cforce-unwind-tables=yes']\n[env]\nEXACT_REMAP_ROOT = {{ value = '', force = true }}\nEXACT_ANDROID_PLAN = {setting}\n",
        ),
    )
    .unwrap();
}

fn cargo_receipt(directory: &Path, command: &std::process::Command) -> std::ffi::OsString {
    use std::{env, os::unix::fs::PermissionsExt};

    let cargo = directory.join("cargo");
    fs::write(
        &cargo,
        r#"#!/bin/sh
if [ "$1" = build ] && [ "$2" = --message-format=json ]; then
    if [ "$EXACT_TEST_DROP_PLAN" = 1 ]; then
        for argument do
            shift
            case "$argument" in
                --config=env.EXACT_ANDROID_PLAN.*) ;;
                *) set -- "$@" "$argument" ;;
            esac
        done
    fi
    "$EXACT_TEST_CARGO" "$@" > "$EXACT_TEST_MESSAGES"
    status=$?
    cat "$EXACT_TEST_MESSAGES"
    exit "$status"
fi
exec "$EXACT_TEST_CARGO" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o755)).unwrap();
    let path = command
        .get_envs()
        .find(|(name, _)| *name == "PATH")
        .unwrap();
    env::join_paths(
        std::iter::once(directory.to_path_buf()).chain(env::split_paths(path.1.unwrap())),
    )
    .unwrap()
}

fn hello_receipt(workspace: &Path, messages: &str) -> (PathBuf, bool) {
    let manifest = workspace.join("android/hello/Cargo.toml");
    let library = build::hello_artifact(workspace, "android/hello/Cargo.toml", messages).unwrap();
    let artifact = messages
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|message| {
            message["reason"] == "compiler-artifact"
                && message["manifest_path"].as_str().map(Path::new) == Some(&manifest)
                && message["target"]["name"] == "hello_android"
        })
        .unwrap();
    (library, artifact["fresh"].as_bool().unwrap())
}

fn link_test_plan(
    workspace: &Path,
    sdk: &sdk::Sdk,
    cache: &Path,
    plan: &Path,
) -> (PathBuf, bool, String) {
    let command = build::hello_link_command(
        || build::cargo(workspace, sdk),
        workspace,
        cache,
        &sdk.clang,
        plan,
    )
    .unwrap();
    let (library, messages) =
        build::export_hello(workspace, Path::new(HELLO), plan, command).unwrap();
    let (_, fresh) = hello_receipt(workspace, &messages);
    (library, fresh, messages)
}

fn generated_hello_links(messages: &str) -> String {
    let rows: Vec<serde_json::Value> = messages
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let package = &rows
        .iter()
        .find(|row| {
            row["reason"] == "compiler-artifact" && row["target"]["name"] == "hello_android"
        })
        .unwrap()["package_id"];
    let script = rows
        .iter()
        .find(|row| row["reason"] == "build-script-executed" && row["package_id"] == *package)
        .unwrap();
    let output = Path::new(script["out_dir"].as_str().unwrap());
    fs::read_to_string(output.join("links.rs")).unwrap()
}

fn selected_link(source: &str, field: &str) -> Result<()> {
    let assignment = format!("{field}: Some(");
    if source
        .lines()
        .filter(|line| line.trim_start().starts_with(&assignment))
        .count()
        == 1
    {
        Ok(())
    } else {
        Err(format!(
            "compiled Android plan must select {field} exactly once"
        ))
    }
}

type Locked = std::collections::BTreeSet<(String, String, Option<String>, Option<String>)>;

fn locked_packages(lockfile: &Path) -> Locked {
    let lock: toml::Table = fs::read_to_string(lockfile).unwrap().parse().unwrap();
    let text =
        |package: &toml::Value, key| package.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            let name = text(package, "name").unwrap();
            let version = text(package, "version").unwrap();
            (
                name,
                version,
                text(package, "source"),
                text(package, "checksum"),
            )
        })
        .collect()
}

fn signed_plan(sdk: &sdk::Sdk, apk: &Path) -> Vec<u8> {
    let payload = sdk
        .command(Path::new("/usr/bin/unzip"))
        .arg("-p")
        .arg(apk)
        .arg(PLAN)
        .output()
        .unwrap();
    assert!(
        payload.status.success(),
        "{}",
        String::from_utf8_lossy(&payload.stderr)
    );
    payload.stdout
}

/// Each fixture publishes a control APK through the CLI's build path, its optional plan staged
/// for both linking and signing; each seed then links through that path into the control's
/// directory. The fixture is no shipped product: it may link what its plan selects, so its
/// ceiling is Hello's with 2 MiB more APK and library bytes and a page more ZIP alignment.
fn optional_hello_plans(
    workspace: &Path,
    sdk: &sdk::Sdk,
    cache: &Path,
    fixtures: &Path,
    hello: Sizes,
) {
    const ROOM: u64 = 2 << 20;
    let ceiling = Sizes {
        apk: hello.apk + ROOM,
        library: hello.library + ROOM,
        zip_overhead: hello.zip_overhead + PAGE,
        ..hello
    };
    let original = workspace.join("android/hello");
    let fixture = fixtures.join("selector-seed");
    fs::create_dir_all(fixture.join("src")).unwrap();
    let fixture = fixture.canonicalize().unwrap();
    fs::copy(original.join("src/lib.rs"), fixture.join("src/lib.rs")).unwrap();
    let root: toml::Table = fs::read_to_string(workspace.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let mut recipe: toml::Table = fs::read_to_string(original.join("Cargo.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let settings = root["workspace"]["package"].clone();
    recipe.insert(
        "workspace".into(),
        toml::Value::Table(toml::Table::from_iter([
            ("package".into(), settings),
            ("resolver".into(), root["workspace"]["resolver"].clone()),
        ])),
    );
    recipe.insert("profile".into(), root["profile"].clone());
    if let Some(patch) = root.get("patch") {
        recipe.insert("patch".into(), patch.clone());
    }
    let absolutize = |deps: &mut toml::Value| {
        for (_, dependency) in deps.as_table_mut().unwrap().iter_mut() {
            // A registry dependency resolves from the copied lockfile.
            let Some(path) = dependency.get("path").and_then(toml::Value::as_str) else {
                continue;
            };
            let path = original.join(path).canonicalize().unwrap();
            dependency["path"] = toml::Value::String(path.to_str().unwrap().into());
        }
    };
    absolutize(recipe.get_mut("build-dependencies").unwrap());
    absolutize(&mut recipe["target"]["cfg(target_os = \"android\")"]["dependencies"]);
    let manifest = fixture.join("Cargo.toml");
    fs::write(&manifest, toml::to_string(&recipe).unwrap()).unwrap();
    fs::copy(workspace.join("Cargo.lock"), fixture.join("Cargo.lock")).unwrap();
    // Cargo prunes the other members' entries and keeps each version the checkout selected.
    sdk::run(
        build::cargo(workspace, sdk)
            .args([
                "metadata",
                "--offline",
                "--format-version",
                "1",
                "--manifest-path",
            ])
            .arg(&manifest),
        "resolve the temporary Android Hello fixture from the copied lockfile",
    )
    .unwrap();
    let copied = locked_packages(&workspace.join("Cargo.lock"));
    let resolved = locked_packages(&fixture.join("Cargo.lock"));
    let changed: Vec<_> = resolved.difference(&copied).collect();
    assert!(
        changed.is_empty() && resolved.len() > 50,
        "the fixture selects packages the checkout's lockfile does not: {changed:?}"
    );
    let script = fs::read_to_string(original.join("build.rs")).unwrap();
    let link = |workspace: &Path, sdk: &sdk::Sdk, plan: &Path| {
        let mut command = build::staged_hello_command(
            || build::cargo(workspace, sdk),
            workspace,
            &sdk.clang,
            plan,
        )?;
        command
            .arg("--manifest-path")
            .arg(&manifest)
            .arg("--target-dir")
            .arg(cache.parent().unwrap());
        build::export_hello(workspace, &manifest, plan, command)
    };
    for (field, authored) in [
        ("runner.components", "component App\n  view\n    column\n      Child(label=\"first\")\n      Child(label=\"second\")\ncomponent Child\n  props\n    label: string\n  view\n    text label\n"),
        ("runner.geometry", "component App\n  state height = 0\n  action measure\n    height = frame(\"box\").height\n  view\n    column id=\"box\"\n      button press=measure\n        text `${height}`\n"),
        ("runner.keyframes", "keyframes bolden\n  from font-weight=300\n  to font-weight=700\nkeyframes appear\n  from opacity=0\n  to opacity=1\ncomponent App\n  view\n    text \"hello\" animation=\"appear 300ms both\"\n"),
        ("runner.text_axes", TEXT_AXES),
    ] {
        let source = fixtures.join(format!("{field}.contract"));
        let plan = source.with_extension("plan");
        fs::write(&source, authored).unwrap();
        build::compile_plan(workspace, sdk, &source, &plan).unwrap();
        let (_, _, messages) = link_test_plan(workspace, sdk, cache, &plan);
        let links = generated_hello_links(&messages);
        selected_link(&links, field).unwrap();
        // Only a moving font row needs the font-axis engine: the opacity animation omits it.
        assert_eq!(
            links.contains("runner.text_axes"),
            field == "runner.text_axes",
            "{field}: {links}"
        );
        let name = field.strip_prefix("runner.").unwrap();
        let directory = fixtures.join(format!("selector-{name}"));
        let publish = || {
            let inputs = build::Inputs {
                app: &source,
                ceiling,
                delivery: None,
                modules: Vec::new(),
            };
            build::build_with(Product::Hello, &directory, inputs, link)
        };
        fs::write(fixture.join("build.rs"), &script).unwrap();
        let sizes = publish().unwrap();
        let control = directory.join(Product::Hello.apk_name());
        assert!(
            signed_plan(sdk, &control) == fs::read(&plan).unwrap(),
            "the {name} control must sign the plan it links"
        );
        let published = fs::read(&control).unwrap();
        println!(
            "{field} control APK published: {} B, library {} B",
            sizes.apk, sizes.library
        );
        let anchor = [format!("{field}, "), format!(", {field}")]
            .into_iter()
            .find(|anchor| script.contains(anchor.as_str()))
            .unwrap();
        assert_eq!(script.matches(&anchor).count(), 1);
        fs::write(fixture.join("build.rs"), script.replace(&anchor, "")).unwrap();
        let refusal = publish().unwrap_err();
        let expected = format!(
            "Error: \"Hello's product links do not admit its plan: missing links: {name}; supply these capability links\""
        );
        assert!(refusal.lines().any(|line| line.trim() == expected), "{refusal}");
        assert!(
            fs::read(&control).unwrap() == published,
            "the {name} seed changed its control APK"
        );
        println!("accepted {field}; build script refused missing links: {name}");
    }
    // A keyframes rule that moves font-weight needs the engine, as a transition does.
    let source = fixtures.join("font-weight-keyframes.contract");
    let plan = source.with_extension("plan");
    fs::write(&source, FONT_KEYFRAMES).unwrap();
    build::compile_plan(workspace, sdk, &source, &plan).unwrap();
    let links = generated_hello_links(&link_test_plan(workspace, sdk, cache, &plan).2);
    selected_link(&links, "runner.keyframes").unwrap();
    selected_link(&links, "runner.text_axes").unwrap();
    println!("font-weight keyframes select runner.text_axes");
    // A transition that moves only opacity does not.
    let opacity = fixtures.join("opacity-transition.contract");
    fs::write(&opacity, OPACITY_TRANSITION).unwrap();
    let opacity_plan = opacity.with_extension("plan");
    build::compile_plan(workspace, sdk, &opacity, &opacity_plan).unwrap();
    let links = generated_hello_links(&link_test_plan(workspace, sdk, cache, &opacity_plan).2);
    assert!(!links.contains("runner.text_axes"), "{links}");
    println!("opacity transition omits runner.text_axes");

    // A dynamic animation binding conservatively keeps runner.text_axes when any declared
    // keyframe moves a font row.
    let dynamic = fixtures.join("dynamic-keyframes.contract");
    fs::write(&dynamic, DYNAMIC_KEYFRAMES).unwrap();
    let dynamic_plan = dynamic.with_extension("plan");
    build::compile_plan(workspace, sdk, &dynamic, &dynamic_plan).unwrap();
    let links = generated_hello_links(&link_test_plan(workspace, sdk, cache, &dynamic_plan).2);
    selected_link(&links, "runner.keyframes").unwrap();
    selected_link(&links, "runner.text_axes").unwrap();
    println!("dynamic animation binding conservatively selects runner.text_axes");

    // Seed: deriving the engine from any animation links it for the opacity-only plan.
    let any = "    if moves_font(&plan) {\n";
    assert_eq!(script.matches(any).count(), 1);
    let seeded = script.replace(
        any,
        "    if !plan.keyframes.is_empty() || moves_font(&plan) {\n",
    );
    fs::write(fixture.join("build.rs"), seeded).unwrap();
    let (_, messages) = link(workspace, sdk, &fixtures.join("runner.keyframes.plan")).unwrap();
    assert!(generated_hello_links(&messages).contains("runner.text_axes"));
    println!("any-animation seed refused: it links runner.text_axes for the opacity plan");

    // Seed: inspecting all declared keyframes instead of resolving constant animation bindings
    // links runner.text_axes when `bolden` is declared but only `appear` is played.
    let anim_arm = "                Some(s) => Animations::parse(s)\n                    .map_or(true, |l| l.0.iter().any(|a| kf_font(Some(&a.name)))),";
    assert_eq!(script.matches(anim_arm).count(), 1);
    fs::write(
        fixture.join("build.rs"),
        script.replace(anim_arm, "                Some(_) => kf_font(None),"),
    )
    .unwrap();
    let (_, messages) = link(workspace, sdk, &fixtures.join("runner.keyframes.plan")).unwrap();
    assert!(generated_hello_links(&messages).contains("runner.text_axes"));
    println!("unused-keyframe seed refused: it links runner.text_axes for unused bolden");

    // Seed: deriving the engine from any transition links it for the opacity transition.
    let any = "(BindingKind::Style, Some(StyleId::Transition)) => val.is_none_or(|s| {";
    assert_eq!(script.matches(any).count(), 1);
    fs::write(
        fixture.join("build.rs"),
        script.replace(
            any,
            "(BindingKind::Style, Some(StyleId::Transition)) => true || val.is_none_or(|s| {",
        ),
    )
    .unwrap();
    let (_, messages) = link(workspace, sdk, &opacity_plan).unwrap();
    assert!(generated_hello_links(&messages).contains("runner.text_axes"));
    println!("any-transition seed refused: it links runner.text_axes for the opacity transition");

    // Seed: a script that never derives the font-axis requirement links the moving plan
    // without its engine.
    let derived = "        required.runner.text_axes = Links::ALL.runner.text_axes;\n";
    assert_eq!(script.matches(derived).count(), 1);
    fs::write(fixture.join("build.rs"), script.replace(derived, "")).unwrap();
    let (_, messages) = link(workspace, sdk, &fixtures.join("runner.text_axes.plan")).unwrap();
    let error = selected_link(&generated_hello_links(&messages), "runner.text_axes").unwrap_err();
    println!("underived font-axis seed refused: {error}");
}

const HELLO: &str = "android/hello/Cargo.toml";

/// A plan whose keyframes move `font-weight`.
const FONT_KEYFRAMES: &str = "keyframes bolden\n  from font-weight=300\n  to font-weight=700\ncomponent App\n  view\n    text \"hello\" animation=\"bolden 300ms both\"\n";

/// A plan with a dynamic animation binding alongside a font-weight keyframe declaration.
const DYNAMIC_KEYFRAMES: &str = "keyframes bolden\n  from font-weight=300\n  to font-weight=700\nkeyframes appear\n  from opacity=0\n  to opacity=1\ncomponent App\n  state bold = false\n  action toggle\n    bold = !bold\n  view\n    button press=toggle\n      text \"hello\" animation=(bold ? \"bolden 300ms both\" : \"appear 300ms both\")\n";

/// A plan whose transition moves only `opacity`.
const OPACITY_TRANSITION: &str = "component App\n  state faded = false\n  action toggle\n    faded = !faded\n  view\n    button press=toggle opacity=(faded ? 0.5 : 1) transition=\"opacity 300ms\"\n      text \"hello\"\n";

/// A plan whose transition moves `font-weight`, which only the runner's font-axis engine plays.
const TEXT_AXES: &str = "component App\n  state bold = false\n  action toggle\n    bold = !bold\n  view\n    button press=toggle\n      text \"hello\" font-weight=(bold ? 700 : 300) transition=\"font-weight 300ms\"\n";

/// Hello built from an app with `delivery.json` links the delivery entry points, stores the
/// bootstrap, and is measured against its own ledger row, which plain Hello's row would refuse.
#[test]
#[ignore = "requires the Android SDK, NDK, and JDK"]
fn hourly_builds_an_opted_in_hello_against_its_delivery_row() {
    use delivery_fixture::{app_with, key, now, signed_root, DAY};
    let workspace = workspace().unwrap();
    let ledger = ledger::Ledger::read(include_str!("../../ledger.toml")).unwrap();
    let output = std::env::var_os("CARGO_TARGET_DIR")
        .map(|target| workspace.join(target))
        .unwrap_or_else(std::env::temp_dir);
    let scratch = tempfile::tempdir_in(output).unwrap();
    let app = app_with(&signed_root(&key(), now() - DAY));
    let source = app.path().join("app.contract");
    fs::copy(workspace.join("apps/hello/app.contract"), &source).unwrap();
    let delivery = delivery::inputs(&workspace, Product::Hello, app.path()).unwrap();
    let bootstrap = delivery.as_ref().unwrap().bootstrap.len() as u64;
    let inputs = build::Inputs {
        app: &source,
        ceiling: ledger.delivery_ceiling(),
        delivery,
        modules: Vec::new(),
    };
    let sizes = build::build_with(
        Product::Hello,
        scratch.path(),
        inputs,
        |workspace, sdk, plan| build::link_hello_with(workspace, sdk, plan, true),
    )
    .unwrap();
    println!("opted-in Hello {sizes:?}, bootstrap {bootstrap} B");
    check_measured(sizes, ledger.delivery_measured()).unwrap();
    assert!(sizes.check(ledger.ceiling(Product::Hello)).is_err());
    assert!(
        sizes.plan > bootstrap,
        "the bootstrap is counted with the plan"
    );
}

/// An APK built with a resolved notifications `local` slice carries its delivery receiver,
/// unexported, in the binary manifest `aapt2` linked into the signed APK.
#[test]
#[ignore = "requires the Android SDK and JDK"]
fn hourly_links_module_manifest_fragments_into_the_apk() {
    let workspace = workspace().unwrap();
    let output = std::env::var_os("CARGO_TARGET_DIR")
        .map(|target| workspace.join(target))
        .unwrap_or_else(std::env::temp_dir);
    let scratch = tempfile::tempdir_in(output).unwrap();
    let modules = modules_fixture::notifications_local();
    build(Product::Reference, scratch.path(), &modules).unwrap();
    let sdk = sdk::Sdk::resolve(&workspace, false).unwrap();
    let apk = scratch.path().join(Product::Reference.apk_name());
    let tree = sdk::run(
        sdk.command(&sdk.aapt2)
            .args(["dump", "xmltree", "--file", "AndroidManifest.xml"])
            .arg(&apk),
        "dump the APK manifest",
    )
    .unwrap();
    let elements: Vec<&str> = tree.split("E: ").collect();
    let receiver = elements
        .iter()
        .find(|element| {
            element.starts_with("receiver") && element.contains(modules_fixture::RECEIVER)
        })
        .unwrap_or_else(|| panic!("no delivery receiver in the APK manifest:\n{tree}"));
    assert!(
        receiver.contains("android:exported(0x01010010)=false"),
        "{receiver}"
    );
    assert!(
        tree.contains("android.permission.POST_NOTIFICATIONS"),
        "{tree}"
    );
}

#[test]
#[ignore = "requires the Android SDK, NDK, and JDK"]
fn hourly_builds_and_verifies_both_apks() {
    let workspace = workspace().unwrap();
    let start = Instant::now();
    let sdk = sdk::Sdk::resolve(&workspace, true).unwrap();
    let elapsed = start.elapsed();
    println!("Android preflight: {:.3} s", elapsed.as_secs_f64());
    assert!(elapsed.as_secs_f64() < 1.0, "preflight took {elapsed:?}");
    for tool in [&sdk.d8, &sdk.apksigner] {
        let command = sdk.command(tool);
        let (_, path) = command
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .unwrap();
        assert_eq!(
            std::env::split_paths(path.unwrap()).next().as_deref(),
            sdk.javac.parent()
        );
    }

    let ledger = ledger::Ledger::read(include_str!("../../ledger.toml")).unwrap();
    let output = std::env::var_os("CARGO_TARGET_DIR")
        .map(|target| workspace.join(target))
        .unwrap_or_else(std::env::temp_dir);
    let scratch = tempfile::tempdir_in(output).unwrap();
    let wrong_plan = scratch.path().join("lists.plan");
    sdk::run(
        build::cargo(&workspace, &sdk)
            .args([
                "run",
                "--locked",
                "-p",
                "contract",
                "--bin",
                "contract",
                "--",
                "build",
                "apps/apple-list/app.contract",
                "--target",
                "ios",
                "-o",
            ])
            .arg(&wrong_plan),
        "compile the plan that asks for unselected links",
    )
    .unwrap();
    let cargo_fixture = tempfile::tempdir().unwrap();
    let cargo_home = target_config_fixture(cargo_fixture.path());
    cargo_plan_setting(&cargo_home, &wrong_plan, true);
    let cargo = build::cargo(&workspace, &sdk);
    let path = cargo_receipt(cargo_fixture.path(), &cargo);
    let messages = cargo_fixture.path().join("cargo-messages.jsonl");
    let core = scratch.path().join("signed-hello.plan");
    build::compile_plan(
        &workspace,
        &sdk,
        Path::new("apps/hello/app.contract"),
        &core,
    )
    .unwrap();
    let core = fs::read(&core).unwrap();
    for product in [Product::Reference, Product::Hello] {
        let start = Instant::now();
        let name = match product {
            Product::Hello => "hello",
            Product::Reference => "reference",
        };
        let build = |drop_plan: bool| {
            let mut cli = sdk.command(Path::new(env!("CARGO_BIN_EXE_exact-android-tool")));
            cli.env("PATH", &path)
                .env("CARGO_HOME", &cargo_home)
                .env("EXACT_TEST_CARGO", cargo.get_program())
                .env("EXACT_TEST_MESSAGES", &messages)
                .env("EXACT_TEST_DROP_PLAN", if drop_plan { "1" } else { "0" })
                .env("RUSTC_WORKSPACE_WRAPPER", "/usr/bin/env")
                .args(["build", name])
                .arg(scratch.path());
            sdk::run(&mut cli, "build and sign an APK through the CLI")
        };
        let output = build(false).unwrap();
        let artifact = scratch.path().join(product.apk_name());
        if matches!(product, Product::Hello) {
            assert!(
                signed_plan(&sdk, &artifact) == core,
                "the forced-table Cargo setting changed the signed plan"
            );
        }
        let sizes =
            verify::verify_apk(&sdk, &artifact, product, ledger.ceiling(product), false).unwrap();
        assert!(
            output.trim_end().ends_with(&format!("{sizes:?}")),
            "{output}"
        );
        check_measured(sizes, ledger.measured(product)).unwrap();
        if matches!(product, Product::Hello) {
            fs::remove_file(&messages).unwrap();
            cargo_plan_setting(&cargo_home, &wrong_plan, false);
            let repeated = build(false).unwrap();
            assert!(
                signed_plan(&sdk, &artifact) == core,
                "the scalar Cargo setting changed the signed plan"
            );
            assert!(
                repeated.trim_end().ends_with(&format!("{sizes:?}")),
                "{repeated}"
            );
            let (_, fresh) = hello_receipt(&workspace, &fs::read_to_string(&messages).unwrap());
            assert!(
                fresh,
                "unchanged Hello CLI build must reuse the linked cdylib"
            );
            println!("unchanged Hello CLI cdylib: fresh={fresh}");
            assert!(
                generated_hello_links(&fs::read_to_string(&messages).unwrap())
                    .contains("routes: None"),
                "core-only Hello must omit routes"
            );
            let signed = fs::read(&artifact).unwrap();
            cargo_plan_setting(&cargo_home, &wrong_plan, true);
            let refusal = build(true).unwrap_err();
            assert!(
                refusal.contains("missing links: requests, lists"),
                "{refusal}"
            );
            assert_eq!(fs::read(&artifact).unwrap(), signed);
            println!("forced Cargo plan seed refused: missing links: requests, lists");
            let shifted = Sizes {
                library: sizes.library - 592,
                zip_overhead: sizes.zip_overhead + 592,
                ..sizes
            };
            shifted.check(ledger.ceiling(product)).unwrap();
            let refusal = check_measured(sizes, shifted).unwrap_err();
            assert!(
                refusal.starts_with("library:") && refusal.contains(", zip_overhead:"),
                "{refusal}"
            );
            println!("measurement transfer refused: {refusal}");
        }
        assert_eq!(sizes.apk, artifact.metadata().unwrap().len());
        assert_eq!(
            sizes.apk,
            sizes.library
                + sizes.dex
                + sizes.resources
                + sizes.plan
                + sizes.signature
                + sizes.zip_overhead
        );
        assert_eq!(sizes.library > 0, matches!(product, Product::Hello));
        assert_eq!(sizes.plan > 0, matches!(product, Product::Hello));
        assert!(sizes.dex > 0 && sizes.resources > 0 && sizes.signature > 0);
        println!(
            "{product:?} {sizes:?} ({:.3} s)",
            start.elapsed().as_secs_f64()
        );
        if matches!(product, Product::Reference) {
            let ceiling = ledger.ceiling(product);
            let mut bytes = fs::read(&artifact).unwrap();
            let dex: Vec<_> = bytes
                .windows(4)
                .enumerate()
                .filter_map(|(index, magic)| (magic == b"dex\n").then_some(index))
                .collect();
            let [offset] = dex.as_slice() else {
                panic!("expected one stored DEX payload")
            };
            bytes[offset + 8] ^= 1;
            let damaged = scratch.path().join("damaged.apk");
            fs::write(&damaged, bytes).unwrap();
            let error = verify::verify_apk(&sdk, &damaged, product, ceiling, false).unwrap_err();
            assert!(error.starts_with("verify APK signature failed"), "{error}");
            println!("signed payload seed refused: {error}");
        }
    }

    let hello = scratch.path().join(Product::Hello.apk_name());
    let verified = fs::read(&hello).unwrap();
    let shipped = || build::Inputs {
        app: Path::new("apps/hello/app.contract"),
        ceiling: ledger.ceiling(Product::Hello),
        delivery: None,
        modules: Vec::new(),
    };
    let error =
        build::build_with(Product::Hello, scratch.path(), shipped(), old_hello_recipe).unwrap_err();
    assert!(error.contains("apk exceeds its ledger ceiling"), "{error}");
    assert!(
        error.contains("library exceeds its ledger ceiling"),
        "{error}"
    );
    assert_eq!(fs::read(&hello).unwrap(), verified);
    println!("old recipe refused: {error}");

    let refusal = build::build_with(
        Product::Hello,
        scratch.path(),
        shipped(),
        |workspace, sdk, _| build::link_hello(workspace, sdk, &wrong_plan),
    )
    .unwrap_err();
    assert!(
        refusal.contains("Hello's product links do not admit its plan"),
        "{refusal}"
    );
    assert!(
        refusal.contains("missing links: requests, lists"),
        "{refusal}"
    );
    assert_eq!(fs::read(&hello).unwrap(), verified);
    println!("unselected plan seed refused: missing links: requests, lists");

    let source = scratch.path().join("routed.contract");
    fs::write(
        &source,
        "routes nav\n  home \"/\"\n  detail \"/detail\"\ncomponent App\n  view\n    text \"Routed\"\n",
    )
    .unwrap();
    let routed = scratch.path().join("routed.plan");
    build::compile_plan(&workspace, &sdk, &source, &routed).unwrap();

    // The library is linked from the plan the APK stages and signs, or nothing is signed.
    let refusal = build::build_with(
        Product::Hello,
        scratch.path(),
        shipped(),
        |workspace, sdk, _| build::link_hello(workspace, sdk, &routed),
    )
    .unwrap_err();
    assert!(
        refusal.starts_with("Hello's library admitted plan ")
            && refusal.ends_with("; link the staged plan"),
        "{refusal}"
    );
    assert_eq!(fs::read(&hello).unwrap(), verified);
    // Seed: a check against the plan handed to the link accepts the routed library.
    let (_, messages) = build::link_hello(&workspace, &sdk, &routed).unwrap();
    let routed_digest = {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(fs::read(&routed).unwrap()))
    };
    assert_eq!(build::admitted_plan(&messages).unwrap(), routed_digest);
    println!("mismatched plan refused: {refusal}");
    let core = scratch.path().join("warm-hello.plan");
    assert!(!core.to_str().unwrap().contains(['\r', '\n']));
    build::compile_plan(
        &workspace,
        &sdk,
        Path::new("apps/hello/app.contract"),
        &core,
    )
    .unwrap();
    let newline = scratch.path().join("unwatchable\nhello.plan");
    fs::copy(&core, &newline).unwrap();
    let cache = build::link_cache(build::cargo(&workspace, &sdk)).unwrap();
    let export = |plan| {
        let command = build::hello_link_command(
            || build::cargo(&workspace, &sdk),
            &workspace,
            &cache,
            &sdk.clang,
            plan,
        )
        .unwrap();
        build::export_hello(&workspace, Path::new(HELLO), plan, command)
            .unwrap()
            .0
    };
    let (routed_library, core_library) = std::thread::scope(|scope| {
        let routed_link = scope.spawn(|| export(&routed));
        let core_link = scope.spawn(|| export(&newline));
        (routed_link.join().unwrap(), core_link.join().unwrap())
    });
    let symbols = build::linked_symbols(&sdk, &routed_library).unwrap();
    assert!(
        symbols.contains(CHECKED_ROUTER),
        "the routed plan must link the checked router"
    );
    hello_symbols(&build::linked_symbols(&sdk, &core_library).unwrap()).unwrap();

    let (library, fresh, _) = link_test_plan(&workspace, &sdk, &cache, &core);
    assert!(!fresh, "switching to the watched plan path must rebuild");
    assert!(!build::linked_symbols(&sdk, &library)
        .unwrap()
        .contains(FORMATTING));
    let (_, fresh, _) = link_test_plan(&workspace, &sdk, &cache, &core);
    assert!(
        fresh,
        "the unchanged plan at the watched path must be fresh"
    );
    fs::write(
        &source,
        "component App\n  view\n    text formatNumber(3, \"decimal\")\n",
    )
    .unwrap();
    let format = scratch.path().join("format.plan");
    build::compile_plan(&workspace, &sdk, &source, &format).unwrap();
    fs::copy(format, &core).unwrap();
    let (library, fresh, _) = link_test_plan(&workspace, &sdk, &cache, &core);
    assert!(!fresh, "rewriting the watched plan in place must rebuild");
    assert!(
        build::linked_symbols(&sdk, &library)
            .unwrap()
            .contains(FORMATTING),
        "a warm link must select the formatter after the plan changes at the same path"
    );
    println!("watched plan cdylib: unchanged fresh=true, rewritten fresh={fresh}");

    fs::copy(&core, &newline).unwrap();
    let (library, _, _) = link_test_plan(&workspace, &sdk, &cache, &newline);
    assert!(build::linked_symbols(&sdk, &library)
        .unwrap()
        .contains(FORMATTING));
    let (_, fresh, _) = link_test_plan(&workspace, &sdk, &cache, &newline);
    assert!(
        !fresh,
        "the newline path must keep Cargo rerunning the build script"
    );
    println!("newline-path fallback cdylib: unchanged fresh={fresh}");
    optional_hello_plans(
        &workspace,
        &sdk,
        &cache,
        scratch.path(),
        ledger.ceiling(Product::Hello),
    );
    assert!(
        fs::read(hello).unwrap() == verified,
        "selector seeds changed the signed Hello APK"
    );
}

/// Links the old Hello example, which reads no plan. It reports the staged plan, as Hello's
/// build script would, so that the ledger is what refuses it.
fn old_hello_recipe(workspace: &Path, sdk: &sdk::Sdk, staged: &Path) -> Result<(PathBuf, String)> {
    let messages = sdk::run(
        build::cargo(workspace, sdk)
            .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &sdk.clang)
            .args([
                "rustc",
                "--locked",
                "--release",
                "--message-format=json",
                "--target",
                sdk::RUST_TARGET,
                "-p",
                "exact-android-session",
                "--example",
                "hello_android",
                "--",
                "-C",
                "strip=none",
                "-C",
            ])
            .arg(format!(
                "link-arg=-Wl,--gc-sections,-z,max-page-size={PAGE}"
            )),
        "link the old Hello release fixture",
    )?;
    let library = build::hello_artifact(workspace, "android/session/Cargo.toml", &messages)?;
    let error = hello_symbols(&build::linked_symbols(sdk, &library)?).unwrap_err();
    assert_eq!(error, "Hello retained a symbol from gimli::");
    println!("unselected symbol seed refused: {error}");
    use sha2::{Digest, Sha256};
    let digest = format!("{:x}", Sha256::digest(fs::read(staged).unwrap()));
    let record = serde_json::json!({
        "reason": "build-script-executed",
        "env": [["EXACT_ANDROID_PLAN_SHA256", digest]],
    });
    Ok((library, format!("{messages}\n{record}")))
}

#[test]
fn names_unsupported_build_options_before_creating_output() {
    use std::process::Command;

    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path().join("apk");
    for option in [
        "Gradle",
        "AAB",
        "bundletool",
        "R8",
        "ProGuard",
        "Kotlin",
        "--abi",
        "toolchain-pack",
        "--signing-key",
        "install",
        "launch",
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
            .args(["build", "hello"])
            .arg(&directory)
            .arg(option)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(error.contains(option), "expected {option:?} in {error:?}");
        assert!(!directory.exists());
    }
    let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
        .current_dir(scratch.path())
        .env("ANDROID_HOME", scratch.path().join("missing-sdk"))
        .args(["build", "hello", "--signing-key"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(
        error.contains("--signing-key") && error.contains("option"),
        "{error}"
    );
    assert!(!scratch.path().join("--signing-key").exists());
}

#[test]
fn refuses_checkout_output_before_sdk_lookup_or_creation() {
    use std::{os::unix::fs::symlink, path::Path, process::Command};

    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().unwrap();
    let link = scratch.path().join("checkout-link");
    symlink(workspace.join("android/session"), &link).unwrap();
    for directory in [workspace.join("android/session"), link.join("new-output")] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact-android-tool"))
            .env("ANDROID_HOME", scratch.path().join("missing-sdk"))
            .args(["build", "reference"])
            .arg(directory)
            .output()
            .unwrap();
        assert!(!result.status.success());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            error.contains("checkout") && error.contains("target/"),
            "{error}"
        );
    }
    assert!(!link.join("new-output").exists());
}
