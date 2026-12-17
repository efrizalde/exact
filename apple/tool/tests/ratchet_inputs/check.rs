use super::tools;
use exact_apple_tool::root;
/// One routine of the core engine for each input a plan selects: the scroll window, the clock
/// arm, list feedback and timer steps.
const INPUT_ROOTS: &[&str] = &[
    "::scroll_window",
    "clock_arm::ClockArm",
    "state::list::feedback::",
    "state::timers::step",
];
const IMAGE_ROOTS: &[&str] = &[
    "exact_scene_images::",
    "exact_images_clock_shown_create",
    "exact_images_clock_shown_take",
    "exact_images_snapshot_source",
];
fn input_roots(symbols: &str) -> Vec<&'static str> {
    INPUT_ROOTS
        .iter()
        .copied()
        .filter(|&root| symbols.contains(root))
        .collect()
}

/// The parameter lists of the engines a demangled symbol table instantiates.
pub fn engines(symbols: &str) -> std::collections::BTreeSet<&str> {
    symbols
        .lines()
        .filter_map(|symbol| {
            let (_, rest) = symbol.split_once("<exact_core_engine::CoreEngine<")?;
            Some(rest.split_once('>')?.0)
        })
        .collect()
}

#[test]
fn input_roots_and_engines_are_read_from_demangled_names() {
    let scroll = "<exact_core_engine::CoreEngine<true, true, true, 7>>::scroll_window";
    assert_eq!(input_roots(scroll), ["::scroll_window"]);
    assert_eq!(
        engines(scroll).into_iter().collect::<Vec<_>>(),
        ["true, true, true, 7"]
    );
    let plain = "archive.a:member.o: <exact_core_engine::CoreEngine<false, false, false, 0>>::open";
    assert!(input_roots(plain).is_empty());
    let both = format!("{scroll}\n{plain}");
    assert_eq!(engines(&both).len(), 2);
}

fn input_symbols(names: [&str; 3]) -> [String; 3] {
    let binaries = names.map(|name| {
        tools::peer(
            name,
            &[
                "-p",
                "exact-apple-tool",
                "--release",
                "--examples",
                "--config",
                "toolchain/device/release.toml",
            ],
        )
    });
    let output = std::process::Command::new("nm")
        // GNU nm drops filename prefixes with -j; -A alone keeps them on both hosts.
        .args(["-A", "-C"])
        .args(&binaries)
        .output()
        .expect("read host symbols; run the unit's prepare command");
    assert!(output.status.success(), "nm refused the prepared hosts");
    let symbols = String::from_utf8(output.stdout).unwrap();
    binaries.map(|binary| {
        let prefix = format!("{}:", binary.display());
        let rows: Vec<_> = symbols
            .lines()
            .filter_map(|line| {
                let row = line.strip_prefix(&prefix)?.trim_start();
                let (address, rest) = row.split_once(char::is_whitespace)?;
                let (_, name) = rest.trim_start().split_once(char::is_whitespace)?;
                address
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
                    .then_some(name.trim_start())
            })
            .collect();
        assert!(
            !rows.is_empty(),
            "nm supplied no symbols for {}; retain filename prefixes",
            binary.display()
        );
        rows.join("\n")
    })
}
fn no_inputs(symbols: &str) -> std::result::Result<(), Vec<&'static str>> {
    let mut reached = input_roots(symbols);
    reached.extend(
        IMAGE_ROOTS
            .iter()
            .chain(&["SceneImageView", "ImageLoader"])
            .copied()
            .filter(|r| symbols.contains(r)),
    );
    if reached.is_empty() {
        Ok(())
    } else {
        Err(reached)
    }
}

