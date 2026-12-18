use super::*;
use crate::tool_command;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, process::Command};

#[path = "catalogue_audit.rs"]
mod audit;
use audit::check_compiler_inputs;

#[path = "catalogue_inputs.rs"]
pub(super) mod inputs;

#[path = "catalogue_recipe_runner.rs"]
mod recipe_runner;

include!("catalogue_recipe.rs");

#[path = "catalogue_store.rs"]
mod store;

const SKELIOS: &str = "target/skelios";
const PRIVATE_STAMP: &str = "private";

pub(super) fn root_manifest_input(bytes: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| format!("read root Cargo.toml as UTF-8: {error}; fix Cargo.toml"))?;
    let mut manifest: toml::Table = text
        .parse()
        .map_err(|error| format!("parse root Cargo.toml: {error}; fix Cargo.toml"))?;
    if let Some(workspace) = manifest
        .get_mut("workspace")
        .and_then(toml::Value::as_table_mut)
    {
        for key in ["members", "exclude", "default-members"] {
            workspace.remove(key);
        }
    }
    toml::to_string(&manifest).map_err(|error| {
        format!("serialize root Cargo.toml for the Apple build key: {error}").into()
    })
}

#[cfg(test)]
fn fixture_directory(name: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into());
    root()
        .join(target)
        .join(format!("{name}-{}", std::process::id()))
}

fn names(simulator: bool) -> (&'static str, &'static str, &'static str) {
    if simulator {
        ("simulator", "iphonesimulator", "cache:apple-simulator")
    } else {
        ("device", "iphoneos", "cache:apple-device")
    }
}

pub(super) fn declared(name: &str) -> bool {
    std::env::var("EXACT_HOURLY_PREBUILT")
        .is_ok_and(|names| names.split_whitespace().any(|candidate| candidate == name))
}

fn directory(simulator: bool, key: &str) -> PathBuf {
    root()
        .join(SKELIOS)
        .join("published")
        .join(names(simulator).0)
        .join(key)
}

fn verify(directory: &Path, simulator: bool, expected: &str) -> Result<()> {
    if directory.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        && fs::read_to_string(directory.join("stamp")).as_deref().ok() == Some(expected)
    {
        return Ok(());
    }
    let platform = names(simulator).0;
    Err(Failure::environment(format!(
        "{platform} catalogue for inputs {expected} was not published or has a stale stamp; run exact-apple-tool prebuild {platform}"
    )))
}

struct Entry {
    args: Vec<String>,
    archive: PathBuf,
    key: String,
}

impl Entry {
    fn recipe_directory(&self) -> Result<&std::ffi::OsStr> {
        let directory =
            flag(&self.args, "--target-dir").ok_or("archive recipe lacks its directory")?;
        Path::new(directory)
            .file_name()
            .ok_or_else(|| "archive recipe lacks its name".into())
    }
}

struct Catalogue {
    entries: Vec<Entry>,
    key: String,
    directory: PathBuf,
    scratch: PathBuf,
    inputs: inputs::Inputs,
}

impl Catalogue {
    fn load(simulator: bool) -> Result<Self> {
        Self::load_with(simulator, |path| fs::read(path))
    }

    fn load_with(
        simulator: bool,
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        Self::load_recipes(simulator, super::archive_recipes(simulator), read)
    }

