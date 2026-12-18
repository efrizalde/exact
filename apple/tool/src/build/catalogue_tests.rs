use super::*;

#[path = "catalogue_recipe_runner_tests.rs"]
mod recipe_runner_tests;

#[cfg(target_os = "macos")]
const CATALOGUE_UNAVAILABLE: i32 = 77;

#[cfg(target_os = "macos")]
#[test]
#[ignore = "restores device archives in an isolated checkout"]
fn capture_reuse_catalogue() -> Result<()> {
    let copy = std::env::var_os("EXACT_TEST_CATALOGUE_SNAPSHOT")
        .map(PathBuf::from)
        .ok_or("run device_products_reuse_checkout_catalogue to supply the private store path")?;
    let initial = std::env::var_os("EXACT_TEST_CATALOGUE_FROM_MACHINE").is_some();
    let full = initial && std::env::var_os("EXACT_TEST_CATALOGUE_BASE_ONLY").is_none();
    let started = std::time::Instant::now();
    let mut recipes = super::super::archive_recipes(false);
    if !full {
        recipes.retain(|args| flag(args, "--target-dir") == Some("target/skelios/rust"));
    }
    let catalogue = Catalogue::load_recipes(false, recipes, |path| fs::read(path))?;
    let count = if full { 50 } else { 7 };
    assert_eq!(catalogue.entries.len(), count);
    if initial {
        let machine = store::Store::machine()?;
        // Leave room for edited archives without evicting the original selection.
        let keys = catalogue.entries.iter().map(|entry| entry.key.as_str());
        if clone_store(&machine.root, &copy, keys)
            .map_err(|e| e.to_string())?
            .is_none()
        {
            unavailable("the machine store has no published archives");
        }
        let mut missing = 0;
        for entry in &catalogue.entries {
            if !copy
                .join(&entry.key)
                .try_exists()
                .map_err(|e| e.to_string())?
            {
                missing += 1;
            }
        }
        if missing != 0 {
            unavailable(&format!(
                "{missing}/{count} device archives are absent from the machine store for these inputs"
            ));
        }
    }
    let directory = publish(false, catalogue, None, || {
        Ok(store::Store::new(copy, store::MAX_BYTES))
    })?;
    eprintln!(
        "Apple device catalogue publication: {:?}",
        started.elapsed()
    );
    let base = directory.join("rust").join(target(false)).join("release");
    let mut hashes = BTreeMap::new();
    for entry in fs::read_dir(base).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let bytes = fs::read(entry.path()).map_err(|error| error.to_string())?;
        hashes.insert(
            entry.file_name().into_string().unwrap(),
            format!("{:x}", Sha256::digest(bytes)),
        );
    }
    assert_eq!(hashes.len(), 7, "base device archives");
    let output = std::env::var_os("EXACT_TEST_CATALOGUE_HASHES").unwrap();
    fs::write(output, serde_json::to_vec(&hashes).unwrap()).map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn unavailable(reason: &str) -> ! {
    eprintln!(
        "Apple catalogue reuse unavailable: {reason}. Run the device catalogue publisher first."
    );
    std::process::exit(CATALOGUE_UNAVAILABLE);
}

#[cfg(target_os = "macos")]
fn clone_store<'a>(
    source: &Path,
    destination: &Path,
    keys: impl IntoIterator<Item = &'a str>,
) -> std::io::Result<Option<()>> {
    use std::{ffi::CString, io, time::Instant};
    let started = Instant::now();
    let lock = match fs::File::open(source.join("store.lock")) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    lock.lock_shared()?;
    fs::create_dir(destination)?;
    let mut count = 0;
    let mut bytes = 0;
    for key in keys {
        let entry = source.join(key);
        if !entry.try_exists()? {
            continue;
        }
        let target = destination.join(key);
        fs::create_dir(&target)?;
        for name in ["archive.a", "sha256"] {
            let path = entry.join(name);
            let size = match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_file() => metadata.len(),
                Ok(_) => return Err(io::Error::other("catalogue entry is not a regular file")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let from = CString::new(path.as_os_str().as_encoded_bytes())?;
            let to = CString::new(target.join(name).as_os_str().as_encoded_bytes())?;
            if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } != 0 {
                return Err(io::Error::other(format!(
                    "clone private catalogue store: {}; set TMPDIR on the machine store's volume",
                    io::Error::last_os_error()
                )));
            }
            bytes += size;
        }
        count += 1;
    }
    eprintln!(
        "Apple catalogue store clone: {count} entries, {bytes} logical bytes, {:?}",
        started.elapsed()
    );
    Ok(Some(()))
}

#[cfg(target_os = "macos")]
#[test]
fn catalogue_snapshot_clones_only_committed_entries_and_keeps_writes_private() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-clone-test-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let cache = directory.join("store");
    let copy = directory.join("private");
    let key = "a".repeat(64);
    assert!(clone_store(&cache, &copy, [key.as_str()])
        .unwrap()
        .is_none());
    assert!(!cache.exists());
    assert!(!copy.exists());

    let archive = directory.join("source.a");
    fs::write(&archive, b"publisher").unwrap();
    let unrelated = "b".repeat(64);
    let store = store::Store::new(cache.clone(), 1024);
    assert!(!store
        .restore(&key, &directory.join("published.a"), || Ok(archive.clone()))
        .unwrap());
    assert!(!store
        .restore(&unrelated, &directory.join("unrelated.a"), || Ok(
            archive.clone()
        ))
        .unwrap());
    fs::create_dir(cache.join(".pending")).unwrap();
    clone_store(&cache, &copy, [key.as_str()]).unwrap().unwrap();
    assert!(!copy.join(".pending").exists());
    let private = copy.join(&key).join("archive.a");
    assert_eq!(fs::read(&private).unwrap(), b"publisher");

    let private_store = store::Store::new(copy.clone(), 2 * b"publisher".len() as u64);
    assert!(private_store
        .restore(&key, &directory.join("warm.a"), || panic!(
            "original archive was not seeded"
        ))
        .unwrap());
    fs::File::open(private.parent().unwrap())
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH))
        .unwrap();
    fs::write(&archive, b"new bytes").unwrap();
    assert!(!private_store
        .restore(&"c".repeat(64), &directory.join("new.a"), || Ok(archive))
        .unwrap());
    assert!(private_store
        .restore(&key, &directory.join("restored.a"), || panic!(
            "unchanged archive was evicted"
        ))
        .unwrap());

    fs::write(private, b"edited").unwrap();
    assert_eq!(
        fs::read(cache.join(key).join("archive.a")).unwrap(),
        b"publisher"
    );
}