pub fn check() {
    let [core, used, images] = input_symbols(["input-core", "input-used", "image-used"]);
    // The real input-enabled constructor is the unconditional-reference seed for this policy.
    assert_eq!(
        input_roots(&used),
        INPUT_ROOTS,
        "the input-enabled seed must be refused naming every input root"
    );
    // The image archive holds the every-link engine, so its probe reaches input roots its plan
    // never selects. The awaited row leaves in the change that selects the engine by plan.
    let awaited: toml::Value = toml::from_str(include_str!("../../../awaited.toml")).unwrap();
    let awaited = awaited
        .get("input_roots")
        .and_then(|rows| rows.get("image_only"))
        .is_some();
    let paid_inputs = input_roots(&images);
    assert_eq!(
        paid_inputs.is_empty(),
        !awaited,
        "an image-only plan reaches input roots {paid_inputs:?}; select the input-free image constructor, or remove [input_roots] image_only from apple/awaited.toml once it reaches none"
    );
    let missing: Vec<_> = IMAGE_ROOTS
        .iter()
        .filter(|r| !images.contains(**r))
        .collect();
    assert!(
        missing.is_empty(),
        "image host lacks roots {missing:?}; update the named roots"
    );
    let refusal = no_inputs(&images).unwrap_err();
    assert!(
        IMAGE_ROOTS.iter().all(|r| refusal.contains(r)),
        "an unconditional image entry must fail naming every image root: {refusal:?}"
    );
    eprintln!("unconditional image roots refused: {refusal:?}");
    assert!(
        no_inputs(&used).is_err(),
        "the seeded unconditional input entry must be refused"
    );
    assert_eq!(
        no_inputs(&core),
        Ok(()),
        "hello reaches input code; select inputs at construction"
    );
    let out = root().join("target/input-links");
    std::fs::create_dir_all(&out).unwrap();
    let image_plan =
        contract::compile_path(&root().join("apple/tool/tests/ratchet_inputs/images.contract"))
            .unwrap();
    let linked = engines(&images);
    assert_eq!(linked.len(), 1, "the image probe links engines {linked:?}");
    let seed = format!("{images}\n<exact_core_engine::CoreEngine<false, false, false, 0>>::open");
    assert_eq!(
        engines(&seed).len(),
        2,
        "a second engine escaped the image probe"
    );
    let image_file = out.join("images.plan");
    std::fs::write(&image_file, image_plan.encode()).unwrap();
    let image_run = std::process::Command::new(tools::peer(
        "image-used",
        &[
            "-p",
            "exact-apple-tool",
            "--release",
            "--examples",
            "--config",
            "toolchain/device/release.toml",
        ],
    ))
    .arg(image_file)
    .output()
    .unwrap();
    assert!(
        image_run.status.success(),
        "{}",
        String::from_utf8_lossy(&image_run.stderr)
    );
    assert!(String::from_utf8_lossy(&image_run.stdout).starts_with("Accepted 1 image rows"));
    for (app, test_id, name, event, expected) in [
        (
            "apps/hello/app.contract",
            "missing",
            "input-core",
            "scroll",
            "AppRefused",
        ),
        // Every session advances its clock; a plan selects only the timers that read it.
        (
            "apps/hello/app.contract",
            "missing",
            "input-core",
            "clock",
            "Accepted",
        ),
        (
            "apps/notes/app.contract",
            "list",
            "input-used",
            "scroll",
            "AppRefused",
        ),
        (
            "apple/tool/tests/ratchet_inputs/scroll.contract",
            "scroll",
            "input-used",
            "scroll",
            "Accepted",
        ),
        (
            "apps/web-fixture/clock/app.contract",
            "count",
            "input-used",
            "clock",
            "Accepted",
        ),
    ] {
        let plan = contract::compile_path(&root().join(app)).unwrap();
        assert_eq!(
            exact_apple_tool::selection::required_inputs(&plan),
            app == "apps/web-fixture/clock/app.contract" || app.ends_with("scroll.contract")
        );
        let delivered = out.join(format!("{name}-{event}.plan"));
        std::fs::write(&delivered, plan.encode()).unwrap();
        let run = std::process::Command::new(tools::peer(
            name,
            &[
                "-p",
                "exact-apple-tool",
                "--release",
                "--examples",
                "--config",
                "toolchain/device/release.toml",
            ],
        ))
        .arg(delivered)
        .arg(event)
        .arg(test_id)
        .output()
        .unwrap();
        assert!(
            run.status.success(),
            "{app}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).starts_with(expected),
            "{app}: {:?}",
            run.stdout
        );
    }
}
