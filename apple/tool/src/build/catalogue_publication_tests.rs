use super::*;
use std::{
    io::{BufRead, BufReader},
    os::unix::process::ExitStatusExt,
    process::{Command, Stdio},
    time::Instant,
};

const CHILD: &str = "EXACT_TEST_CATALOGUE_PUBLICATION";
const COUNT: usize = 34;
const INTERRUPT_POINT: &str = "fixture ready to interrupt";

#[test]
#[ignore = "compiles 34 real fixture archives and interrupts publication"]
fn interrupted_catalogue_rebuilds_only_missing_archives() {
    if let Some(directory) = std::env::var_os(CHILD).map(PathBuf::from) {
        interrupt_publication(&directory);
    }
    let base = root()
        .join(SKELIOS)
        .join(format!("catalogue-publication-{}", std::process::id()));
    let _cleanup = prebuilt::Building(base.clone());
    let mut rebuilds = Vec::new();
    for completed in [18, 29] {
        let directory = base.join(completed.to_string());
        fixture_source(&directory);
        let started = Instant::now();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "build::catalogue::publication_tests::interrupted_catalogue_rebuilds_only_missing_archives",
                "--ignored",
                "--nocapture",
            ])
            .env(CHILD, &directory)
            .env("EXACT_TEST_COMPLETE_ARCHIVES", completed.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = Vec::new();
        for line in BufReader::new(child.stderr.take().unwrap()).lines() {
            let line = line.unwrap();
            if line == INTERRUPT_POINT {
                child.kill().unwrap();
                break;
            }
            output.push(line);
        }
        assert_eq!(
            child.wait().unwrap().signal(),
            Some(libc::SIGKILL),
            "{output:?}"
        );
        assert!(!directory.join("published/stamp").exists());
        let mut builds = 0;
        publish_fixture(&directory, COUNT, |args| {
            builds += 1;
            compile_archive(&root(), args, &inputs::compiler_loader(), None, &[])
        })
        .unwrap();
        eprintln!(
            "interrupted after {completed}: restart compiled {builds}/{COUNT}, {:?}",
            started.elapsed()
        );
        rebuilds.push((completed, builds));
        assert_eq!(
            fs::read_to_string(directory.join("published/stamp")).unwrap(),
            "a".repeat(64)
        );
    }
    assert_eq!(rebuilds, [(18, 16), (29, 5)]);
}

fn interrupt_publication(directory: &Path) -> ! {
    let limit: usize = std::env::var("EXACT_TEST_COMPLETE_ARCHIVES")
        .unwrap()
        .parse()
        .unwrap();
    let mut builds = 0;
    publish_fixture(directory, COUNT, |args| {
        if builds == limit {
            eprintln!("{INTERRUPT_POINT}");
            loop {
                std::thread::park();
            }
        }
        builds += 1;
        compile_archive(&root(), args, &inputs::compiler_loader(), None, &[])
    })
    .unwrap();
    panic!("publisher never reached interrupt point");
}

#[test]
fn changed_input_refuses_only_the_unverified_archive_and_catalogue() {
    let directory = fixture_directory("catalogue-publication-refusal");
    let _cleanup = prebuilt::Building(directory.clone());
    let source = fixture_source(&directory);
    let mut builds = 0;
    let refusal = publish_fixture(&directory, 3, |args| {
        let output = compile_archive(&root(), args, &inputs::compiler_loader(), None, &[])?;
        builds += 1;
        if builds == 2 {
            fs::write(&source, "pub extern \"C\" fn fixture_value() -> u32 { 17 }").unwrap();
        }
        Ok(output)
    })
    .unwrap_err()
    .to_string();
    assert!(refusal.contains("src/lib.rs changed"), "{refusal}");
    assert_eq!(builds, 2);
    let store = store::Store::new(directory.join("store"), store::MAX_BYTES);
    let first = format!("{:064x}", 0);
    assert!(store
        .restore(&first, &directory.join("first.a"), || panic!(
            "the first archive was verified before the change"
        ))
        .unwrap());
    assert!(!store.root.join(format!("{:064x}", 1)).exists());
    assert!(!directory.join("published").exists());
}

fn fixture_source(directory: &Path) -> PathBuf {
    let source = directory.join("src/lib.rs");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(
        directory.join("Cargo.toml"),
        "[workspace]\n[package]\nname='archive-publication'\nversion='0.0.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(&source, "pub extern \"C\" fn fixture_value() -> u32 { 34 }").unwrap();
    source
}