    fn load_recipes(
        simulator: bool,
        recipes: Vec<Vec<String>>,
        read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self> {
        let packages = recipes
            .iter()
            .map(|args| package(args))
            .collect::<Result<BTreeSet<_>>>()?;
        let targets = recipes
            .iter()
            .map(|args| recipe_target(args))
            .collect::<Result<BTreeSet<_>>>()?;
        let inputs = inputs::Inputs::load(names(simulator).1, &packages, &targets, &recipes, read)?;
        let mut hash = Sha256::new();
        inputs::frame(&mut hash, b"apple-catalogue-v1");
        let entries = recipes
            .into_iter()
            .map(|args| {
                let archive = archive_path(&root(), &args)?;
                let key = inputs.key(package(&args)?, recipe_target(&args)?, &args);
                inputs::frame(&mut hash, key.as_bytes());
                Ok(Entry { args, archive, key })
            })
            .collect::<Result<Vec<_>>>()?;
        let key = format!("{:x}", hash.finalize());
        let directory = directory(simulator, &key);
        Ok(Self {
            entries,
            key,
            directory,
            scratch: Path::new(SKELIOS)
                .join("catalogue-build")
                .join(names(simulator).0),
            inputs,
        })
    }

    fn read(&self, simulator: bool) -> Result<PathBuf> {
        if let Some(reason) = self.inputs.bypass {
            return Err(Failure::environment(format!(
                "{} catalogue inputs are unkeyable ({reason}); prepare and link in one build",
                names(simulator).0
            )));
        }
        verify(&self.directory, simulator, &self.key)?;
        self.inputs.snapshot.verify()?;
        Ok(self.directory.clone())
    }
}

/// Under the hourly tier a catalogue is read by a unit that declares it and by its own
/// publisher, which checks what it has just published.
fn reads(publishes: Option<&str>, declared: bool, resource: &str) -> bool {
    declared || publishes.is_none_or(|name| name == resource)
}

fn tier_prebuilt(simulator: bool) -> Option<PathBuf> {
    // The hourly tier allocates a products directory per row under its run directory.
    let products = PathBuf::from(std::env::var_os("EXACT_HOURLY_PRODUCTS")?);
    let run = products.parent()?.parent()?;
    products
        .is_absolute()
        .then(|| run.join(format!("prebuilt-apple-{}", names(simulator).0)))
}

fn private_prebuilt(directory: &Path) -> Result<Option<PathBuf>> {
    match directory.symlink_metadata() {
        Ok(meta)
            if meta.is_dir()
                && fs::read_to_string(directory.join("stamp")).as_deref().ok()
                    == Some(PRIVATE_STAMP) =>
        {
            Ok(Some(directory.to_path_buf()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(Failure::environment(format!(
            "invalid private Apple catalogue {}; rerun its publisher",
            directory.display()
        ))),
    }
}

pub(super) fn read(simulator: bool) -> Result<PathBuf> {
    let (platform, _, resource) = names(simulator);
    let publishes = std::env::var("EXACT_HOURLY_PUBLISHES").ok();
    let declared = declared(resource);
    if !reads(publishes.as_deref(), declared, resource) {
        return Err(Failure::environment(format!(
            "{platform} catalogue reader has no {resource} prerequisite; declare it in prebuilt"
        )));
    }
    if declared || publishes.as_deref() == Some(resource) {
        if let Some(directory) = tier_prebuilt(simulator) {
            if let Some(publication) = private_prebuilt(&directory)? {
                return Ok(publication);
            }
        }
    }
    Catalogue::load(simulator)?.read(simulator)
}

pub(crate) fn prepare(simulator: bool) -> Result<PathBuf> {
    let (_, _, resource) = names(simulator);
    let publishes = std::env::var("EXACT_HOURLY_PUBLISHES").ok();
    if declared(resource) || publishes.as_deref().is_some_and(|name| name != resource) {
        return read(simulator);
    }
    let private = (publishes.as_deref() == Some(resource))
        .then(|| tier_prebuilt(simulator))
        .flatten();
    publish(
        simulator,
        Catalogue::load(simulator)?,
        private.as_deref(),
        store::Store::machine,
    )
}

fn publish(
    simulator: bool,
    catalogue: Catalogue,
    handed_to: Option<&Path>,
    open_store: impl FnOnce() -> Result<store::Store>,
) -> Result<PathBuf> {
    let loader = catalogue.inputs.loader.clone();
    let wrapper = catalogue.inputs.wrapper.clone();
    publish_with_compiler(
        simulator,
        catalogue,
        handed_to,
        open_store,
        None,
        |args, jobs| compile_archive(&root(), args, &loader, Some(jobs), &wrapper),
    )
}

fn publish_with_compiler(
    simulator: bool,
    catalogue: Catalogue,
    handed_to: Option<&Path>,
    open_store: impl FnOnce() -> Result<store::Store>,
    jobs: Option<usize>,
    compile: impl Fn(&mut Vec<String>, usize) -> Result<String> + Sync,
) -> Result<PathBuf> {
    let (platform, _, _) = names(simulator);
    let parent = catalogue.directory.parent().unwrap();
    let publish = || -> std::io::Result<_> {
        fs::create_dir_all(parent)?;
        store::lock(&parent.join("publish.lock"))
    };
    let _lock =
        publish().map_err(|error| format!("lock {platform} catalogue publication: {error}"))?;
    if catalogue.inputs.bypass.is_none() && catalogue.directory.exists() {
        return catalogue.read(simulator);
    }
    let jobs = jobs.map_or_else(recipe_runner::job_limit, Ok)?;
    let mut private = catalogue.inputs.bypass.is_some();
    let store = if let Some(reason) = catalogue.inputs.bypass {
        eprintln!("Apple catalogue store bypassed: {reason}; using local builds");
        None
    } else {
        open_store()
            .inspect_err(|error| {
                eprintln!("Apple catalogue store is unavailable: {error}; using local builds")
            })
            .ok()
    };
    let pending = catalogue.directory.with_extension("building");
    store::remove_if_present(&pending).map_err(|e| e.to_string())?;
    fs::create_dir(&pending).map_err(|e| e.to_string())?;
    let _cleanup = prebuilt::Building(pending.clone());
    let scratch = &catalogue.scratch;
    // Cargo uses source mtimes for freshness. A catalogue with any changed inputs
    // needs its own intermediates, including when only some of those inputs are backdated.
    let generation = scratch.join(&catalogue.key);
    let workspace = root();
    let absolute = workspace.join(&generation);
    store::remove_if_present(&absolute)
        .map_err(|error| format!("reset Apple catalogue intermediates: {error}"))?;
    let _scratch_cleanup = prebuilt::Building(absolute);
    let store_publication = store
        .as_ref()
        .map(|store| store.publication(&catalogue.key));
    let outcomes = recipe_runner::run(&catalogue.entries, jobs, |entry, jobs| {
        let relative = entry
            .archive
            .strip_prefix(root().join(SKELIOS))
            .map_err(|e| e.to_string())?;
        let copy = pending.join(relative);
        fs::create_dir_all(copy.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut unkeyable = false;
        let build = || {
            eprintln!("Apple {platform} catalogue builds {}", relative.display());
            let mut args = entry.args.clone();
            let directory = args
                .windows(2)
                .position(|pair| pair[0] == "--target-dir")
                .ok_or("archive recipe lacks its directory")?
                + 1;
            args[directory] = generation
                .join(entry.recipe_directory()?)
                .display()
                .to_string();
            if catalogue.inputs.bypass.is_some() {
                let private = args[directory].clone();
                force_build_directory(&mut args, &private);
            }
            let output = compile(&mut args, jobs)?;
            if catalogue.inputs.bypass.is_none() {
                let package = package(&args)?;
                let dir = workspace.join(&args[directory]);
                #[cfg(debug_assertions)]
                let started = std::time::Instant::now();
                let checked = check_compiler_inputs(&output, &workspace, &dir, |path| {
                    catalogue.inputs.covers(package, path)
                });
                #[cfg(debug_assertions)]
                if std::env::var_os("EXACT_TEST_CATALOGUE_AUDIT").is_some() {
                    eprintln!(
                        "Apple {package} dependency audit: {:?}; {:?}",
                        started.elapsed(),
                        checked
                    );
                }
                if let Err(error) = checked {
                    unkeyable = true;
                    eprintln!(
                        "Apple catalogue archive {} stays local: {error}",
                        relative.display()
                    );
                }
            }
            archive_path(&root(), &args)
        };
        let hit = if let Some(store) = &store_publication {
            let hit = store.restore(&entry.key, &copy, build)?;
            if !hit && !unkeyable {
                #[cfg(debug_assertions)]
                let started = std::time::Instant::now();
                catalogue
                    .inputs
                    .verify_archive(package(&entry.args)?, recipe_target(&entry.args)?)?;
                #[cfg(debug_assertions)]
                if std::env::var_os("EXACT_TEST_CATALOGUE_AUDIT").is_some() {
                    eprintln!("Apple archive input verification: {:?}", started.elapsed());
                }
                store.commit(&entry.key, &copy)?;
            }
            hit
        } else {
            store::build_into(&copy, build)?;
            false
        };
        Ok((hit, unkeyable))
    })?;
    let hits = outcomes.iter().filter(|(hit, _)| *hit).count();
    private |= outcomes.iter().any(|(_, unkeyable)| *unkeyable);
    // The catalogue stamp covers the whole input set, including restored archives.
    #[cfg(debug_assertions)]
    let started = std::time::Instant::now();
    catalogue.inputs.snapshot.verify()?;
    #[cfg(debug_assertions)]
    if std::env::var_os("EXACT_TEST_CATALOGUE_AUDIT").is_some() {
        eprintln!(
            "Apple catalogue input verification: {:?}",
            started.elapsed()
        );
    }
    let publication = if private {
        match handed_to {
            Some(path) => path.to_path_buf(),
            None => {
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_err(|error| error.to_string())?
                    .as_nanos();
                catalogue
                    .directory
                    .with_extension(format!("private-{time}-{}", std::process::id()))
            }
        }
    } else {
        catalogue.directory.clone()
    };
    let stamp = if private {
        PRIVATE_STAMP
    } else {
        &catalogue.key
    };
    fs::write(pending.join("stamp"), stamp).map_err(|error| error.to_string())?;
    store::activate_catalogue(&pending, &publication)?;
    if let Ok(directories) = root().join(scratch).read_dir() {
        for directory in directories.flatten() {
            if directory.file_name() != catalogue.key.as_str() {
                if let Err(error) = store::remove_if_present(&directory.path()) {
                    eprintln!("cannot remove old Apple catalogue intermediates: {error}");
                }
            }
        }
    }
    eprintln!(
        "Apple {platform} catalogue restored {hits}/{} archives",
        catalogue.entries.len()
    );
    Ok(publication)
}

fn cargo_options_end(args: &[String]) -> usize {
    args.iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len())
}

pub(super) fn force_build_directory(args: &mut Vec<String>, directory: &str) {
    let config = format!("build.build-dir={}", toml::Value::String(directory.into()));
    let position = cargo_options_end(args);
    args.splice(position..position, strings(&["--config", &config]));
}

pub(super) fn compile_archive(
    workspace: &Path,
    args: &mut Vec<String>,
    loader: &[PathBuf],
    jobs: Option<usize>,
    wrapper_bytes: &[u8],
) -> Result<String> {
    let archive = archive_path(workspace, args)?;
    let position = cargo_options_end(args);
    args.insert(position, "--message-format=json".into());
    let target = archive_directory(workspace, args)?;
    let wrapper = if recipe_configs(args).any(|config| config == RELEASE_CONFIG) {
        let cache = target.parent().ok_or("archive directory needs a parent")?;
        Some(DeviceWrapper::publish(
            workspace,
            &cache.join("device-link-inputs"),
            wrapper_bytes,
        )?)
    } else {
        None
    };
    let run = || {
        let mut cargo = recipe_runner::cargo(jobs);
        let mut args = args.clone();
        if let Some(wrapper) = &wrapper {
            wrapper.configure(&mut cargo, &mut args)?;
        }
        run_catalogue_command(workspace, cargo, "cargo", &args, loader)
    };
    let output = run()?;
    match archive_fresh(&archive, &output) {
        Some(false) => return Ok(output),
        None => return Err("Cargo did not report the selected Apple archive".into()),
        Some(true) => {}
    }
    // Cargo can report an old object as fresh when its changed source has an older
    // mtime. On a key miss an already-fresh archive cannot establish these inputs.
    store::remove_if_present(&target)
        .map_err(|error| format!("reset fresh Apple archive after a key miss: {error}"))?;
    let output = run()?;
    if archive_fresh(&archive, &output) != Some(false) {
        return Err("Cargo did not compile the selected Apple archive in a clean directory".into());
    }
    Ok(output)
}

fn run_catalogue_tool(program: &str, args: &[String], paths: &[PathBuf]) -> Result<String> {
    run_catalogue_command(&root(), tool_command(program), program, args, paths)
}

fn run_catalogue_command(
    workspace: &Path,
    mut command: std::process::Command,
    program: &str,
    args: &[String],
    paths: &[PathBuf],
) -> Result<String> {
    if paths.is_empty() {
        command.env_remove(inputs::LOADER);
    } else {
        command.env(
            inputs::LOADER,
            std::env::join_paths(paths).map_err(|e| e.to_string())?,
        );
    }
    run_recipe_command(workspace, command, program, args)
}

/// The configuration files Cargo reports it discovered, from its `cargo::context` (Cargo 1.100+)
/// or legacy `cargo::util::context` debug log. Each resident recipe names its release configuration
/// on the command line, so a log without that record is one this reader no longer understands.
pub(super) fn cargo_configuration(log: &str) -> Result<Vec<PathBuf>> {
    let mut discovered = Vec::new();
    let mut command_line = false;
    for line in log.lines() {
        let Some((_, record)) = line.split_once("load config from file path=\"") else {
            continue;
        };
        let Some((path, rest)) = record.split_once('"') else {
            return Err(format!("read Cargo's configuration record: {line}").into());
        };
        if rest.split_whitespace().any(|field| field == "why_load=Cli") {
            command_line = true;
        } else {
            discovered.push(PathBuf::from(path));
        }
    }
    if !command_line {
        return Err(
            "Cargo did not report the configuration it loaded; check the pinned toolchain".into(),
        );
    }
    Ok(discovered)
}

pub(super) fn cargo_messages(output: &str) -> impl Iterator<Item = serde_json::Value> + '_ {
    output
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
}

#[cfg(test)]
pub(super) fn compile_resident(
    workspace: &Path,
    args: Vec<String>,
    wrapper: &DeviceWrapper,
    key: &str,
    work: &Path,
) -> Result<(PathBuf, bool, ResidentInputs)> {
    compile_resident_in(workspace, args, wrapper, key, work, None)
}

pub(super) fn compile_resident_in(
    workspace: &Path,
    args: Vec<String>,
    wrapper: &DeviceWrapper,
    key: &str,
    work: &Path,
    cargo_home: Option<&Path>,
) -> Result<(PathBuf, bool, ResidentInputs)> {
    let waiting = || eprintln!("resident inputs {key} are held by another build. Waiting.");
    compile_resident_with(
        workspace,
        args,
        wrapper,
        key,
        work,
        cargo_home,
        waiting,
        |archive, private| fs::copy(archive, private),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_resident_with(
    workspace: &Path,
    mut args: Vec<String>,
    wrapper: &DeviceWrapper,
    key: &str,
    work: &Path,
    cargo_home: Option<&Path>,
    waiting: impl FnOnce(),
    export: impl FnOnce(&Path, &Path) -> std::io::Result<u64>,
) -> Result<(PathBuf, bool, ResidentInputs)> {
    let archive = archive_path(workspace, &args)?;
    let directory = archive_directory(workspace, &args)?;
    let mut inputs = ResidentInputs::hold(&directory, key, waiting)?;
    let _lock = store::lock(&directory.join("archive.lock"))
        .map_err(|error| format!("lock the resident archive: {error}"))?;
    // Cargo trusts an older source mtime, so intermediates left by a build whose inputs changed
    // under its key are discarded; verified ones stay unverified until this build is checked.
    match fs::remove_file(inputs.directory.join(VERIFIED_INPUTS)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            store::remove_if_present(&inputs.directory)
                .map_err(|error| format!("discard unverified resident inputs: {error}"))?
        }
        result => result.map_err(|error| format!("reopen resident inputs: {error}"))?,
    }
    args.insert(cargo_options_end(&args), "--message-format=json".into());
    let mut cargo = archive_command(&mut args, wrapper, key)?;
    cargo.env("CARGO_LOG", CARGO_CONFIG_LOG);
    if let Some(home) = cargo_home {
        cargo.env("CARGO_HOME", home);
    }
    let output = run_recipe_output(workspace, cargo, "cargo", &args)?;
    inputs.configuration = cargo_configuration(&String::from_utf8_lossy(&output.stderr))?;
    let output = String::from_utf8_lossy(&output.stdout);
    let fresh = archive_fresh(&archive, &output)
        .ok_or("Cargo did not report the selected resident archive; rebuild the iOS catalogue")?;
    // Cargo releases its target lock before returning the receipt.
    let private = work.join(archive.file_name().ok_or("resident archive lacks a name")?);
    export(&archive, &private).map_err(|error| format!("stage the resident archive: {error}"))?;
    Ok((private, fresh, inputs))
}

const VERIFIED_INPUTS: &str = "verified";
pub(super) const CARGO_CONFIG_LOG: &str = "cargo::util::context=debug,cargo::context=debug";

/// The intermediates keyed `key`, held from the removal of their mark until this build is
/// verified or dropped. The lock sits in the checkout's archive directory, so a build from
/// another cache (another `HOME`) under the same key waits instead of marking them.
pub(super) struct ResidentInputs {
    directory: PathBuf,
    /// The configuration files the compile's Cargo discovered.
    pub(super) configuration: Vec<PathBuf>,
    _lock: fs::File,
}

impl ResidentInputs {
    fn hold(directory: &Path, key: &str, waiting: impl FnOnce()) -> Result<Self> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join(format!("inputs-{key}.lock")))
            .map_err(|error| format!("lock resident inputs: {error}"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(fs::TryLockError::WouldBlock) => {
                waiting();
                lock.lock()
                    .map_err(|error| format!("lock resident inputs: {error}"))?;
            }
            Err(fs::TryLockError::Error(error)) => {
                return Err(format!("lock resident inputs: {error}").into())
            }
        }
        Ok(Self {
            directory: directory.join(format!("inputs-{key}")),
            configuration: Vec::new(),
            _lock: lock,
        })
    }

    #[cfg(test)]
    pub(super) fn marker(&self) -> PathBuf {
        self.directory.join(VERIFIED_INPUTS)
    }

    /// Lets a later build reuse these intermediates, once the inputs were read again.
    pub(super) fn verify(self) -> Result<()> {
        fs::write(self.directory.join(VERIFIED_INPUTS), b"")
            .map_err(|error| format!("verify resident inputs: {error}").into())
    }
}

/// Watches `.cargo` directories for rename, delete, or replacement of the directory itself
/// without triggering when unrelated sibling cache files (such as `.package-cache` or
/// `.global-cache-journal`) are created or removed inside the directory.
struct DirWatch {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fd: std::os::unix::io::RawFd,
    entries: Vec<WatchedDir>,
    symlinks: Vec<WatchedSymlink>,
}

struct WatchedSymlink {
    path: PathBuf,
    dev: u64,
    ino: u64,
    ctime: i64,
    ctime_nsec: i64,
    target: PathBuf,
}

struct WatchedDir {
    path: PathBuf,
    #[cfg(target_os = "macos")]
    fd: std::os::unix::io::RawFd,
    #[cfg(target_os = "linux")]
    wd: libc::c_int,
    dev: u64,
    ino: u64,
    changed: bool,
}

impl Default for DirWatch {
    fn default() -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            fd: -1,
            entries: Vec::new(),
            symlinks: Vec::new(),
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for DirWatch {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        for entry in &self.entries {
            unsafe {
                libc::close(entry.fd);
            }
        }
        if self.fd >= 0 {
            unsafe {
                libc::close(self.fd);
            }
        }
    }
}

impl DirWatch {
    /// Watches only a symlink's own identity and link target (never `fs::metadata` of its
    /// target directory), so sibling file churn in the target directory causes no false
    /// positives while replacing the symlink is caught.
    fn watch_symlink(&mut self, path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::MetadataExt;

        if self.symlinks.iter().any(|entry| entry.path == path) {
            return Ok(());
        }
        let link = fs::symlink_metadata(path)?;
        let target = fs::read_link(path)?;
        self.symlinks.push(WatchedSymlink {
            path: path.to_path_buf(),
            dev: link.dev(),
            ino: link.ino(),
            ctime: link.ctime(),
            ctime_nsec: link.ctime_nsec(),
            target,
        });
        Ok(())
    }

    fn watch(&mut self, path: &Path) -> std::io::Result<()> {
        use std::os::unix::fs::MetadataExt;

        if self.entries.iter().any(|entry| entry.path == path) {
            return Ok(());
        }
        let meta = fs::metadata(path)?;
        #[cfg(target_os = "macos")]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            if self.fd < 0 {
                let kq = unsafe { libc::kqueue() };
                if kq < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                let _ = unsafe { libc::fcntl(kq, libc::F_SETFD, libc::FD_CLOEXEC) };
                self.fd = kq;
            }
            let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in directory path")
            })?;
            let dir_fd = unsafe {
                libc::open(
                    c_path.as_ptr(),
                    libc::O_EVTONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
                )
            };
            if dir_fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let change = libc::kevent {
                ident: dir_fd as usize,
                filter: libc::EVFILT_VNODE,
                flags: libc::EV_ADD | libc::EV_CLEAR,
                fflags: libc::NOTE_DELETE | libc::NOTE_RENAME | libc::NOTE_REVOKE,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            let rc = unsafe {
                libc::kevent(
                    self.fd,
                    &change,
                    1,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null(),
                )
            };
            if rc < 0 {
                let err = std::io::Error::last_os_error();
                unsafe {
                    libc::close(dir_fd);
                }
                return Err(err);
            }
            self.entries.push(WatchedDir {
                path: path.to_path_buf(),
                fd: dir_fd,
                dev: meta.dev(),
                ino: meta.ino(),
                changed: false,
            });
            Ok(())
        }
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            if self.fd < 0 {
                let inotify = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
                if inotify < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                self.fd = inotify;
            }
            let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in directory path")
            })?;
            let wd = unsafe {
                libc::inotify_add_watch(
                    self.fd,
                    c_path.as_ptr(),
                    libc::IN_MOVE_SELF | libc::IN_DELETE_SELF,
                )
            };
            if wd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            self.entries.push(WatchedDir {
                path: path.to_path_buf(),
                wd,
                dev: meta.dev(),
                ino: meta.ino(),
                changed: false,
            });
            Ok(())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        {
            self.entries.push(WatchedDir {
                path: path.to_path_buf(),
                dev: meta.dev(),
                ino: meta.ino(),
                changed: false,
            });
            Ok(())
        }
    }

    fn first_changed(&mut self) -> std::io::Result<Option<PathBuf>> {
        use std::os::unix::fs::MetadataExt;

        #[cfg(target_os = "macos")]
        if self.fd >= 0 {
            let mut events = [unsafe { std::mem::zeroed::<libc::kevent>() }; 8];
            let timeout = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            loop {
                let count = unsafe {
                    libc::kevent(
                        self.fd,
                        std::ptr::null(),
                        0,
                        events.as_mut_ptr(),
                        events.len() as libc::c_int,
                        &timeout,
                    )
                };
                if count < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                if count == 0 {
                    break;
                }
                for event in &events[..count as usize] {
                    let fd = event.ident as std::os::unix::io::RawFd;
                    if let Some(entry) = self.entries.iter_mut().find(|entry| entry.fd == fd) {
                        entry.changed = true;
                    }
                }
            }
        }
        #[cfg(target_os = "linux")]
        if self.fd >= 0 {
            let mut buf = [0u8; 4096];
            loop {
                let n = unsafe {
                    libc::read(self.fd, buf.as_mut_ptr().cast::<libc::c_void>(), buf.len())
                };
                if n < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::WouldBlock {
                        break;
                    }
                    if err.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(err);
                }
                if n == 0 {
                    break;
                }
                let mut offset = 0usize;
                let header = std::mem::size_of::<libc::inotify_event>();
                while offset + header <= n as usize {
                    let event = unsafe {
                        std::ptr::read_unaligned(
                            buf.as_ptr().add(offset).cast::<libc::inotify_event>(),
                        )
                    };
                    if (event.mask & (libc::IN_MOVE_SELF | libc::IN_DELETE_SELF | libc::IN_IGNORED))
                        != 0
                    {
                        if let Some(entry) =
                            self.entries.iter_mut().find(|entry| entry.wd == event.wd)
                        {
                            entry.changed = true;
                        }
                    }
                    offset += header + event.len as usize;
                }
            }
        }
        for entry in &self.entries {
            if entry.changed {
                return Ok(Some(entry.path.clone()));
            }
            match fs::metadata(&entry.path) {
                Ok(meta) if meta.dev() == entry.dev && meta.ino() == entry.ino => {}
                _ => return Ok(Some(entry.path.clone())),
            }
        }
        for entry in &self.symlinks {
            match (
                fs::symlink_metadata(&entry.path),
                fs::read_link(&entry.path),
            ) {
                (Ok(link), Ok(target))
                    if link.file_type().is_symlink()
                        && link.dev() == entry.dev
                        && link.ino() == entry.ino
                        && link.ctime() == entry.ctime
                        && link.ctime_nsec() == entry.ctime_nsec
                        && target == entry.target => {}
                _ => return Ok(Some(entry.path.clone())),
            }
        }
        Ok(None)
    }
}