#[test]
fn catalogue_refuses_a_pre_store_stamp() {
    const LEGACY_STAMP: &str = "65e2a31b843fe7a916d4c9027b4edc39c188fe7fba3536a97a4dee228ef18ce6";
    let expected = format!("{:x}", Sha256::digest(b"current catalogue inputs"));
    let fixture = fixture_directory("catalogue-legacy-test");
    let _cleanup = prebuilt::Building(fixture.clone());
    let directory = fixture.join(&expected);
    fs::create_dir_all(&directory).unwrap();
    let stamp = directory.join("stamp");
    fs::write(&stamp, LEGACY_STAMP).unwrap();

    assert!(verify(&directory, false, &expected)
        .unwrap_err()
        .to_string()
        .contains(&format!("{expected} was not published")));
    assert_eq!(fs::read_to_string(stamp).unwrap(), LEGACY_STAMP);
}

#[test]
fn catalogue_stamp_refuses_an_incomplete_or_different_publication() {
    let name = format!("catalogue-stamp-test-{}", std::process::id());
    let directory = root().join("target").join(name);
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    for simulator in [true, false] {
        let platform = names(simulator).0;
        let missing = verify(&directory, simulator, "inputs-a")
            .unwrap_err()
            .to_string();
        assert!(missing.contains(&format!("{platform} catalogue")) && missing.contains("inputs-a"));
        let stamp = directory.join("stamp");
        fs::write(&stamp, "inputs-a").unwrap();
        verify(&directory, simulator, "inputs-a").unwrap();
        let stale = verify(&directory, simulator, "inputs-b")
            .unwrap_err()
            .to_string();
        assert!(stale.contains(&format!("prebuild {platform}")) && stale.contains("inputs-b"));
        fs::remove_file(stamp).unwrap();
    }
}

#[test]
fn catalogue_store_reuses_and_repairs_an_archive() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-store-test-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let source = directory.join("source.a");
    fs::write(&source, b"original").unwrap();
    let cache = directory.join("store");
    let store = store::Store::new(cache.clone(), 1024);
    let key = "a".repeat(64);
    let worktrees = ["first", "second", "third"].map(|name| {
        let path = directory.join(name);
        fs::create_dir(&path).unwrap();
        path.join("archive.a")
    });
    let [first, second, third] = worktrees;
    assert!(!store.restore(&key, &first, || Ok(source.clone())).unwrap());
    assert!(store
        .restore(&key, &second, || panic!("a valid entry compiled twice"))
        .unwrap());
    assert_eq!(fs::read(second).unwrap(), b"original");

    // Change exactly one byte, leaving the size and the recorded digest alone.
    fs::write(cache.join(&key).join("archive.a"), b"Original").unwrap();
    assert!(!store.restore(&key, &third, || Ok(source.clone())).unwrap());
    assert_eq!(fs::read(third).unwrap(), b"original");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the selected Cargo, Rust and iPhone SDK inputs"]
fn catalogue_keys_select_the_changed_archive_inputs() {
    use std::time::Instant;
    let compare = |path: &str, expected: usize| {
        let started = Instant::now();
        let base = Catalogue::load(false).unwrap();
        assert!(
            base.inputs.bypass.is_none(),
            "catalogue bypassed for {path}: {:?}",
            base.inputs.bypass
        );
        let mut changed_inputs = 0;
        let edited = Catalogue::load_with(false, |file| {
            let mut bytes = fs::read(file)?;
            if file.ends_with(path) {
                let edit: &[u8] = if path.ends_with(".toml") {
                    b"\n# changed archive input\n"
                } else if path.ends_with(".json") {
                    b"\n "
                } else {
                    b"\n// changed archive input\n"
                };
                bytes.extend_from_slice(edit);
            }
            Ok(bytes)
        })
        .unwrap();
        assert_eq!(edited.inputs.bypass, None, "edited catalogue for {path}");
        assert_eq!(edited.entries.len(), base.entries.len());
        for (base, edited) in base.entries.iter().zip(&edited.entries) {
            assert_eq!(base.archive, edited.archive);
            if base.key != edited.key {
                changed_inputs += 1;
                if expected == 46 {
                    assert_ne!(package(&base.args).unwrap(), "exact-apple-session");
                }
            }
        }
        assert_eq!(base.entries.len(), 50);
        assert_eq!(changed_inputs, expected, "{path}");
        eprintln!(
            "{path}: {changed_inputs} misses, {} hits, {:?}",
            50 - changed_inputs,
            started.elapsed()
        );
    };

    compare("apple/transport/carrier.rs", 46);
    compare("apple/transport/tests/bridge.rs", 46);
    compare("scene/src/lib.rs", 50);
    compare("rust-toolchain.toml", 50);
    compare("SDKSettings.json", 50);
    compare("toolchain/device/release.toml", 50);

    let mut recipes = super::super::archive_recipes(false);
    let mut independent = recipes[0].clone();
    let selected = independent.iter().position(|arg| arg == "-p").unwrap() + 1;
    independent[selected] = "exact-num".into();
    recipes.push(independent);
    let base = Catalogue::load_recipes(false, recipes.clone(), |file| fs::read(file)).unwrap();
    assert_eq!(base.inputs.bypass, None);
    assert_eq!(base.entries.len(), 51);
    let lock_path = root().join("Cargo.lock");
    let check_lock = |edit: &dyn Fn(&mut toml::Table), what, expected| {
        let edited = Catalogue::load_recipes(false, recipes.clone(), |file| {
            let bytes = fs::read(file)?;
            if file != lock_path {
                return Ok(bytes);
            }
            let mut lock = std::str::from_utf8(&bytes).unwrap().parse().unwrap();
            edit(&mut lock);
            Ok(toml::to_string(&lock).unwrap().into_bytes())
        })
        .unwrap();
        assert_eq!(edited.inputs.bypass, None, "edited lockfile for {what}");
        assert_eq!(edited.entries.len(), 51);
        let changed = base
            .entries
            .iter()
            .zip(&edited.entries)
            .filter(|(base, edited)| {
                assert_eq!(base.archive, edited.archive);
                let moved = base.key != edited.key;
                if moved {
                    assert_ne!(
                        package(&base.args).unwrap(),
                        "exact-num",
                        "Cargo.lock {what} moved the independent archive"
                    );
                }
                moved
            })
            .count();
        assert_eq!(changed, expected, "Cargo.lock {what}");
        eprintln!("Cargo.lock {what}: {changed} misses, {} hits", 51 - changed);
    };
    for (name, expected) in [("adler2", 0), ("itoa", 50)] {
        check_lock(
            &|lock| {
                let record = lock["package"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|entry| entry["name"].as_str() == Some(name))
                    .unwrap();
                let checksum = record["checksum"].as_str().unwrap();
                record["checksum"] = "0".repeat(checksum.len()).into();
            },
            name,
            expected,
        );
    }
    check_lock(
        &|lock| {
            let patch = "[[unused]]\nname = 'unselected'\nversion = '1.0.0'\n";
            lock.insert("patch".into(), toml::Value::Table(patch.parse().unwrap()));
        },
        "unused patch",
        0,
    );
}

