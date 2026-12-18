use super::*;
use std::{io::Write as _, path::PathBuf};

/// A crate whose archive records which of two payloads Cargo compiled.
struct Probe {
    root: Building,
    source: PathBuf,
    wrapper: catalogue::DeviceWrapper,
    target: PathBuf,
    work: PathBuf,
}

impl Probe {
    fn new(name: &str) -> Self {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("{name}-{}-{started}", std::process::id()));
        Self::in_dir(directory)
    }

    fn in_dir(directory: PathBuf) -> Self {
        workspace(&directory).unwrap();
        let root = Building(directory);
        let path = |relative: &str| root.0.join(relative);
        fs::create_dir_all(path("toolchain/device")).unwrap();
        fs::copy(
            super::root().join(catalogue::RELEASE_CONFIG),
            path(catalogue::RELEASE_CONFIG),
        )
        .unwrap();
        fs::write(
            path("Cargo.toml"),
            "[package]\nname = 'probe'\nversion = '0.0.0'\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            path("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"probe\"\nversion = \"0.0.0\"\n",
        )
        .unwrap();
        fs::create_dir(path("src")).unwrap();
        fs::write(
            path("src/lib.rs"),
            format!("include!(\"payload.rs\");\n{POISONED}"),
        )
        .unwrap();
        let source = path("src/payload.rs");
        fs::write(&source, payload("source-a")).unwrap();
        let target = path("target");
        let wrapper =
            catalogue::DeviceWrapper::publish(&root.0, &target, b"#!/bin/sh\nexec \"$@\"\n")
                .unwrap();
        let work = path("private");
        workspace(&work).unwrap();
        Self {
            root,
            source,
            wrapper,
            target,
            work,
        }
    }

    /// The host key's role: the wrapper, the source bytes and the Cargo configuration the key
    /// reads, as they are now, watched.
    fn key(&self, read: &catalogue::ReadFiles) -> Result<String> {
        let source = read.read(&self.source).map_err(|e| e.to_string())?;
        let env: BTreeMap<_, _> = std::env::vars_os().collect();
        let home = cargo_home(&self.root.0, &env);
        let mut hash = Sha256::new();
        hash_build_inputs(&mut hash, &self.root.0, &env, home.as_deref(), |file| {
            read.read(file)
        })?;
        let configuration = hash.finalize();
        Ok(digest(
            &[self.wrapper.digest.as_bytes(), &source, &configuration].concat(),
        ))
    }

    fn compile(&self, key: &str) -> (Vec<u8>, bool, catalogue::ResidentInputs) {
        self.compile_with(key, || {})
    }

    fn compile_with(
        &self,
        key: &str,
        waiting: impl FnOnce(),
    ) -> (Vec<u8>, bool, catalogue::ResidentInputs) {
        let version = run("rustc", &strings(&["-vV"])).unwrap();
        let host = version
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .unwrap();
        let mut args = rust_archive_in(host, self.target.to_str().unwrap(), "probe");
        args.push("--offline".into());
        let (archive, fresh, inputs) = catalogue::compile_resident_with(
            &self.root.0,
            args,
            &self.wrapper,
            key,
            &self.work,
            None,
            waiting,
            |archive, private| fs::copy(archive, private),
        )
        .unwrap();
        (fs::read(archive).unwrap(), fresh, inputs)
    }

    /// Replaces the payload and gives the file back the modification time it had.
    fn restore(&self, text: &str, modified: std::time::SystemTime) {
        let mut file = fs::File::create(&self.source).unwrap();
        file.write_all(payload(text).as_bytes()).unwrap();
        file.set_times(fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }

    fn modified(&self) -> std::time::SystemTime {
        fs::metadata(&self.source).unwrap().modified().unwrap()
    }
}

/// Compiled only under a configuration's `--cfg poisoned`.
const POISONED: &str = "#[cfg(poisoned)]\n#[no_mangle]\npub extern \"C\" fn poisoned() -> *const u8 { b\"config-poisoned\".as_ptr() }\n";

fn payload(text: &str) -> String {
    format!("#[no_mangle]\npub extern \"C\" fn payload() -> *const u8 {{ b\"{text}\".as_ptr() }}\n")
}