/// The files a resident key reads, by the identity and change times the archive catalogue
/// watches, so a write or `.cargo` directory swap after the key is seen even when it restores
/// the bytes and the mtime. Non-ancestor `CARGO_HOME` configuration bytes are captured so Cargo
/// runs against a private frozen `CARGO_HOME` copy preserving config-relative paths and shared
/// cache locks; when `CARGO_HOME` resolves to an ancestor `.cargo` directory of the workspace,
/// the child Cargo process is pinned to that watched canonical ancestor `.cargo` path and
/// every directory and symlink along the configuration resolution chain is watched.
#[derive(Default)]
pub(super) struct ReadFiles {
    snapshot: std::cell::RefCell<inputs::Snapshot>,
    dirs: std::cell::RefCell<DirWatch>,
    cargo_home: Option<PathBuf>,
    ancestor_cargo_home: Option<PathBuf>,
    cargo_home_configs: std::cell::RefCell<Vec<(String, Vec<u8>)>>,
}

fn ancestor_cargo_dir(workspace: &Path, cargo_home: &Path) -> Option<PathBuf> {
    let workspace = fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let target = fs::canonicalize(cargo_home).unwrap_or_else(|_| cargo_home.to_path_buf());
    workspace.ancestors().find_map(|ancestor| {
        let candidate = ancestor.join(".cargo");
        (fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone()) == target)
            .then_some(target.clone())
    })
}