#[test]
fn catalogue_store_waits_for_one_builder_and_recovers_a_refusal() {
    use std::{sync::mpsc, thread, time::Duration};
    let directory = root()
        .join("target")
        .join(format!("catalogue-wait-test-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let store = store::Store::new(directory.join("store"), 1024);
    let source = directory.join("source.a");
    fs::write(&source, b"original").unwrap();
    let key = "b".repeat(64);
    let first = directory.join("first.a");
    let second = directory.join("second.a");
    let (started, building) = mpsc::channel();
    let (attempted, waiting) = mpsc::channel();
    thread::scope(|scope| {
        let (store_ref, key_ref, first_ref, cache) =
            (&store, &key, &first, directory.join("store"));
        let publisher = scope.spawn(move || {
            store_ref.restore(key_ref, first_ref, || {
                started.send(()).unwrap();
                waiting.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(!first_ref.exists());
                assert!(matches!(
                    fs::File::open(store::build_lock(&cache, key_ref))
                        .unwrap()
                        .try_lock(),
                    Err(fs::TryLockError::WouldBlock)
                ));
                Err("seeded builder refusal".into())
            })
        });
        building.recv_timeout(Duration::from_secs(5)).unwrap();
        let reader = scope.spawn(|| {
            attempted.send(()).unwrap();
            store.restore(&key, &second, || Ok(source.clone()))
        });
        assert!(publisher
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("seeded builder refusal"));
        assert!(!first.exists());
        assert!(!reader.join().unwrap().unwrap());
    });
    assert!(store
        .restore(&key, &first, || panic!(
            "a second builder already published"
        ))
        .unwrap());
    assert_eq!(fs::read(first).unwrap(), b"original");
    assert_eq!(fs::read(second).unwrap(), b"original");
}

#[test]
fn catalogue_store_evicts_oldest_entries_at_its_byte_limit() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-limit-test-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let cache = directory.join("store");
    let store = store::Store::new(cache.clone(), 16);
    let source = directory.join("source.a");
    fs::write(&source, b"original").unwrap();
    for letter in ["a", "b", "c"] {
        let key = letter.repeat(64);
        let output = directory.join(format!("{letter}.a"));
        assert!(!store.restore(&key, &output, || Ok(source.clone())).unwrap());
        assert_eq!(fs::read(output).unwrap(), b"original");
    }
    assert!(!cache.join("a".repeat(64)).exists());
    assert!(cache.join("b".repeat(64)).exists());
    assert!(cache.join("c".repeat(64)).exists());
}

#[test]
fn catalogue_store_recovers_after_the_builder_exits() {
    const CHILD: &str = "EXACT_TEST_CATALOGUE_INTERRUPTED";
    const TEST: &str = "build::catalogue::tests::catalogue_store_recovers_after_the_builder_exits";
    let key = "c".repeat(64);
    if let Some(directory) = std::env::var_os(CHILD).map(PathBuf::from) {
        let cache = directory.join("store");
        let store = store::Store::new(cache.clone(), 1024);
        store
            .restore(&key, &directory.join("first.a"), || {
                let _lock = store::lock(&cache.join("store.lock")).unwrap();
                fs::create_dir(cache.join(".pending")).unwrap();
                fs::write(cache.join(".pending/archive.a"), b"incomplete").unwrap();
                std::process::exit(37);
            })
            .unwrap();
        unreachable!();
    }
    let directory = root()
        .join("target")
        .join(format!("catalogue-exit-test-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", TEST])
        .env(CHILD, &directory)
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(37));
    let cache = directory.join("store");
    assert!(!cache.join(&key).exists());
    assert!(!directory.join("first.a").exists());
    let source = directory.join("source.a");
    let output = directory.join("output.a");
    fs::write(&source, b"original").unwrap();
    let store = store::Store::new(cache.clone(), 1024);
    assert!(!store.restore(&key, &output, || Ok(source)).unwrap());
    assert_eq!(fs::read(output).unwrap(), b"original");
    assert!(!cache.join(".pending").exists());
}