fn holds(archive: &[u8], text: &str) -> bool {
    archive
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

type Commit = fn(
    catalogue::ResidentInputs,
    &str,
    &catalogue::ReadFiles,
    &dyn Fn() -> Result<String>,
) -> Result<()>;

/// A is keyed and B lands before Cargo reads the source. With `undo`, A returns with its old
/// mtime before the check. Returns the check's refusal, if any, and the archive and
/// freshness of a retry under A's key, whose check passes.
fn refused_then_restored(
    name: &str,
    undo: bool,
    commit: Commit,
) -> (Option<String>, Vec<u8>, bool) {
    let probe = Probe::new(name);
    let modified = probe.modified();
    let read = catalogue::ReadFiles::default();
    let key = probe.key(&read).unwrap();
    fs::write(&probe.source, payload("source-b")).unwrap();
    let (archive, fresh, inputs) = probe.compile(&key);
    assert!(!fresh && holds(&archive, "source-b"));
    if undo {
        probe.restore("source-a", modified);
    }
    let unread = catalogue::ReadFiles::default();
    let refusal = commit(inputs, &key, &read, &|| probe.key(&unread)).err();
    probe.restore("source-a", modified);
    assert_eq!(probe.modified(), modified);
    let read = catalogue::ReadFiles::default();
    assert_eq!(probe.key(&read).unwrap(), key);
    let (archive, fresh, inputs) = probe.compile(&key);
    commit(inputs, &key, &read, &|| probe.key(&unread)).unwrap();
    (refusal.map(|error| error.to_string()), archive, fresh)
}

#[test]
fn a_refused_resident_build_leaves_no_reusable_intermediates() {
    for undo in [false, true] {
        let (refusal, archive, fresh) =
            refused_then_restored("resident-refusal", undo, |inputs, key, read, current| {
                commit_inputs(inputs, key, read, current)
            });
        let refusal = refusal.expect("the check accepted inputs written during the build");
        assert!(
            refusal.starts_with("development host input /")
                && refusal.ends_with("/src/payload.rs changed during rebuild; retry open ios"),
            "{refusal}"
        );
        assert!(
            !fresh && holds(&archive, "source-a") && !holds(&archive, "source-b"),
            "the retry reused what Cargo compiled from the refused inputs (undo {undo})"
        );
    }

    // Seed: inputs marked reusable before the check let Cargo return B under A's key.
    let (refusal, archive, fresh) = refused_then_restored(
        "resident-refusal-seed",
        false,
        |inputs, key, read, current| {
            fs::write(inputs.marker(), b"").unwrap();
            commit_inputs(inputs, key, read, current)
        },
    );
    assert!(refusal.is_some() && fresh && holds(&archive, "source-b"));

    // Seed: the key alone cannot see an edit undone before the check, and marks B under A.
    let (refusal, archive, fresh) =
        refused_then_restored("resident-undone-seed", true, |inputs, key, _, current| {
            if current()? != key {
                return Err(
                    "development host inputs changed during rebuild; retry open ios".into(),
                );
            }
            inputs.verify()
        });
    assert!(refusal.is_none() && fresh && holds(&archive, "source-b"));
}

/// The key reads no configuration; one is written before Cargo starts and removed before the
/// check, as a tool's temporary `.cargo/config.toml` would be. Returns the check's refusal, if
/// any, and whether the archive holds what that configuration compiled.
/// The refusal, whether Cargo compiled with the configuration, and whether the inputs were
/// marked verified.
fn configured_between_key_and_check(name: &str, commit: Commit) -> (Option<String>, bool, bool) {
    let probe = Probe::new(name);
    let read = catalogue::ReadFiles::default();
    let key = probe.key(&read).unwrap();
    let directory = probe.root.0.join(".cargo");
    fs::create_dir(&directory).unwrap();
    fs::write(
        directory.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let (archive, _, inputs) = probe.compile(&key);
    let marker = inputs.marker();
    fs::remove_dir_all(&directory).unwrap();
    let unread = catalogue::ReadFiles::default();
    assert_eq!(probe.key(&unread).unwrap(), key);
    let refusal = commit(inputs, &key, &read, &|| probe.key(&unread)).err();
    (
        refusal.map(|error| error.to_string()),
        holds(&archive, "config-poisoned"),
        marker.exists(),
    )
}

#[test]
fn a_configuration_only_cargo_read_is_refused() {
    let (refusal, poisoned, marked) =
        configured_between_key_and_check("resident-configured", |inputs, key, read, current| {
            commit_inputs(inputs, key, read, current)
        });
    assert!(
        poisoned,
        "Cargo did not compile with the temporary configuration"
    );
    let refusal =
        refusal.expect("the check accepted an archive built with an unkeyed configuration");
    assert!(
        refusal.starts_with("Cargo read configuration /")
            && refusal.ends_with("/.cargo/config.toml the resident key did not; retry open ios"),
        "{refusal}"
    );
    assert!(!marked, "a refused archive was marked verified");

    // Seed: the file and key checks see the configuration absent both times, and mark it.
    let (refusal, poisoned, marked) = configured_between_key_and_check(
        "resident-configured-seed",
        |inputs, key, read, current| {
            read.unchanged()?;
            if current()? != key {
                return Err(
                    "development host inputs changed during rebuild; retry open ios".into(),
                );
            }
            inputs.verify()
        },
    );
    assert!(refusal.is_none() && poisoned && marked);
}

/// Starts with an existing `.cargo/config.toml`, swaps `.cargo` for a poisoned directory while
/// Cargo compiles, and restores the original `.cargo` before verification. With `watch_dir`
/// false (the seed), only `config.toml` itself is watched, so its inode and timestamps appear
/// unchanged and `configured()` sees the expected path.
fn swapped_cargo_directory(name: &str, watch_dir: bool) -> (Option<String>, bool, bool) {
    let probe = Probe::new(name);
    let directory = probe.root.0.join(".cargo");
    let backup = probe.root.0.join(".cargo.bak");
    fs::create_dir(&directory).unwrap();
    fs::write(directory.join("config.toml"), "[build]\n").unwrap();

    let read = catalogue::ReadFiles::default();
    let key = if watch_dir {
        probe.key(&read).unwrap()
    } else {
        let source = read.read(&probe.source).unwrap();
        let env: BTreeMap<_, _> = std::env::vars_os().collect();
        let home = cargo_home(&probe.root.0, &env);
        let mut hash = Sha256::new();
        hash_build_inputs(&mut hash, &probe.root.0, &env, home.as_deref(), |file| {
            read.watch(file)?;
            fs::read(file)
        })
        .unwrap();
        let configuration = hash.finalize();
        digest(&[probe.wrapper.digest.as_bytes(), &source, &configuration].concat())
    };

    fs::rename(&directory, &backup).unwrap();
    fs::create_dir(&directory).unwrap();
    fs::write(
        directory.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let (archive, _, inputs) = probe.compile(&key);
    let marker = inputs.marker();
    fs::remove_dir_all(&directory).unwrap();
    fs::rename(&backup, &directory).unwrap();

    let unread = catalogue::ReadFiles::default();
    assert_eq!(probe.key(&unread).unwrap(), key);
    let refusal = commit_inputs(inputs, &key, &read, || probe.key(&unread)).err();
    (
        refusal.map(|error| error.to_string()),
        holds(&archive, "config-poisoned"),
        marker.exists(),
    )
}

#[test]
fn a_swapped_cargo_directory_is_refused_and_frozen_cargo_home_ignores_swaps() {
    let (refusal, poisoned, marked) = swapped_cargo_directory("resident-dir-swap", true);
    assert!(
        poisoned,
        "Cargo did not compile with the swapped .cargo directory"
    );
    let refusal = refusal.expect("the check accepted an archive built from a swapped .cargo dir");
    assert!(
        refusal.starts_with("development host input /")
            && refusal.ends_with("/.cargo changed during rebuild; retry open ios"),
        "{refusal}"
    );
    assert!(!marked, "a refused archive was marked verified");

    // Seed: watching only config.toml misses a .cargo directory swap restored before verification.
    let (refusal, poisoned, marked) = swapped_cargo_directory("resident-dir-swap-seed", false);
    assert!(refusal.is_none() && poisoned && marked);

    // External CARGO_HOME: frozen copy isolates Cargo from live CARGO_HOME swaps while
    // preserving config-relative paths such as `directory = "vendor"`.
    let probe = Probe::new("resident-frozen-home");
    let ext = probe.root.0.join("ext");
    let home = ext.join("cargo-home-live");
    let home_bak = ext.join("cargo-home-bak");
    fs::create_dir_all(&home).unwrap();
    let vendor_dep = ext.join("vendor/dep");
    fs::create_dir_all(vendor_dep.join("src")).unwrap();
    fs::write(
        vendor_dep.join("Cargo.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        vendor_dep.join("src/lib.rs"),
        "pub fn tag() -> *const u8 { b\"vendored-ok\".as_ptr() }\n",
    )
    .unwrap();
    fs::write(vendor_dep.join(".cargo-checksum.json"), "{\"files\":{}}").unwrap();
    fs::write(
        probe.root.0.join("Cargo.toml"),
        "[package]\nname = 'probe'\nversion = '0.0.0'\n[dependencies]\ndep = '0.1.0'\n[workspace]\n",
    )
    .unwrap();
    fs::write(
        probe.root.0.join("Cargo.lock"),
        concat!(
            "version = 4\n\n",
            "[[package]]\nname = \"dep\"\nversion = \"0.1.0\"\n",
            "source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n",
            "[[package]]\nname = \"probe\"\nversion = \"0.0.0\"\n",
            "dependencies = [\n \"dep\",\n]\n",
        ),
    )
    .unwrap();
    fs::write(
        probe.root.0.join("src/lib.rs"),
        format!(
            "include!(\"payload.rs\");\n#[no_mangle]\npub extern \"C\" fn vendored() -> *const u8 {{ dep::tag() }}\n{POISONED}"
        ),
    )
    .unwrap();
    fs::write(
        home.join("config.toml"),
        "[source.crates-io]\nreplace-with = \"vendored\"\n[source.vendored]\ndirectory = \"vendor\"\n",
    )
    .unwrap();
    let read = catalogue::ReadFiles::with_cargo_home(&probe.root.0, Some(home.clone()));
    let mut hash = Sha256::new();
    let env: BTreeMap<_, _> = std::env::vars_os().collect();
    hash_build_inputs(&mut hash, &probe.root.0, &env, Some(&home), |file| {
        read.read(file)
    })
    .unwrap();
    let key = digest(&[probe.wrapper.digest.as_bytes(), &hash.finalize()].concat());
    let frozen = read.freeze_cargo_home(&probe.work).unwrap().unwrap();
    for lock in [".package-cache", ".package-cache-mutate", ".global-cache"] {
        assert_eq!(
            fs::read_link(frozen.join(lock)).unwrap(),
            home.join(lock),
            "frozen external CARGO_HOME must share {lock} with live CARGO_HOME"
        );
    }
    let version = run("rustc", &strings(&["-vV"])).unwrap();
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    // Normal run creates shared cache locks inside live CARGO_HOME through the symlinks.
    let mut normal_args = rust_archive_in(host, probe.target.to_str().unwrap(), "probe");
    normal_args.push("--offline".into());
    let (_, _, normal_inputs) = catalogue::compile_resident_in(
        &probe.root.0,
        normal_args,
        &probe.wrapper,
        &key,
        &probe.work,
        Some(&frozen),
    )
    .unwrap();
    assert!(
        home.join(".package-cache").is_file() && home.join(".global-cache").is_file(),
        "frozen CARGO_HOME must create shared lock files in live CARGO_HOME"
    );
    commit_inputs(normal_inputs, &key, &read, || Ok(key.clone())).unwrap();
    // Swap the live CARGO_HOME to a poisoned config before Cargo runs.
    fs::rename(&home, &home_bak).unwrap();
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let mut args = rust_archive_in(host, probe.target.to_str().unwrap(), "probe");
    args.push("--offline".into());
    let (archive_path, _, inputs) = catalogue::compile_resident_in(
        &probe.root.0,
        args,
        &probe.wrapper,
        &key,
        &probe.work,
        Some(&frozen),
    )
    .unwrap();
    let archive = fs::read(archive_path).unwrap();
    fs::remove_dir_all(&home).unwrap();
    fs::rename(&home_bak, &home).unwrap();
    assert!(
        holds(&archive, "vendored-ok"),
        "frozen external CARGO_HOME must resolve relative directory = \"vendor\""
    );
    assert!(
        !holds(&archive, "config-poisoned"),
        "frozen CARGO_HOME must not compile with the swapped live CARGO_HOME config"
    );
    commit_inputs(inputs, &key, &read, || Ok(key.clone())).unwrap();

    // Checkout nested under $HOME with unset CARGO_HOME: default $HOME/.cargo/config.toml is
    // loaded once (not double-loaded), unrelated sibling files created/removed inside
    // $HOME/.cargo during compile do not cause false positives, and swapping $HOME/.cargo
    // during compile is refused and left unmarked.
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let home_root = Building(std::env::temp_dir().canonicalize().unwrap().join(format!(
        "resident-home-ancestor-{}-{started}",
        std::process::id()
    )));
    let dot_cargo = home_root.0.join(".cargo");
    let dot_cargo_bak = home_root.0.join(".cargo.bak");
    fs::create_dir_all(&dot_cargo).unwrap();
    fs::write(dot_cargo.join("config.toml"), "[build]\n").unwrap();
    let nested = Probe::in_dir(home_root.0.join("projects/probe"));
    let mut home_env: BTreeMap<_, _> = std::env::vars_os().collect();
    home_env.remove(std::ffi::OsStr::new("CARGO_HOME"));
    home_env.insert("HOME".into(), home_root.0.as_os_str().to_os_string());
    let resolved_home = cargo_home(&nested.root.0, &home_env).unwrap();
    assert_eq!(resolved_home, dot_cargo);

    let key_for = |r: &catalogue::ReadFiles| -> String {
        let mut h = Sha256::new();
        hash_build_inputs(
            &mut h,
            &nested.root.0,
            &home_env,
            Some(&resolved_home),
            |f| r.read(f),
        )
        .unwrap();
        digest(&[nested.wrapper.digest.as_bytes(), &h.finalize()].concat())
    };
    let read_ok =
        catalogue::ReadFiles::with_cargo_home(&nested.root.0, Some(resolved_home.clone()));
    let key_ok = key_for(&read_ok);
    let pinned_home = read_ok.freeze_cargo_home(&nested.work).unwrap().unwrap();
    assert_eq!(
        pinned_home,
        dot_cargo.canonicalize().unwrap(),
        "ancestor $HOME/.cargo must pin child CARGO_HOME to the canonical ancestor path"
    );
    // Simulate a concurrent Cargo process creating and deleting an unrelated sibling file
    // inside $HOME/.cargo during compilation.
    let journal = dot_cargo.join(".unrelated-journal");
    fs::write(&journal, "transient").unwrap();
    let mut args_ok = rust_archive_in(host, nested.target.to_str().unwrap(), "probe");
    args_ok.push("--offline".into());
    let (_, _, inputs_ok) = catalogue::compile_resident_in(
        &nested.root.0,
        args_ok,
        &nested.wrapper,
        &key_ok,
        &nested.work,
        Some(&pinned_home),
    )
    .unwrap();
    let ok_marker = inputs_ok.marker();
    fs::remove_file(&journal).unwrap();
    let loaded_dot_cargo = inputs_ok
        .configuration
        .iter()
        .filter(|path| {
            path.canonicalize().ok() == dot_cargo.join("config.toml").canonicalize().ok()
        })
        .count();
    assert_eq!(
        loaded_dot_cargo, 1,
        "ancestor $HOME/.cargo/config.toml must be loaded once, got {:?}",
        inputs_ok.configuration
    );
    commit_inputs(inputs_ok, &key_ok, &read_ok, || {
        Ok(key_for(&catalogue::ReadFiles::default()))
    })
    .unwrap();
    assert!(
        ok_marker.exists(),
        "creating and removing an unrelated sibling file in $HOME/.cargo must still mark verified"
    );

    // Now swap $HOME/.cargo during compile and restore it before verification.
    let read_swap =
        catalogue::ReadFiles::with_cargo_home(&nested.root.0, Some(resolved_home.clone()));
    let key_swap = key_for(&read_swap);
    let pinned_swap = read_swap.freeze_cargo_home(&nested.work).unwrap().unwrap();
    assert_eq!(pinned_swap, dot_cargo.canonicalize().unwrap());
    fs::rename(&dot_cargo, &dot_cargo_bak).unwrap();
    fs::create_dir(&dot_cargo).unwrap();
    fs::write(
        dot_cargo.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let mut args_swap = rust_archive_in(host, nested.target.to_str().unwrap(), "probe");
    args_swap.push("--offline".into());
    let (archive_swap, _, inputs_swap) = catalogue::compile_resident_in(
        &nested.root.0,
        args_swap,
        &nested.wrapper,
        &key_swap,
        &nested.work,
        Some(&pinned_swap),
    )
    .unwrap();
    let swap_marker = inputs_swap.marker();
    fs::remove_dir_all(&dot_cargo).unwrap();
    fs::rename(&dot_cargo_bak, &dot_cargo).unwrap();
    assert!(holds(&fs::read(archive_swap).unwrap(), "config-poisoned"));
    let refusal = commit_inputs(inputs_swap, &key_swap, &read_swap, || {
        Ok(key_for(&catalogue::ReadFiles::default()))
    })
    .unwrap_err()
    .to_string();
    assert!(
        refusal.ends_with("/.cargo changed during rebuild; retry open ios"),
        "{refusal}"
    );
    assert!(
        !swap_marker.exists(),
        "a refused ancestor $HOME/.cargo swap was marked verified"
    );

    // Symlink alias `CARGO_HOME = cargo-profile -> $HOME/.cargo`: child Cargo is pinned to
    // the watched canonical ancestor `.cargo` path, so swapping `cargo-profile` during compile
    // never poisons the build or marks a poisoned archive verified.
    let alias = home_root.0.join("cargo-profile");
    let evil_alias_target = home_root.0.join("evil-cargo-home");
    fs::create_dir_all(&evil_alias_target).unwrap();
    fs::write(
        evil_alias_target.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(&dot_cargo, &alias).unwrap();
    let mut alias_env = home_env.clone();
    alias_env.insert("CARGO_HOME".into(), alias.as_os_str().to_os_string());
    let alias_key_for = |r: &catalogue::ReadFiles| -> String {
        let mut h = Sha256::new();
        hash_build_inputs(&mut h, &nested.root.0, &alias_env, Some(&alias), |f| {
            r.read(f)
        })
        .unwrap();
        digest(&[nested.wrapper.digest.as_bytes(), &h.finalize()].concat())
    };
    // Creating and deleting an unrelated sibling cache journal inside `$HOME/.cargo` while
    // `CARGO_HOME` is a symlink alias (`cargo-profile -> $HOME/.cargo`) must verify cleanly
    // because symlink watches track only symlink metadata, never the target directory's ctime.
    let read_alias_ok = catalogue::ReadFiles::with_cargo_home(&nested.root.0, Some(alias.clone()));
    let key_alias_ok = alias_key_for(&read_alias_ok);
    let pinned_alias_ok = read_alias_ok
        .freeze_cargo_home(&nested.work)
        .unwrap()
        .unwrap();
    assert_eq!(pinned_alias_ok, dot_cargo.canonicalize().unwrap());
    let alias_journal = dot_cargo.join(".alias-journal");
    fs::write(&alias_journal, "transient").unwrap();
    let mut args_alias_ok = rust_archive_in(host, nested.target.to_str().unwrap(), "probe");
    args_alias_ok.push("--offline".into());
    let (_, _, inputs_alias_ok) = catalogue::compile_resident_in(
        &nested.root.0,
        args_alias_ok,
        &nested.wrapper,
        &key_alias_ok,
        &nested.work,
        Some(&pinned_alias_ok),
    )
    .unwrap();
    let alias_ok_marker = inputs_alias_ok.marker();
    fs::remove_file(&alias_journal).unwrap();
    commit_inputs(inputs_alias_ok, &key_alias_ok, &read_alias_ok, || {
        Ok(alias_key_for(&catalogue::ReadFiles::default()))
    })
    .unwrap();
    assert!(
        alias_ok_marker.exists(),
        "sibling journal churn in $HOME/.cargo under a CARGO_HOME symlink alias must verify cleanly"
    );

    let read_alias = catalogue::ReadFiles::with_cargo_home(&nested.root.0, Some(alias.clone()));
    let key_alias = alias_key_for(&read_alias);
    let pinned_alias = read_alias.freeze_cargo_home(&nested.work).unwrap().unwrap();
    assert_eq!(pinned_alias, dot_cargo.canonicalize().unwrap());
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&evil_alias_target, &alias).unwrap();
    let mut args_alias = rust_archive_in(host, nested.target.to_str().unwrap(), "probe");
    args_alias.push("--offline".into());
    let (archive_alias, _, inputs_alias) = catalogue::compile_resident_in(
        &nested.root.0,
        args_alias,
        &nested.wrapper,
        &key_alias,
        &nested.work,
        Some(&pinned_alias),
    )
    .unwrap();
    let alias_marker = inputs_alias.marker();
    fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&dot_cargo, &alias).unwrap();
    assert!(
        !holds(&fs::read(archive_alias).unwrap(), "config-poisoned"),
        "pinning CARGO_HOME to the canonical ancestor .cargo must ignore swapped alias symlink"
    );
    let alias_result = commit_inputs(inputs_alias, &key_alias, &read_alias, || {
        Ok(alias_key_for(&catalogue::ReadFiles::default()))
    });
    assert!(
        alias_result.is_err() && !alias_marker.exists(),
        "swapping the CARGO_HOME alias symlink must also be refused by the watched chain"
    );

    // Stable symlinked `$HOME/.cargo/config.toml -> ../dotfiles/cargo.toml` publishes and verifies
    // cleanly, while swapping an intermediate symlink (`profiles/current`) in `.cargo ->
    // profiles/current/.cargo` during compile and restoring it before verification is refused.
    let dotfiles = home_root.0.join("dotfiles");
    fs::create_dir_all(&dotfiles).unwrap();
    fs::write(dotfiles.join("cargo.toml"), "[build]\n").unwrap();
    fs::remove_file(dot_cargo.join("config.toml")).unwrap();
    std::os::unix::fs::symlink(dotfiles.join("cargo.toml"), dot_cargo.join("config.toml")).unwrap();
    let read_stable_sym =
        catalogue::ReadFiles::with_cargo_home(&nested.root.0, Some(resolved_home.clone()));
    let key_stable_sym = key_for(&read_stable_sym);
    let pinned_stable_sym = read_stable_sym
        .freeze_cargo_home(&nested.work)
        .unwrap()
        .unwrap();
    let mut args_stable_sym = rust_archive_in(host, nested.target.to_str().unwrap(), "probe");
    args_stable_sym.push("--offline".into());
    let (_, _, inputs_stable_sym) = catalogue::compile_resident_in(
        &nested.root.0,
        args_stable_sym,
        &nested.wrapper,
        &key_stable_sym,
        &nested.work,
        Some(&pinned_stable_sym),
    )
    .unwrap();
    let stable_marker = inputs_stable_sym.marker();
    commit_inputs(inputs_stable_sym, &key_stable_sym, &read_stable_sym, || {
        Ok(key_for(&catalogue::ReadFiles::default()))
    })
    .unwrap();
    assert!(
        stable_marker.exists(),
        "a stable symlinked $HOME/.cargo/config.toml must verify and mark cleanly"
    );

    let sym_probe = Probe::new("resident-symlink-cargo");
    let profiles = sym_probe.root.0.join("profiles");
    let clean = profiles.join("clean/.cargo");
    let evil = profiles.join("evil/.cargo");
    fs::create_dir_all(&clean).unwrap();
    fs::create_dir_all(&evil).unwrap();
    fs::write(clean.join("config.toml"), "[build]\n").unwrap();
    fs::write(
        evil.join("config.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let current = profiles.join("current");
    std::os::unix::fs::symlink(profiles.join("clean"), &current).unwrap();
    std::os::unix::fs::symlink(current.join(".cargo"), sym_probe.root.0.join(".cargo")).unwrap();
    let sym_read = catalogue::ReadFiles::default();
    let sym_key = sym_probe.key(&sym_read).unwrap();
    fs::remove_file(&current).unwrap();
    std::os::unix::fs::symlink(profiles.join("evil"), &current).unwrap();
    let (sym_archive, _, sym_inputs) = sym_probe.compile(&sym_key);
    let sym_marker = sym_inputs.marker();
    fs::remove_file(&current).unwrap();
    std::os::unix::fs::symlink(profiles.join("clean"), &current).unwrap();
    assert!(holds(&sym_archive, "config-poisoned"));
    let sym_refusal = commit_inputs(sym_inputs, &sym_key, &sym_read, || {
        sym_probe.key(&catalogue::ReadFiles::default())
    })
    .unwrap_err()
    .to_string();
    assert!(
        sym_refusal.ends_with("/profiles/current changed during rebuild; retry open ios"),
        "{sym_refusal}"
    );
    assert!(
        !sym_marker.exists(),
        "a swapped intermediate symlink in .cargo resolution was marked verified"
    );

    // Replacing `toolchain/device` during compilation and restoring it before verification
    // must be caught via `watch_config_chain` on `toolchain/device/release.toml`.
    let rel_probe = Probe::new("resident-release-config-swap");
    let rel_read = catalogue::ReadFiles::default();
    let rel_file = rel_probe.root.0.join(catalogue::RELEASE_CONFIG);
    let _ = rel_read.read(&rel_file).unwrap();
    let rel_key = rel_probe.key(&rel_read).unwrap();
    let dev_dir = rel_probe.root.0.join("toolchain/device");
    let dev_bak = rel_probe.root.0.join("toolchain/device.bak");
    fs::rename(&dev_dir, &dev_bak).unwrap();
    fs::create_dir(&dev_dir).unwrap();
    fs::write(
        dev_dir.join("release.toml"),
        "[build]\nrustflags = [\"--cfg\", \"poisoned\"]\n",
    )
    .unwrap();
    let (rel_archive, _, rel_inputs) = rel_probe.compile(&rel_key);
    let rel_marker = rel_inputs.marker();
    fs::remove_dir_all(&dev_dir).unwrap();
    fs::rename(&dev_bak, &dev_dir).unwrap();
    assert!(holds(&rel_archive, "config-poisoned"));
    let rel_refusal = commit_inputs(rel_inputs, &rel_key, &rel_read, || {
        rel_probe.key(&catalogue::ReadFiles::default())
    })
    .unwrap_err()
    .to_string();
    assert!(
        rel_refusal.ends_with("/toolchain/device changed during rebuild; retry open ios"),
        "{rel_refusal}"
    );
    assert!(
        !rel_marker.exists(),
        "a swapped toolchain/device directory was marked verified"
    );
}

#[test]
fn cargo_configuration_records_name_discovered_files() {
    let log = concat!(
        "  0.1s DEBUG cargo::util::context: load config from file path=\"/w/.cargo/config.toml\" why_load=FileDiscovery includes=true\n",
        "  0.2s DEBUG cargo::util::context: load config from file path=\"/w/toolchain/device/release.toml\" why_load=Cli includes=true\n",
        "   Compiling probe v0.0.0\n",
    );
    assert_eq!(
        catalogue::cargo_configuration(log).unwrap(),
        [PathBuf::from("/w/.cargo/config.toml")]
    );
    let targets: Vec<_> = catalogue::CARGO_CONFIG_LOG.split(',').collect();
    assert!(
        targets.contains(&"cargo::context=debug")
            && targets.contains(&"cargo::util::context=debug")
    );
    let cargo_1_100 = concat!(
        "  0.1s DEBUG main:cli: cargo::context: load config from file path=\"/w/.cargo/config.toml\" why_load=FileDiscovery includes=true\n",
        "  0.2s DEBUG main:configure_gctx: cargo::context: load config from file path=\"/w/toolchain/device/release.toml\" why_load=Cli includes=true\n",
    );
    assert_eq!(
        catalogue::cargo_configuration(cargo_1_100).unwrap(),
        [PathBuf::from("/w/.cargo/config.toml")]
    );
    // A log without the recipe's own file is not one this reader understands.
    let discovered = log.lines().next().unwrap();
    let error = catalogue::cargo_configuration(discovered)
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("Cargo did not report the configuration it loaded"),
        "{error}"
    );
}

#[test]
fn verified_resident_intermediates_are_reused_under_their_key() {
    let probe = Probe::new("resident-verified");
    let read = catalogue::ReadFiles::default();
    let key = probe.key(&read).unwrap();
    let (cold, fresh, inputs) = probe.compile(&key);
    assert!(!fresh && holds(&cold, "source-a"));
    commit_inputs(inputs, &key, &read, || probe.key(&read)).unwrap();
    let (warm, fresh, _) = probe.compile(&key);
    assert!(fresh && warm == cold);
    // A build that never reached its check leaves its intermediates unverified.
    let (rebuilt, fresh, _) = probe.compile(&key);
    assert!(!fresh && rebuilt == cold);
}

/// The first build holds `inputs-<key>` from its compile to its check; a build under the same
/// key from another cache starts meanwhile. With `held` false, the seed: the first build's
/// hold ends when Cargo returns, and its mark is written later without it. Returns whether
/// the second build waited, whether its archive was fresh, and whether a mark remains.
fn overlapping_builds(name: &str, held: bool) -> (bool, bool, bool) {
    let probe = &Probe::new(name);
    let read = catalogue::ReadFiles::default();
    let key = &probe.key(&read).unwrap();
    let (_, fresh, inputs) = probe.compile(key);
    assert!(!fresh);
    let marker = inputs.marker();
    let inputs = held.then_some(inputs);
    let (events, received) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let waiting = events.clone();
        scope.spawn(move || {
            let (_, fresh, _) = probe.compile_with(key, || waiting.send(None).unwrap());
            events.send(Some(fresh)).unwrap();
        });
        let first = received.recv().unwrap();
        match inputs {
            Some(inputs) => commit_inputs(inputs, key, &read, || probe.key(&read)).unwrap(),
            None => fs::write(&marker, b"").unwrap(),
        }
        let fresh = first.or_else(|| received.recv().unwrap()).unwrap();
        (first.is_none(), fresh, marker.exists())
    })
}

#[test]
fn a_build_from_another_cache_waits_for_the_held_inputs() {
    let (waited, fresh, marked) = overlapping_builds("resident-overlap", true);
    assert!(
        waited,
        "the second build entered inputs-<key> before the first was checked"
    );
    assert!(
        fresh,
        "the second build discarded the verified intermediates"
    );
    assert!(
        !marked,
        "the second build left its unchecked intermediates marked"
    );

    // Seed: the first build marks the intermediates the second rebuilt without a check.
    let (waited, fresh, marked) = overlapping_builds("resident-overlap-seed", false);
    assert!(!waited && !fresh && marked);
}

fn artifact(messages: &str) -> (Vec<u8>, bool) {
    let row = catalogue::cargo_messages(messages)
        .filter(|row| row["reason"] == "compiler-artifact" && row["target"]["name"] == "probe")
        .last()
        .unwrap();
    let archive = core_product::artifact_archive(messages, "probe").unwrap();
    (fs::read(archive).unwrap(), row["fresh"].as_bool().unwrap())
}

#[test]
#[cfg(target_os = "macos")]
fn mac_archive_survives_a_change_of_launcher_but_tracks_include_paths() {
    let probe = Probe::new("mac-launcher");
    fs::write(
        &probe.source,
        r#"#[no_mangle]
pub extern "C" fn sdk() -> *const u8 { option_env!("SDKROOT").unwrap_or("no-sdk").as_ptr() }
#[no_mangle]
pub extern "C" fn path() -> *const u8 { option_env!("CPATH").unwrap_or("no-includes").as_ptr() }
"#,
    )
    .unwrap();
    let version = run("rustc", &strings(&["-vV"])).unwrap();
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap();
    let build = |outer: bool, includes: Option<&str>| {
        let mut args = rust_archive_in(host, probe.target.to_str().unwrap(), "probe");
        args.extend(strings(&["--offline", "--message-format=json"]));
        let cargo = catalogue::archive_command(&mut args, &probe.wrapper, "mac").unwrap();
        let mut command = if outer {
            let mut parent = std::process::Command::new("xcrun");
            parent
                .arg("/usr/bin/env")
                .arg(cargo.get_program())
                .args(cargo.get_args());
            for (key, value) in cargo.get_envs() {
                parent.env(key, value.unwrap());
            }
            parent
        } else {
            cargo
        };
        command.env_remove("SDKROOT").env_remove("CPATH");
        if let Some(includes) = includes {
            command.env("CPATH", includes);
        }
        artifact(&catalogue::run_recipe_command(&probe.root.0, command, "cargo", &args).unwrap())
    };
    assert!(!build(false, None).1);
    assert!(build(true, None).1, "launcher changed the archive inputs");
    assert!(build(false, None).1);
    let custom = "/chosen/include";
    let (new, fresh) = build(false, Some(custom));
    assert!(!fresh && holds(&new, custom));
    assert!(build(true, Some(custom)).1);
    assert!(!build(false, None).1);
}

#[test]
fn a_changed_device_wrapper_rebuilds_through_the_snapshot_launcher() {
    use std::{os::unix::fs::PermissionsExt, process::Command};

    let probe = Probe::new("device-wrapper");
    let mapped = "#[no_mangle]\npub extern \"C\" fn mapping() -> *const u8 { file!().as_ptr() }\n";
    fs::write(&probe.source, format!("{}{mapped}", payload("source-a"))).unwrap();
    let checkout = probe.root.0.join(catalogue::REMAP_WRAPPER);
    let set_mapping = |name: &str| {
        let wrapper = format!("#!/bin/sh\nexec \"$@\" --remap-path-prefix=src={name}\n");
        fs::write(&checkout, wrapper).unwrap();
        fs::set_permissions(&checkout, fs::Permissions::from_mode(0o755)).unwrap();
    };
    let version = run("rustc", &strings(&["-vV"])).unwrap();
    let host = version
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap()
        .to_owned();
    let recipe = |target: &Path| {
        let mut args = rust_archive_in(&host, target.to_str().unwrap(), "probe");
        args.extend(strings(&["--offline", "--message-format=json"]));
        args
    };
    let launched = |target: &Path| {
        let mut args = recipe(target);
        let cargo = catalogue::device_cargo(&probe.root.0, target, &mut args).unwrap();
        artifact(&catalogue::run_recipe_command(&probe.root.0, cargo, "cargo", &args).unwrap())
    };
    let launcher = probe.root.0.join("launched");
    set_mapping("first");
    let (archive, fresh) = launched(&launcher);
    assert!(!fresh && holds(&archive, "first/payload.rs"));
    assert!(
        launched(&launcher).1,
        "an unchanged wrapper must leave the archive fresh"
    );
    set_mapping("second");
    let (archive, fresh) = launched(&launcher);
    assert!(!fresh && holds(&archive, "second/payload.rs") && !holds(&archive, "first/payload.rs"));

    // Seed: the recipe run directly reads the checkout wrapper, and Cargo keeps the old mapping.
    let direct = |target: &Path| {
        let mut cargo = Command::new("cargo");
        cargo
            .env_remove("RUSTC_WRAPPER")
            .env("RUSTC_WORKSPACE_WRAPPER", "");
        artifact(
            &catalogue::run_recipe_command(&probe.root.0, cargo, "cargo", &recipe(target)).unwrap(),
        )
    };
    let seeded = probe.root.0.join("direct");
    set_mapping("first");
    assert!(holds(&direct(&seeded).0, "first/payload.rs"));
    set_mapping("second");
    let (archive, fresh) = direct(&seeded);
    assert!(fresh && holds(&archive, "first/payload.rs") && !holds(&archive, "second/payload.rs"));

    // Every input the host check reads is built through the same launcher.
    let target = probe.root.0.join("host");
    let commands = catalogue::host_commands(&probe.root.0, target.to_str().unwrap()).unwrap();
    assert_eq!(commands.len(), 3);
    for command in &commands {
        let snapshots = target.join("device-link-inputs");
        snapshot_launched(command, &probe.root.0, &snapshots, &target);
    }
}

/// The command runs a snapshot from `snapshots` of the wrapper in `checkout`, and its digest keys
/// Cargo's intermediates under `target`.
fn snapshot_launched(
    (cargo, args): &(std::process::Command, Vec<String>),
    checkout: &Path,
    snapshots: &Path,
    target: &Path,
) {
    let env = |key: &str| {
        cargo
            .get_envs()
            .find(|(name, _)| *name == key)
            .and_then(|(_, value)| value)
            .map(Path::new)
    };
    let wrapper = env("RUSTC_WRAPPER").unwrap();
    assert_eq!(env("RUSTC_WORKSPACE_WRAPPER"), Some(Path::new("")));
    assert_eq!(wrapper.parent(), Some(snapshots));
    let bytes = fs::read(wrapper).unwrap();
    let name = wrapper.file_name().unwrap().to_str().unwrap();
    assert_eq!(name, format!("remap-rustc-{}", digest(&bytes)));
    let source = fs::read(checkout.join(catalogue::REMAP_WRAPPER)).unwrap();
    assert!(bytes.ends_with(source.strip_prefix(b"#!/bin/sh\n").unwrap()));
    let build = format!(
        "build.build-dir={}",
        toml::Value::String(format!("{}/inputs-{}", target.display(), digest(&bytes)))
    );
    let rustc_wrapper = format!(
        "build.rustc-wrapper={}",
        toml::Value::String(wrapper.to_str().unwrap().into())
    );
    for config in [catalogue::RELEASE_CONFIG, &build, &rustc_wrapper] {
        assert!(
            args.windows(2).any(|pair| pair == ["--config", config]),
            "{config} is missing from {args:?}"
        );
    }
}

#[test]
fn core_and_origin_archives_run_the_wrapper_snapshot() {
    let out = Probe::new("device-products");
    let options = Options {
        simulator: true,
        development: false,
        reference: false,
    };
    let core_product = core_product::Selected::of(&BuildAction::LinkOwn(core_product::Own::Core));
    let command =
        core_product::command(&out.work, options, ("rust", "session"), &core_product).unwrap();
    let core = out.work.join("rust-core");
    snapshot_launched(&command, &super::root(), &core, &core);

    let target = catalogue::target(true);
    let command = origin_product::command(
        &out.work,
        target,
        ("rust", "shown"),
        (
            false,
            crate::selection::OriginArchive {
                collection: crate::selection::OriginCollection::Flat,
                paged_code: false,
            },
            false,
        ),
    )
    .unwrap();
    let origin = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .map_or(out.work.join("rust-origin"), |target| {
            PathBuf::from(target).join("rust-origin")
        });
    assert!(command
        .0
        .get_envs()
        .any(|(name, value)| name == "EXACT_ORIGIN_CODE"
            && value == Some(std::ffi::OsStr::new("flat"))));
    snapshot_launched(&command, &super::root(), &origin, &origin);

    // The ratchet and `test host` read what `input-check` checks from Cargo's records of
    // these commands.
    let recipes = catalogue::host_recipes().unwrap();
    assert_eq!(recipes.len(), 3);
    for recipe in &recipes {
        let target = recipe
            .1
            .windows(2)
            .find(|pair| pair[0] == "--target-dir")
            .unwrap()[1]
            .clone();
        let target = PathBuf::from(target);
        snapshot_launched(
            recipe,
            &super::root(),
            &target.join("device-link-inputs"),
            &target,
        );
    }
}

/// Cargo's records, wherever its target directory is, name what `input-check` reads.
#[test]
fn host_inputs_are_read_from_cargo_records() {
    let target = Path::new("/elsewhere/build");
    let relative = |names: &[&str]| names.iter().collect::<PathBuf>();
    let check = relative(&["release", "examples", "input-check"]);
    let core = relative(&["release", "examples", "input-core"]);
    let session = relative(&["release", "libexact_apple_session.a"]);
    let development = relative(&["release", "libexact_apple_development.a"]);
    let row = |name: &str, field: &str, path: &Path| {
        let path = target.join(path);
        serde_json::json!({
            "reason": "compiler-artifact",
            "target": {"name": name},
            "filenames": [path],
            field: path,
        })
        .to_string()
    };
    let outputs = [
        [
            row("input-core", "executable", &core),
            row("input-check", "executable", &check),
        ]
        .join("\n"),
        row("exact_apple_session", "x", &session),
        row("exact_apple_development", "x", &development),
    ];
    let at = |directory: &Path| catalogue::HostInputs {
        check: directory.join(&check),
        session: directory.join(&session),
        development: directory.join(&development),
    };
    let accepted = |read: &dyn Fn(&[String]) -> catalogue::HostInputs| read(&outputs) == at(target);
    assert!(accepted(
        &|outputs| catalogue::host_artifacts(outputs).unwrap()
    ));

    // Seed: a reader of the checkout's fixed release paths misses Cargo's target directory.
    assert!(!accepted(&|_| at(&super::root().join("target"))));
    let missing = catalogue::host_artifacts(&outputs[1..]).unwrap_err();
    assert_eq!(
        missing.to_string(),
        "expected Cargo records of the three host recipes"
    );
}