impl ReadFiles {
    pub(super) fn with_cargo_home(workspace: &Path, cargo_home: Option<PathBuf>) -> Self {
        let ancestor_cargo_home = cargo_home
            .as_deref()
            .and_then(|home| ancestor_cargo_dir(workspace, home));
        Self {
            snapshot: Default::default(),
            dirs: Default::default(),
            cargo_home,
            ancestor_cargo_home,
            cargo_home_configs: Default::default(),
        }
    }

    pub(super) fn watch(&self, path: &Path) -> std::io::Result<()> {
        self.snapshot.borrow_mut().watch(path)
    }

    /// Watches every directory and symlink along `path` and every symlink resolution step up
    /// to the final target file so stable symlinks verify cleanly while replacing any
    /// directory or symlink in the resolution chain is refused.
    fn watch_config_chain(&self, path: &Path) -> std::io::Result<()> {
        const MAX_SYMLINKS: usize = 40;
        let mut current = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()?.join(path)
        };
        let mut hops = 0usize;
        'resolve: loop {
            let mut prefix = PathBuf::new();
            let components: Vec<_> = current.components().collect();
            for (index, component) in components.iter().enumerate() {
                match component {
                    std::path::Component::RootDir => {
                        prefix.push(component);
                        continue;
                    }
                    std::path::Component::CurDir => continue,
                    std::path::Component::ParentDir => {
                        prefix.pop();
                        continue;
                    }
                    std::path::Component::Prefix(_) | std::path::Component::Normal(_) => {
                        prefix.push(component);
                    }
                }
                let meta = fs::symlink_metadata(&prefix)?;
                if meta.file_type().is_symlink() {
                    hops += 1;
                    if hops > MAX_SYMLINKS {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            format!("too many symbolic links resolving {}", path.display()),
                        ));
                    }
                    self.dirs.borrow_mut().watch_symlink(&prefix)?;
                    let link_target = fs::read_link(&prefix)?;
                    let mut next = if link_target.is_absolute() {
                        link_target
                    } else {
                        prefix.parent().unwrap_or(Path::new("/")).join(link_target)
                    };
                    for tail in &components[index + 1..] {
                        next.push(tail);
                    }
                    current = next;
                    continue 'resolve;
                }
                if meta.file_type().is_dir() {
                    self.dirs.borrow_mut().watch(&prefix)?;
                } else {
                    self.watch(&prefix)?;
                }
            }
            return Ok(());
        }
    }

    pub(super) fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        let is_config = path
            .file_name()
            .is_some_and(|name| name == "config" || name == "config.toml");
        let is_release_config = path.ends_with(RELEASE_CONFIG);
        let in_cargo_home = is_config && self.cargo_home.as_deref() == path.parent();
        let freeze_config = in_cargo_home && self.ancestor_cargo_home.is_none();
        self.watch(path)?;
        let bytes = fs::read(path)?;
        if is_release_config
            || (is_config
                && !freeze_config
                && (in_cargo_home
                    || path.parent().and_then(Path::file_name)
                        == Some(std::ffi::OsStr::new(".cargo"))))
        {
            self.watch_config_chain(path)?;
        }
        if freeze_config {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                self.cargo_home_configs
                    .borrow_mut()
                    .push((name.to_owned(), bytes.clone()));
            }
        }
        Ok(bytes)
    }

    /// For an external `CARGO_HOME`, creates a private copy under `work` with read-only copies
    /// of the keyed config bytes, symlinks to `CARGO_HOME`'s parent entries so relative paths
    /// such as `directory = "vendor"` resolve identically, and symlinks to all non-config
    /// entries including `.package-cache`, `.package-cache-mutate`, and `.global-cache` so
    /// shared `registry`/`git` locks stay shared with other Cargo processes. When `CARGO_HOME`
    /// resolves to an ancestor `.cargo` directory of the workspace, returns that watched
    /// canonical ancestor `.cargo` path so Cargo runs directly against it (ignoring any
    /// symlink alias in `CARGO_HOME`) without copying or double-loading config files.
    pub(super) fn freeze_cargo_home(&self, work: &Path) -> Result<Option<PathBuf>> {
        let Some(source) = &self.cargo_home else {
            return Ok(None);
        };
        if let Some(ancestor) = &self.ancestor_cargo_home {
            return Ok(Some(ancestor.clone()));
        }
        let root = work.join("cargo-home-root");
        fs::create_dir_all(&root)
            .map_err(|error| format!("create frozen CARGO_HOME root: {error}"))?;
        if let Some(parent) = source.parent() {
            if let Ok(entries) = fs::read_dir(parent) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    if name == ".exact-cargo-home" || entry.path() == work {
                        continue;
                    }
                    let link = root.join(&name);
                    if link.symlink_metadata().is_err() {
                        let _ = std::os::unix::fs::symlink(entry.path(), &link);
                    }
                }
            }
        }
        let frozen = root.join(".exact-cargo-home");
        fs::create_dir_all(&frozen)
            .map_err(|error| format!("create frozen CARGO_HOME: {error}"))?;
        if let Ok(entries) = fs::read_dir(source) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if matches!(name.to_str(), Some("config" | "config.toml")) {
                    continue;
                }
                let link = frozen.join(&name);
                if link.symlink_metadata().is_err() {
                    let _ = std::os::unix::fs::symlink(entry.path(), &link);
                }
            }
        }
        // Keep cache lock files shared with live `CARGO_HOME` even before they are created.
        if source.is_dir() {
            for lock in [".package-cache", ".package-cache-mutate", ".global-cache"] {
                let link = frozen.join(lock);
                if link.symlink_metadata().is_err() {
                    let _ = std::os::unix::fs::symlink(source.join(lock), &link);
                }
            }
        }
        let configs = self.cargo_home_configs.borrow().clone();
        for (name, bytes) in configs {
            let file = frozen.join(&name);
            fs::write(&file, &bytes)
                .map_err(|error| format!("write frozen CARGO_HOME config: {error}"))?;
            fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o444))
                .map_err(|error| format!("protect frozen CARGO_HOME config: {error}"))?;
            self.watch(&file)
                .map_err(|error| format!("watch frozen CARGO_HOME config: {error}"))?;
        }
        Ok(Some(frozen))
    }

    pub(super) fn unchanged(&self) -> Result<()> {
        if let Some(dir) = self
            .dirs
            .borrow_mut()
            .first_changed()
            .map_err(|error| format!("check watched Cargo directory: {error}"))?
        {
            return Err(format!(
                "development host input {} changed during rebuild; retry open ios",
                dir.display()
            )
            .into());
        }
        match self.snapshot.borrow().first_changed()? {
            Some(file) => Err(format!(
                "development host input {} changed during rebuild; retry open ios",
                file.display()
            )
            .into()),
            None => Ok(()),
        }
    }

    /// Each configuration file Cargo loaded was one the key read, present. A file created
    /// after the key and removed before the check looks absent to both, but Cargo names it.
    pub(super) fn configured(&self, loaded: &[PathBuf]) -> Result<()> {
        let normal = |path: &Path| match (path.parent().map(fs::canonicalize), path.file_name()) {
            (Some(Ok(directory)), Some(name)) => directory.join(name),
            _ => path.to_path_buf(),
        };
        let snapshot = self.snapshot.borrow();
        let keyed: std::collections::BTreeSet<_> = snapshot.present().map(normal).collect();
        match loaded.iter().find(|file| !keyed.contains(&normal(file))) {
            Some(file) => Err(format!(
                "Cargo read configuration {} the resident key did not; retry open ios",
                file.display()
            )
            .into()),
            None => Ok(()),
        }
    }
}