#[test]
fn catalogue_store_compiles_only_missing_entries() {
    use std::{cell::Cell, time::Instant};
    let check = |size: usize, seed: bool| {
        let directory = root().join("target").join(format!(
            "catalogue-work-{size}-{}-{}",
            usize::from(seed),
            std::process::id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let _cleanup = prebuilt::Building(directory.clone());
        let store = store::Store::new(directory.join("store"), 4096);
        let source = directory.join("source.a");
        fs::write(&source, b"original").unwrap();
        let builds = Cell::new(0);
        let copy = |key: String, output: &Path| {
            store
                .restore(&key, output, || {
                    builds.set(builds.get() + 1);
                    Ok(source.clone())
                })
                .unwrap()
        };
        let started = Instant::now();
        for i in 0..size {
            assert!(!copy(
                format!("{i:064x}"),
                &directory.join(format!("first-{i}.a"))
            ));
        }
        assert_eq!(builds.replace(0), size);
        for i in 0..size {
            let key = if seed && i == 0 { size } else { i };
            copy(
                format!("{key:064x}"),
                &directory.join(format!("second-{i}.a")),
            );
        }
        eprintln!(
            "catalogue {size}: {} cold builds, {} warm builds, {:?}",
            size,
            builds.get(),
            started.elapsed()
        );
        (builds.get() == 0)
            .then_some(())
            .ok_or("warm lookup compiled a stored archive")
    };
    for size in [4, 32] {
        assert_eq!(check(size, false), Ok(()));
        assert_eq!(
            check(size, true),
            Err("warm lookup compiled a stored archive")
        );
    }
}

#[test]
fn the_tier_admits_a_declared_reader_and_the_catalogue_s_own_publisher() {
    let device = names(false).2;
    assert!(reads(None, false, device));
    assert!(reads(Some(""), true, device));
    assert!(reads(Some(device), false, device));
    assert!(!reads(Some(""), false, device));
    assert!(!reads(Some(names(true).2), false, device));
}

#[cfg(unix)]
#[test]
fn catalogue_store_failure_keeps_the_local_build() {
    use std::os::unix::fs::PermissionsExt;

    let directory = root()
        .join("target")
        .join(format!("catalogue-unwritable-test-{}", std::process::id()));
    let cache = directory.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let store = store::Store::new(cache.clone(), 1024);
    let source = directory.join("source.a");
    let output = directory.join("output.a");
    let key = "d".repeat(64);
    fs::write(&source, b"local build").unwrap();
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o555)).unwrap();
    let restored = store.restore(&key, &output, || Ok(source.clone()));
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!restored.unwrap());
    assert_eq!(fs::read(&output).unwrap(), b"local build");
    assert!(!cache.join(&key).exists());

    let store = store::Store::new(cache.clone(), 1024);
    assert!(!store
        .restore(&key, &output, || {
            // The store became unusable while the compiler was running.
            fs::create_dir(cache.join(".pending")).unwrap();
            fs::set_permissions(&cache, fs::Permissions::from_mode(0o555)).unwrap();
            Ok(source.clone())
        })
        .inspect_err(|_| {
            fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
        })
        .unwrap());
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fs::read(&output).unwrap(), b"local build");
    assert!(!cache.join(&key).exists());
    assert!(store
        .restore(&key, &output, || Err("compiler refused".into()))
        .unwrap_err()
        .to_string()
        .contains("compiler refused"));
    assert!(store
        .restore(&key, &directory.join("missing/output.a"), || Ok(source))
        .unwrap_err()
        .to_string()
        .contains("missing/output.a"));
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "reads the selected Cargo, Rust and iPhone SDK inputs"]
fn catalogue_configuration_is_keyed_by_position_and_contents() {
    const CHILD: &str = "EXACT_TEST_CATALOGUE_CONFIGURATION";
    if std::env::var_os(CHILD).is_none() {
        // Clear the enclosing checkout's loader path so each fixture supplies
        // the Cargo settings being measured.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "build::catalogue::tests::catalogue_configuration_is_keyed_by_position_and_contents",
                "--ignored",
            ])
            .env(CHILD, "1")
            .env_remove("DYLD_FALLBACK_LIBRARY_PATH")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        return;
    }
    let workspace = root();
    let directory = workspace
        .join("target")
        .join(format!("catalogue-config-test-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    let first = directory.join("first");
    let second = directory.join("longer/second");
    let user = directory.join("cargo-home");
    for checkout in [&first, &second] {
        for file in [
            "Cargo.toml",
            "rust-toolchain.toml",
            "toolchain/device/release.toml",
            "toolchain/device/remap-rustc",
        ] {
            let destination = checkout.join(file);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(workspace.join(file), destination).unwrap();
        }
    }
    fs::create_dir(&user).unwrap();
    let config = user.join("config.toml");
    fs::write(&config, "[net]\noffline = true\n").unwrap();
    let key = |checkout| {
        inputs::settings(
            checkout,
            "iphoneos",
            &|p| fs::read(p),
            Some(user.clone()),
            &inputs::compiler_loader(),
        )
        .unwrap()
    };
    let original = key(&first).hash;
    assert_eq!(
        original,
        key(&second).hash,
        "a user config prevented cross-checkout reuse"
    );
    fs::write(&config, "[net]\noffline = false\n").unwrap();
    assert_ne!(original, key(&second).hash);
    assert_eq!(key(&first).hash, key(&second).hash);

    for (configuration, expected) in [
        ("[build]\nrustc-wrapper = 'wrapper'\n", "compiler wrapper"),
        (
            "[build]\nrustc-workspace-wrapper = 'wrapper'\n",
            "compiler wrapper",
        ),
        (
            "[build]\nrustc = '/bin/sh'\n",
            "compiler outside the toolchain or SDK",
        ),
        (
            "[target.aarch64-apple-ios]\nlinker = '/bin/sh'\n",
            "linker outside the toolchain or SDK",
        ),
        (
            "[target.aarch64-apple-ios]\nrustflags = ['-C', 'profile-use=training.profdata']\n",
            "profile-guided flags",
        ),
    ] {
        fs::write(&config, configuration).unwrap();
        assert_eq!(key(&second).bypass, Some(expected), "{configuration}");
    }
}

#[test]
fn catalogue_cargo_records_reject_an_undeclared_environment_input() {
    for name in ["EXACT_CORE_LINKS", "EXACT_ORIGIN_CODE"] {
        audit::check_build_environment(&format!("cargo:rerun-if-env-changed={name}")).unwrap();
    }
    audit::check_build_environment(
        "cargo:rerun-if-env-changed=LIBC_BUILD_VERBOSE\ncargo::rerun-if-env-changed=RUSTC_BOOTSTRAP\n",
    ).unwrap();
    assert!(
        audit::check_build_environment("cargo:rerun-if-env-changed=UNDECLARED_INPUT\n")
            .unwrap_err()
            .to_string()
            .contains("undeclared environment variable UNDECLARED_INPUT")
    );

    for (name, value, reason) in [
        ("RUSTC_WRAPPER", "wrapper", "compiler wrapper"),
        ("RUSTC_WORKSPACE_WRAPPER", "wrapper", "compiler wrapper"),
        (
            "CARGO_BUILD_RUSTC",
            "/unknown/rustc",
            "compiler outside the toolchain or SDK",
        ),
        (
            "CARGO_TARGET_AARCH64_APPLE_IOS_LINKER",
            "/unknown/linker",
            "linker outside the toolchain or SDK",
        ),
        (
            "CARGO_ENCODED_RUSTFLAGS",
            "-C\u{001f}profile-use=corpus",
            "profile-guided flags",
        ),
    ] {
        use std::ffi::OsStr;
        let roots = [Path::new("/toolchain"), Path::new("/sdk")];
        assert_eq!(
            inputs::environment_bypass(OsStr::new(name), OsStr::new(value), roots),
            Some(reason)
        );
    }
    let without = inputs::archive_key(
        &[0; 32],
        &[0; 32],
        &strings(&["rustc", "-p", "exact-scene"]),
    );
    let with = inputs::archive_key(
        &[0; 32],
        &[0; 32],
        &strings(&["rustc", "-p", "exact-scene", "--features", "native_headers"]),
    );
    assert_ne!(without, with);
}

pub(super) fn fixture_host() -> Result<String> {
    run("rustc", &strings(&["-vV"]))?
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(str::to_owned))
        .ok_or_else(|| "rustc -vV did not report a host".into())
}