fn publish_fixture(
    directory: &Path,
    count: usize,
    compile: impl FnMut(&mut Vec<String>) -> Result<String> + Send,
) -> Result<PathBuf> {
    let manifest = directory.join("Cargo.toml");
    let source = directory.join("src/lib.rs");
    let host = tests::fixture_host()?;
    let entries = (0..count)
        .map(|i| {
            let target = format!("{SKELIOS}/fixture-{i}");
            let args =
                tests::fixture_args(&manifest, "archive-publication", &host, Path::new(&target));
            Ok(Entry {
                archive: archive_path(&root(), &args)?,
                args,
                key: format!("{i:064x}"),
            })
        })
        .collect::<Result<_>>()?;
    let catalogue = Catalogue {
        entries,
        key: "a".repeat(64),
        directory: directory.join("published"),
        scratch: directory.join("build"),
        inputs: inputs::Inputs::fixture("archive-publication", &host, &[&manifest, &source]),
    };
    let compile = std::sync::Mutex::new(compile);
    publish_with_compiler(
        false,
        catalogue,
        None,
        || Ok(store::Store::new(directory.join("store"), store::MAX_BYTES)),
        Some(1),
        |args, _| compile.lock().unwrap()(args),
    )
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "runs under the hourly Cargo guard with the iOS SDK"]
fn guarded_catalogue_publishes_with_an_outside_loader() {
    let private_target = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .expect("run under the hourly guard with a private Cargo target");
    assert_eq!(std::env::var_os("CARGO_TARGET_DIR"), Some(private_target));
    assert_eq!(
        std::env::var("EXACT_HOURLY_NATIVE_CACHE").as_deref(),
        Ok("1")
    );
    let base = Path::new(SKELIOS).join(format!("catalogue-loader-probe-{}", std::process::id()));
    let absolute = root().join(&base);
    let _cleanup = prebuilt::Building(absolute.clone());
    let binary = std::env::current_exe().unwrap();
    const CHILD: &str = "EXACT_TEST_PRIVATE_LOADER_PUBLICATION";
    if std::env::var_os(CHILD).is_none() {
        let outside = std::env::temp_dir().join(format!("catalogue-loader-{}", std::process::id()));
        fs::create_dir(&outside).unwrap();
        let _outside_cleanup = prebuilt::Building(outside.clone());
        let output = Command::new(binary)
            .args([
                "--ignored",
                "--exact",
                "build::catalogue::publication_tests::guarded_catalogue_publishes_with_an_outside_loader",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env(inputs::LOADER, &outside)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let mut recipe = super::super::archive_recipes(false).remove(0);
    let package = recipe.iter().position(|arg| arg == "-p").unwrap() + 1;
    recipe[package] = "exact-num".into();
    let mut catalogue = Catalogue::load_recipes(false, vec![recipe], |p| fs::read(p)).unwrap();
    assert_eq!(
        catalogue.inputs.bypass,
        Some("external dynamic loader directory")
    );
    let relative = catalogue.entries[0]
        .archive
        .strip_prefix(root().join(SKELIOS))
        .unwrap()
        .to_owned();
    catalogue.directory = absolute.join("keyed");
    catalogue.scratch = base.join("build");
    let handoff = absolute.join("handoff");
    let publication = publish(false, catalogue, Some(&handoff), || {
        panic!("an outside loader directory must keep the catalogue out of the store")
    })
    .unwrap();
    assert_eq!(publication, handoff);
    assert_eq!(
        fs::read_to_string(publication.join("stamp")).unwrap(),
        PRIVATE_STAMP
    );
    assert!(publication.join(relative).is_file());
    assert!(!absolute.join("keyed").exists());
}

#[test]
#[ignore = "awaits admission checking rustc's recorded environment dependencies"]
fn catalogue_keeps_an_unkeyed_compiler_environment_read_private() {
    const VARIABLE: &str = "EXACT_TEST_UNKEYED_COMPILER_INPUT";
    const DIRECTORY: &str = "EXACT_TEST_UNKEYED_COMPILER_DIRECTORY";
    if let Some(directory) = std::env::var_os(DIRECTORY).map(PathBuf::from) {
        let mut compiled = 0;
        let publication = publish_fixture(&directory, 1, |args| {
            compiled += 1;
            let output = compile_archive(&root(), args, &inputs::compiler_loader(), None, &[])?;
            let archive = archive_path(&root(), args)?;
            let profile = archive.parent().unwrap();
            let mut dep_files = Vec::new();
            if let Ok(entries) = profile.join("deps").read_dir() {
                dep_files.extend(entries.map(|entry| entry.unwrap().path()));
            }
            if let Ok(pkgs) = profile.join("build").read_dir() {
                for pkg in pkgs.flatten() {
                    for unit in fs::read_dir(pkg.path()).into_iter().flatten().flatten() {
                        for entry in fs::read_dir(unit.path().join("out"))
                            .into_iter()
                            .flatten()
                            .flatten()
                        {
                            dep_files.push(entry.path());
                        }
                    }
                }
            }
            assert!(
                dep_files
                    .into_iter()
                    .filter_map(|record| {
                        (record.extension() == Some(std::ffi::OsStr::new("d")))
                            .then(|| fs::read_to_string(record).unwrap())
                    })
                    .any(|text| text
                        .lines()
                        .any(|line| line.starts_with(&format!("# env-dep:{VARIABLE}=")))),
                "rustc did not record the seeded environment read"
            );

            Ok(output)
        })
        .unwrap();
        assert_eq!(
            compiled, 1,
            "an unkeyed environment read restored a shared archive"
        );
        assert_eq!(
            fs::read_to_string(publication.join("stamp")).unwrap(),
            PRIVATE_STAMP
        );
        return;
    }
    let directory = root()
        .join(SKELIOS)
        .join(format!("catalogue-env-probe-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    let source = fixture_source(&directory);
    fs::write(
        source,
        format!("#[no_mangle]\npub static VALUE: &str = env!(\"{VARIABLE}\");\n"),
    )
    .unwrap();
    for value in ["first", "second"] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "build::catalogue::publication_tests::catalogue_keeps_an_unkeyed_compiler_environment_read_private",
                "--ignored",
                "--nocapture",
            ])
            .env(DIRECTORY, &directory)
            .env(VARIABLE, value)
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