/// Cargo for a device recipe, with the wrapper snapshot published in `snapshots`. Cargo's
/// fingerprint does not see the wrapper's bytes, so the snapshot's digest keys the intermediates.
pub(crate) fn device_cargo(
    workspace: &Path,
    snapshots: &Path,
    args: &mut Vec<String>,
) -> Result<Command> {
    let bytes = DeviceWrapper::read(workspace)?;
    let wrapper = DeviceWrapper::publish(workspace, &workspace.join(snapshots), &bytes)?;
    archive_command(args, &wrapper, &wrapper.digest)
}

/// What `input-check` reads: the acceptance examples and both catalogues, optimized for the
/// host with the device recipe.
const HOST_RECIPES: [&str; 3] = [
    "build -p exact-apple-tool --release --examples",
    "rustc -p exact-apple-session --release --lib --crate-type staticlib",
    "rustc -p exact-apple-development --release --lib --crate-type staticlib",
];

pub(super) fn host_commands(workspace: &Path, target: &str) -> Result<Vec<(Command, Vec<String>)>> {
    let snapshots = Path::new(target).join("device-link-inputs");
    let configs = ["--target-dir", target, "--config", RELEASE_CONFIG];
    HOST_RECIPES
        .iter()
        .map(|recipe| {
            let mut args: Vec<_> = recipe.split(' ').chain(configs).map(String::from).collect();
            Ok((device_cargo(workspace, &snapshots, &mut args)?, args))
        })
        .collect()
}