fn lockfile_config(path: &Path) -> String {
    format!(
        "resolver.lockfile-path={}",
        toml::Value::String(path.display().to_string())
    )
}

pub(super) fn fixture_manifest(manifest: &Path) -> Vec<String> {
    strings(&[
        "--manifest-path",
        manifest.to_str().unwrap(),
        "--config",
        &lockfile_config(&manifest.with_file_name("Cargo.lock")),
    ])
}

pub(super) fn fixture_args(
    manifest: &Path,
    package: &str,
    host: &str,
    target: &Path,
) -> Vec<String> {
    let mut args = strings(&["rustc", "--offline"]);
    args.extend(fixture_manifest(manifest));
    args.extend(strings(&[
        "-p",
        package,
        "--lib",
        "--release",
        "--crate-type",
        "staticlib",
        "--target",
        host,
        "--target-dir",
        target.to_str().unwrap(),
    ]));
    args
}

#[test]
#[ignore = "uses real Cargo builds and file timestamps"]
fn catalogue_miss_rebuilds_a_changed_source_with_an_old_timestamp() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-timestamp-test-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(directory.join("src")).unwrap();
    let manifest = directory.join("Cargo.toml");
    fs::write(
        &manifest,
        "[workspace]\n[package]\nname = 'timestamp-seed'\nversion = '0.0.0'\nedition = '2021'\n",
    )
    .unwrap();
    let source = directory.join("src/lib.rs");
    let write = |value| {
        fs::write(
            &source,
            format!("#[no_mangle]\npub extern \"C\" fn archive_value() -> u32 {{ {value} }}\n"),
        )
        .unwrap();
    };
    let host = fixture_host().unwrap();
    let args = |name: &str| fixture_args(&manifest, "timestamp-seed", &host, &directory.join(name));
    let build = |name| {
        let mut args = args(name);
        compile_archive(&root(), &mut args, &inputs::compiler_loader(), None, &[]).unwrap();
        fs::read(archive_path(&root(), &args).unwrap()).unwrap()
    };
    write(55);
    let original = build("scratch");
    write(60);
    fs::File::open(&source)
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400)),
        )
        .unwrap();
    let changed = build("scratch");
    let cold = build("cold");
    let digest = |archive: &[u8]| format!("{:x}", Sha256::digest(archive));
    let changed = digest(&changed);
    let cold = digest(&cold);
    assert_ne!(digest(&original), cold, "seeded Rust change had no effect");
    assert_eq!(
        changed, cold,
        "the changed source must compile after a key miss"
    );
}

#[test]
#[ignore = "fills the entire archive entry allowance"]
fn catalogue_store_keeps_at_most_256_completed_entries() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-entry-count-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(&directory).unwrap();
    let cache = directory.join("cache");
    let store = store::Store::new(cache.clone(), 4096);
    let source = directory.join("source.a");
    let output = directory.join("output.a");
    fs::write(&source, b"source").unwrap();
    for i in 0..257 {
        assert!(!store
            .restore(&format!("{i:064x}"), &output, || Ok(source.clone()))
            .unwrap());
    }
    let retained = fs::read_dir(cache)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().join("archive.a").is_file())
        .count();
    assert_eq!(retained, 256);
}

#[test]
fn catalogue_snapshot_refusal_leaves_the_shared_store_unchanged() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-snapshot-test-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(&directory).unwrap();
    let cache = directory.join("store");
    let store = store::Store::new(cache.clone(), 1024);
    let source = directory.join("source.a");
    let output = directory.join("output.a");
    let original = "a".repeat(64);
    let refused = "b".repeat(64);
    fs::write(&source, b"original").unwrap();
    store
        .restore(&original, &output, || Ok(source.clone()))
        .unwrap();
    let mut snapshot = inputs::Snapshot::default();
    snapshot.watch(&source).unwrap();
    let original_time = fs::metadata(&source).unwrap().modified().unwrap();
    {
        let publication = store.publication(&refused);
        assert!(!publication
            .restore(&refused, &output, || Ok(source.clone()))
            .unwrap());
        assert!(
            !cache.join(&refused).exists(),
            "an unverified build was visible"
        );
        fs::write(&source, b"modified").unwrap();
        fs::File::open(&source)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(original_time))
            .unwrap();
        assert!(snapshot
            .verify()
            .unwrap_err()
            .to_string()
            .contains("source.a changed"));
    }
    assert!(!cache.join(&refused).exists());
    assert_eq!(
        fs::read(cache.join(original).join("archive.a")).unwrap(),
        b"original"
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "counts real source reads and checks the SDK in each selection"]
fn catalogue_hashes_each_input_once_with_four_or_thirty_two_recipes() {
    use std::{cell::RefCell, time::Instant};
    for size in [4, 32] {
        let count = RefCell::new(BTreeMap::<PathBuf, usize>::new());
        let read = |path: &Path| {
            *count.borrow_mut().entry(path.to_owned()).or_default() += 1;
            fs::read(path)
        };
        let started = Instant::now();
        let recipes = super::super::archive_recipes(false)
            .into_iter()
            .take(size)
            .collect();
        let catalogue = Catalogue::load_recipes(false, recipes, read).unwrap();
        assert_eq!(catalogue.entries.len(), size);
        catalogue.inputs.snapshot.verify().unwrap();
        let repeated = || {
            count
                .borrow()
                .iter()
                .find(|(_, reads)| **reads > 1)
                .map(|(path, _)| path.clone())
        };
        assert_eq!(repeated(), None);
        eprintln!(
            "{size} recipes: {} input reads, {} snapshot records, {:?}",
            count.borrow().len(),
            catalogue.inputs.snapshot.watched(),
            started.elapsed(),
        );
        let seed = root().join("Cargo.toml");
        read(&seed).unwrap();
        assert_eq!(repeated(), Some(seed));
    }
}

#[test]
fn catalogue_target_libraries_change_the_key_and_break_the_snapshot() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-target-libraries-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let library = directory.join("libstd.rlib");
    fs::write(&library, b"before").unwrap();
    let mut snapshot = inputs::Snapshot::default();
    let before = inputs::target_libraries(&directory, &mut snapshot).unwrap();
    fs::write(&library, b"different library").unwrap();
    let after = inputs::target_libraries(&directory, &mut inputs::Snapshot::default()).unwrap();
    assert_ne!(before, after, "replaced library retained the target key");
    assert!(snapshot
        .verify()
        .unwrap_err()
        .to_string()
        .contains("libstd.rlib changed"));
}

fn check_target_library_membership(edit: &str, change: impl FnOnce(&Path, &Path)) {
    let fixture = root()
        .join("target")
        .join(format!("catalogue-library-{edit}-{}", std::process::id()));
    let _cleanup = prebuilt::Building(fixture.clone());
    let directory = fixture.join("lib");
    fs::create_dir_all(&directory).unwrap();
    let library = directory.join("libstd.rlib");
    let staged = fixture.join("libextra.rlib");
    let library_time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
    for path in [&library, &staged] {
        fs::write(path, b"library").unwrap();
        fs::File::open(path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(library_time))
            .unwrap();
    }
    let handle = fs::File::open(&directory).unwrap();
    let directory_time = handle.metadata().unwrap().modified().unwrap();
    let mut snapshot = inputs::Snapshot::default();
    let before = inputs::target_libraries(&directory, &mut snapshot).unwrap();
    snapshot.verify().unwrap();

    change(&library, &staged);
    handle
        .set_times(fs::FileTimes::new().set_modified(directory_time))
        .unwrap();
    assert_eq!(
        handle.metadata().unwrap().modified().unwrap(),
        directory_time
    );
    for entry in fs::read_dir(&directory).unwrap() {
        let meta = entry.unwrap().metadata().unwrap();
        assert_eq!(meta.len(), 7);
        assert_eq!(meta.modified().unwrap(), library_time);
    }
    let after = inputs::target_libraries(&directory, &mut inputs::Snapshot::default()).unwrap();
    assert_ne!(before, after, "{edit} retained the target key");
    let error = snapshot.verify().expect_err("retained the snapshot");
    assert_eq!(
        error.to_string(),
        format!(
            "Rust library directory {} changed; rerun its publisher",
            directory.display()
        )
    );
}

#[test]
fn catalogue_target_libraries_detect_an_addition_with_restored_directory_mtime() {
    check_target_library_membership("addition", |library, staged| {
        fs::rename(staged, library.with_file_name("libextra.rlib")).unwrap();
    });
}

#[test]
fn catalogue_target_libraries_detect_a_removal_with_restored_directory_mtime() {
    check_target_library_membership("removal", |library, _| {
        fs::remove_file(library).unwrap();
    });
}

#[test]
fn catalogue_target_libraries_detect_a_rename_with_restored_directory_mtime() {
    check_target_library_membership("rename", |library, _| {
        fs::rename(library, library.with_file_name("librenamed.rlib")).unwrap();
    });
}

#[test]
fn catalogue_target_libraries_refuse_a_directory_that_cannot_be_listed() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-library-unlisted-{}", std::process::id()));
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(directory.join("lib")).unwrap();
    let library_directory = directory.join("lib");
    let mut snapshot = inputs::Snapshot::default();
    inputs::target_libraries(&library_directory, &mut snapshot).unwrap();
    snapshot.verify().unwrap();

    fs::remove_dir(&library_directory).unwrap();
    fs::write(&library_directory, b"not a directory").unwrap();
    let error = snapshot.verify().unwrap_err().to_string();
    assert!(error.starts_with(&format!(
        "list Rust library directory {}: ",
        library_directory.display()
    )));
    assert!(error.ends_with("rerun its publisher"));
}

#[test]
fn catalogue_second_publication_refuses_different_archive_bytes() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-divergence-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let store = store::Store::new(directory.join("store"), 1024);
    let key = "a".repeat(64);
    let before = directory.join("before.a");
    let after = directory.join("after.a");
    fs::write(&before, b"first build").unwrap();
    fs::write(&after, b"second build").unwrap();
    let first = store.publication(&"b".repeat(64));
    let second = store.publication(&"c".repeat(64));
    let staging = directory.join("second-staging");
    fs::create_dir(&staging).unwrap();
    assert!(!first
        .restore(&key, &directory.join("first.a"), || Ok(before.clone()))
        .unwrap());
    assert!(!second
        .restore(&key, &staging.join("second.a"), || Ok(after.clone()))
        .unwrap());
    first.commit(&key, &directory.join("first.a")).unwrap();
    let error = second
        .commit(&key, &staging.join("second.a"))
        .unwrap_err()
        .to_string();
    for expected in [
        key.as_str(),
        &format!("{:x}", Sha256::digest(b"first build")),
        &format!("{:x}", Sha256::digest(b"second build")),
        "second.a",
    ] {
        assert!(error.contains(expected), "{error}");
    }
    assert!(!store.root.join(key).exists());
}