pub(super) fn host_recipes() -> Result<Vec<(Command, Vec<String>)>> {
    let metadata = strings(&["metadata", "--format-version=1", "--no-deps"]);
    let metadata: serde_json::Value =
        serde_json::from_str(&run("cargo", &metadata)?).map_err(|e| e.to_string())?;
    let target = metadata["target_directory"].as_str();
    let target = target.ok_or("Cargo named no target directory")?;
    host_commands(&root(), target)
}

pub fn prepare_host() -> Result<HostInputs> {
    let mut outputs = Vec::new();
    for (cargo, mut args) in host_recipes()? {
        args.insert(cargo_options_end(&args), "--message-format=json".into());
        outputs.push(run_recipe_command(&root(), cargo, "cargo", &args)?);
    }
    host_artifacts(&outputs)
}

/// The examples recipe's `input-check` executable and each staticlib recipe's archive.
pub(super) fn host_artifacts(outputs: &[String]) -> Result<HostInputs> {
    let [examples, session, development] = outputs else {
        return Err("expected Cargo records of the three host recipes".into());
    };
    let check = cargo_messages(examples)
        .filter(|row| {
            row["reason"] == "compiler-artifact" && row["target"]["name"] == "input-check"
        })
        .find_map(|row| row["executable"].as_str().map(PathBuf::from));
    let archive = |messages, library| {
        core_product::artifact_archive(messages, library).ok_or(format!(
            "Cargo reported no {library} archive; run prebuild host"
        ))
    };
    Ok(HostInputs {
        check: check.ok_or("Cargo reported no input-check example; run prebuild host")?,
        session: archive(session, "exact_apple_session")?,
        development: archive(development, "exact_apple_development")?,
    })
}

pub(super) fn archive_command(
    args: &mut Vec<String>,
    wrapper: &DeviceWrapper,
    key: &str,
) -> Result<Command> {
    let directory = flag(args, "--target-dir").ok_or("archive recipe lacks its directory")?;
    // Cargo can reuse a source with a restored timestamp, or ignore a wrapper's contents.
    let build_directory = format!("{directory}/inputs-{key}");
    force_build_directory(args, &build_directory);
    // Cargo tracks the SDK and include paths read by native dependencies.
    // Enter the same SDK environment as a caller launched by xcrun, while
    // keeping Cargo selected by PATH and the workspace toolchain.
    let mut cargo = if cfg!(target_os = "macos")
        && flag(args, "--target").is_some_and(|target| target.ends_with("-apple-darwin"))
    {
        let mut command = tool_command("xcrun");
        command.args(["/usr/bin/env", "cargo"]);
        command
    } else {
        tool_command("cargo")
    };
    wrapper.configure(&mut cargo, args)?;
    Ok(cargo)
}

pub(super) struct DeviceWrapper {
    pub(super) path: PathBuf,
    pub(super) digest: String,
}

impl DeviceWrapper {
    pub(super) fn read(workspace: &Path) -> Result<Vec<u8>> {
        fs::read(workspace.join(REMAP_WRAPPER)).map_err(|error| {
            format!("read {REMAP_WRAPPER}: {error}; restore the device recipe").into()
        })
    }