#[test]
fn catalogue_miss_refuses_an_unkeyed_include_and_build_script_file() {
    let directory = fixture_directory("catalogue-compiler-inputs");
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(directory.join("src")).unwrap();
    let manifest = directory.join("Cargo.toml");
    let source = directory.join("src/lib.rs");
    let script = directory.join("build.rs");
    let included = directory.join("src/untracked input.rs");
    let watched = directory.join("configuration.toml");
    let build = directory.join("build");
    fs::write(
        &manifest,
        "[workspace]\n[package]\nname='catalogue-input-seed'\nversion='0.0.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(&source, "include!(\"untracked input.rs\");").unwrap();
    fs::write(&included, "pub extern \"C\" fn value() -> u32 { 17 }").unwrap();
    fs::write(&watched, "key = 1").unwrap();
    fs::write(
        &script,
        "fn main() { println!(\"cargo::rerun-if-changed=configuration.toml\"); }",
    )
    .unwrap();
    let mut args = fixture_args(
        &manifest,
        "catalogue-input-seed",
        &fixture_host().unwrap(),
        &build,
    );
    let output =
        compile_archive(&root(), &mut args, &inputs::compiler_loader(), None, &[]).unwrap();
    let audit = |omitted: Option<&Path>| {
        check_compiler_inputs(&output, &directory, &build, |path| {
            [manifest.as_path(), &source, &script, &included, &watched].contains(&path)
                && Some(path) != omitted
        })
    };
    let store = store::Store::new(directory.join("store"), store::MAX_BYTES);
    let archive = archive_path(&root(), &args).unwrap();
    for (index, omitted) in [None, Some(included.as_path()), Some(&watched)]
        .into_iter()
        .enumerate()
    {
        let key = format!("{index:064x}");
        let publication = store.publication(&key);
        let local = directory.join(format!("selected-{index}.a"));
        assert!(!publication
            .restore(&key, &local, || Ok(archive.clone()))
            .unwrap());
        match omitted {
            Some(path) => {
                let error = audit(omitted).unwrap_err().to_string();
                assert!(error.contains(&*path.to_string_lossy()), "{error}");
            }
            None => {
                audit(None).unwrap();
                publication.commit(&key, &local).unwrap();
            }
        }
        assert!(local.is_file());
        assert_eq!(store.root.join(key).is_dir(), omitted.is_none());
    }
}

#[test]
fn catalogue_refuses_response_files_and_external_build_directories() {
    use std::ffi::OsStr;
    let roots = [Path::new("/toolchain"), Path::new("/sdk")];
    for (name, value, reason) in [
        ("RUSTFLAGS", "-C link-arg=@flags.rsp", "response file flags"),
        (
            "CARGO_ENCODED_RUSTFLAGS",
            "-C\u{1f}link-arg=@flags.rsp",
            "response file flags",
        ),
        (
            "CARGO_BUILD_BUILD_DIR",
            "/outside",
            "external Cargo build directory",
        ),
        ("ICU4X_DATA_DIR", "/outside", "external ICU data directory"),
    ] {
        assert_eq!(
            inputs::environment_bypass(OsStr::new(name), OsStr::new(value), roots),
            Some(reason),
            "{name}"
        );
    }
    for (recipe, expected) in [
        (
            strings(&["rustc", "--", "@flags.rsp"]),
            Some("response file flags"),
        ),
        (
            strings(&[
                "rustc",
                "--config",
                "build.rustflags=['-C','link-arg=@flags.rsp']",
            ]),
            Some("response file flags"),
        ),
        (
            strings(&["rustc", "--config", "build.build-dir='/outside'"]),
            Some("external Cargo build directory"),
        ),
        (
            strings(&[
                "rustc",
                "--config",
                "build.rustflags=['--cfg','exact_native']",
            ]),
            None,
        ),
    ] {
        assert_eq!(inputs::recipe_bypass(&recipe), expected, "{recipe:?}");
    }
}

#[test]
fn catalogue_local_compile_keeps_cargo_intermediates_inside_its_build() {
    let directory = fixture_directory("catalogue-private-build");
    let _cleanup = prebuilt::Building(directory.clone());
    fs::create_dir_all(directory.join("src")).unwrap();
    let manifest = directory.join("Cargo.toml");
    fs::write(
        &manifest,
        "[workspace]\n[package]\nname='catalogue-build-seed'\nversion='0.0.0'\nedition='2021'\n",
    )
    .unwrap();
    fs::write(directory.join("src/lib.rs"), "").unwrap();
    let own = directory.join("own");
    let outside = directory.join("outside");
    let mut args = fixture_args(
        &manifest,
        "catalogue-build-seed",
        &fixture_host().unwrap(),
        &own,
    );
    args.extend(strings(&[
        "--config",
        &format!(
            "build.build-dir={}",
            toml::Value::String(outside.display().to_string())
        ),
    ]));
    let mut seed = args.clone();
    let external = outside.join("Cargo.lock");
    seed.splice(1..1, strings(&["--config", &lockfile_config(&external)]));
    compile_archive(&root(), &mut seed, &inputs::compiler_loader(), None, &[]).unwrap();
    assert!(directory.join("Cargo.lock").is_file());
    assert!(!external.exists());
    assert!(
        outside.is_dir(),
        "Cargo ignored the external build directory seed"
    );
    store::remove_if_present(&outside).unwrap();
    store::remove_if_present(&own).unwrap();
    force_build_directory(&mut args, own.to_str().unwrap());
    compile_archive(&root(), &mut args, &inputs::compiler_loader(), None, &[]).unwrap();
    assert!(archive_path(&root(), &args).unwrap().is_file());
    assert!(
        !outside.exists(),
        "the local compile left its build directory"
    );
}

#[test]
fn catalogue_private_publication_cannot_be_found_by_its_key() {
    if let Some(expected) = std::env::var_os("EXACT_TEST_PRIVATE_CATALOGUE") {
        if declared("cache:apple-device") {
            assert_eq!(read(false).unwrap(), PathBuf::from(expected));
        } else {
            assert!(read(false)
                .unwrap_err()
                .to_string()
                .contains("no cache:apple-device prerequisite"));
        }
        return;
    }
    let base = root().join("target").join(format!(
        "catalogue-private-publication-{}",
        std::process::id()
    ));
    let _cleanup = prebuilt::Building(base.clone());
    let key = "d".repeat(64);
    let keyed = base.join(&key);
    let produce = || {
        let mut inputs = inputs::Inputs::default();
        inputs.bypass = Some("unkeyable input seed");
        Catalogue {
            entries: vec![],
            key: key.clone(),
            directory: keyed.clone(),
            scratch: base.join("build"),
            inputs,
        }
    };
    let no_store = || panic!("private publication opened the store");
    let same_run = base.join("current-run");
    fs::create_dir_all(&same_run).unwrap();
    let handed_to = same_run.join("prebuilt-apple-device");
    assert_eq!(private_prebuilt(&handed_to).unwrap(), None);
    let publication = publish(false, produce(), Some(&handed_to), no_store).unwrap();
    assert_eq!(publication, handed_to);
    assert!(
        !keyed.exists(),
        "private publication is reachable by its key"
    );
    assert!(verify(&keyed, false, &key).is_err());
    assert_eq!(private_prebuilt(&handed_to).unwrap(), Some(publication));
    for prebuilt in ["cache:apple-device", ""] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "build::catalogue::tests::catalogue_private_publication_cannot_be_found_by_its_key",
            ])
            .env("EXACT_TEST_PRIVATE_CATALOGUE", &handed_to)
            .env("EXACT_HOURLY_PREBUILT", prebuilt)
            .env("EXACT_HOURLY_PUBLISHES", "cache:apple-simulator")
            .env(
                "EXACT_HOURLY_PRODUCTS",
                same_run.join("reader-row/products"),
            )
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
    assert_eq!(private_prebuilt(&base.join("next-run")).unwrap(), None);

    let watched = base.join("input");
    fs::write(&watched, "before").unwrap();
    let mut refused = produce();
    refused.inputs.snapshot.watch(&watched).unwrap();
    fs::write(&watched, "after, with another size").unwrap();
    let abandoned = base.join("refused-run");
    assert!(publish(false, refused, Some(&abandoned), no_store)
        .unwrap_err()
        .to_string()
        .contains("input changed"));
    assert!(!keyed.exists());
    assert_eq!(private_prebuilt(&abandoned).unwrap(), None);
    assert!(handed_to.is_dir());
}