    pub(super) fn publish(workspace: &Path, directory: &Path, bytes: &[u8]) -> Result<Self> {
        let root = workspace
            .to_str()
            .ok_or("device checkout path is not UTF-8")?;
        let body = bytes
            .strip_prefix(b"#!/bin/sh\n")
            .ok_or("device wrapper must start with #!/bin/sh")?;
        let prelude = format!(
            "#!/bin/sh\nEXACT_REMAP_ROOT='{}'\n",
            root.replace('\'', "'\\''")
        );
        let bytes = [prelude.as_bytes(), body].concat();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let path = publish_wrapper(directory, &digest, &bytes).map_err(|error| {
            format!("snapshot {REMAP_WRAPPER}: {error}; check the private target directory")
        })?;
        Ok(Self { path, digest })
    }

    fn configure(&self, cargo: &mut Command, args: &mut Vec<String>) -> Result<()> {
        let path = self
            .path
            .to_str()
            .ok_or("device wrapper path is not UTF-8")?;
        let config = format!("build.rustc-wrapper={}", toml::Value::String(path.into()));
        let position = cargo_options_end(args);
        args.splice(position..position, strings(&["--config", &config]));
        cargo
            .env("RUSTC_WRAPPER", &self.path)
            .env("RUSTC_WORKSPACE_WRAPPER", "");
        Ok(())
    }
}

fn publish_wrapper(directory: &Path, digest: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(directory)?;
    let _lock = store::lock(&directory.join("remap-rustc.lock"))?;
    let snapshot = directory.join(format!("remap-rustc-{digest}"));
    if !snapshot.try_exists()? {
        let pending = directory.join(".remap-rustc.pending");
        store::remove_if_present(&pending)?;
        fs::create_dir(&pending)?;
        let _cleanup = prebuilt::Building(pending.clone());
        let file = pending.join("remap-rustc");
        fs::write(&file, bytes)?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o555))?;
        fs::hard_link(file, &snapshot)?;
    }
    let metadata = fs::symlink_metadata(&snapshot)?;
    if !metadata.is_file()
        || metadata.permissions().mode() & 0o777 != 0o555
        || fs::read(&snapshot)? != bytes
    {
        return Err(std::io::Error::other(format!(
            "invalid cached wrapper {}; remove it and rebuild",
            snapshot.display()
        )));
    }
    Ok(snapshot)
}

fn archive_fresh(archive: &Path, output: &str) -> Option<bool> {
    cargo_messages(output)
        .find(|message| {
            message["reason"] == "compiler-artifact"
                && message["filenames"].as_array().is_some_and(|names| {
                    names
                        .iter()
                        .any(|name| name.as_str().map(Path::new) == Some(archive))
                })
        })
        .and_then(|message| message["fresh"].as_bool())
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].as_str())
}

fn recipe_configs(args: &[String]) -> impl Iterator<Item = &str> {
    args[..cargo_options_end(args)]
        .iter()
        .enumerate()
        .filter_map(|(index, arg)| {
            if arg == "--config" {
                args.get(index + 1).map(String::as_str)
            } else {
                arg.strip_prefix("--config=")
            }
        })
}

fn package(args: &[String]) -> Result<&str> {
    flag(args, "-p").ok_or_else(|| "archive recipe lacks its package".into())
}

fn recipe_target(args: &[String]) -> Result<&str> {
    flag(args, "--target").ok_or_else(|| "archive recipe lacks its target".into())
}

fn archive_path(workspace: &Path, args: &[String]) -> Result<PathBuf> {
    let package = package(args)?.replace('-', "_");
    let target = recipe_target(args)?;
    Ok(archive_directory(workspace, args)?
        .join(target)
        .join("release")
        .join(format!("lib{package}.a")))
}

fn archive_directory(workspace: &Path, args: &[String]) -> Result<PathBuf> {
    Ok(workspace.join(flag(args, "--target-dir").ok_or("archive recipe lacks its directory")?))
}

#[cfg(test)]
#[path = "catalogue_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "catalogue_publication_tests.rs"]
mod publication_tests;