#[test]
fn catalogue_store_refuses_a_valid_archive_filed_under_another_key() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-misfiled-entry-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let store = store::Store::new(directory.join("store"), 1024);
    let first = "a".repeat(64);
    let second = "b".repeat(64);
    let source = directory.join("source.a");
    fs::write(&source, b"bytes for the first key").unwrap();
    assert!(!store
        .restore(&first, &directory.join("first.a"), || Ok(source.clone()))
        .unwrap());
    fs::rename(store.root.join(first), store.root.join(&second)).unwrap();
    fs::write(&source, b"bytes for the second key").unwrap();

    let restored = directory.join("second.a");
    assert!(
        !store
            .restore(&second, &restored, || Ok(source.clone()))
            .unwrap(),
        "an archive filed under the wrong key was restored"
    );
    assert_eq!(fs::read(&restored).unwrap(), b"bytes for the second key");
    assert!(store
        .restore(&second, &directory.join("warm.a"), || panic!(
            "repaired archive missed"
        ))
        .unwrap());
}

#[test]
fn catalogue_failed_activation_preserves_already_committed_archives() {
    let directory = root().join("target").join(format!(
        "catalogue-activation-refusal-{}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let store = store::Store::new(directory.join("store"), 1024);
    let key = "a".repeat(64);
    let source = directory.join("source.a");
    fs::write(&source, b"new build").unwrap();
    let pending = directory.join("pending");
    let active = directory.join("active");
    fs::create_dir(&pending).unwrap();
    fs::create_dir(&active).unwrap();
    let previous = active.join("existing.a");
    fs::write(&previous, b"old build").unwrap();
    let publication = store.publication(&key);
    assert!(!publication
        .restore(&key, &pending.join("archive.a"), || Ok(source.clone()))
        .unwrap());
    publication
        .commit(&key, &pending.join("archive.a"))
        .unwrap();
    let failure = store::activate_catalogue(&pending, &active)
        .unwrap_err()
        .to_string();
    assert!(
        failure.contains("publish Apple catalogue") && failure.contains("active"),
        "{failure}"
    );
    assert_eq!(
        fs::read(store.root.join(&key).join("archive.a")).unwrap(),
        b"new build"
    );
    assert_eq!(fs::read(previous).unwrap(), b"old build");

    let accepted = directory.join("accepted");
    store::activate_catalogue(&pending, &accepted).unwrap();
    assert!(!pending.exists());
    assert_eq!(fs::read(accepted.join("archive.a")).unwrap(), b"new build");
}

#[test]
#[ignore = "awaits byte identity across separate snapshots of toolchain target libraries"]
fn catalogue_keys_replaced_target_library_bytes_with_the_same_size_and_mtime() {
    let directory = root()
        .join("target")
        .join(format!("catalogue-library-identity-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    let library = directory.join("libstd.rlib");
    fs::write(&library, b"before").unwrap();
    let mtime = fs::metadata(&library).unwrap().modified().unwrap();
    let before = inputs::target_libraries(&directory, &mut inputs::Snapshot::default()).unwrap();
    fs::write(&library, b"second").unwrap();
    fs::File::open(&library)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(mtime))
        .unwrap();
    let after = inputs::target_libraries(&directory, &mut inputs::Snapshot::default()).unwrap();
    assert_ne!(
        before, after,
        "changed target library bytes retained the archive key"
    );
}
