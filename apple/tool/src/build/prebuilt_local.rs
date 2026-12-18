use crate::tool_command;
use exact_session_host::lease::process_identity;
use std::time::Duration;

const CHECKSUM: &str = "executable.sha256";

impl Recipe {
    fn ordinary_swift_selection(&self) -> String {
        let mut flags: Vec<_> = self
            .ordinary_swift_flags()
            .chain(strings(SWIFT_OBSERVATION))
            .chain(strings(SWIFT_FRAMEWORKS))
            .collect();
        if !self.kind.draws() {
            flags.extend(strings(&[
                "-framework",
                "AVFoundation",
                "-framework",
                "CoreMedia",
            ]));
        }
        flags.extend(strings(&["-framework", "CoreText"]));
        swift_flag_selection(&flags)
    }
}

fn cache() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").ok_or("HOME is absent; supply the machine cache directory")?,
    )
    .join(".cache/exact3/ios-development"))
}

const HOST_BUILD_MARKER: &str = "building-v1";
const BUILDER_HOLDER: &str = "holder.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct BuilderIdentity {
    pid: u32,
    process: String,
}

impl BuilderIdentity {
    fn still_running(&self) -> Result<bool> {
        // An unreaped process still has a start time but can no longer own a lock.
        let output = tool_command("ps")
            .args(["-p", &self.pid.to_string(), "-o", "stat=", "-o", "lstart="])
            .output()
            .map_err(|e| format!("cannot inspect the host builder: {e}; restore ps"))?;
        if output.status.code() == Some(1) {
            return Ok(false);
        }
        let unreadable = "cannot inspect the host builder; check ps";
        if !output.status.success() {
            return Err(unreadable.into());
        }
        let record = std::str::from_utf8(&output.stdout).map_err(|_| unreadable)?;
        let (state, start) = record
            .trim()
            .split_once(char::is_whitespace)
            .ok_or(unreadable)?;
        Ok(!state.starts_with('Z') && start.trim() == self.process)
    }

    fn work_path(&self, tree: &Path, key: &str) -> PathBuf {
        let start = digest(self.process.as_bytes());
        tree.join(format!("target/skelios/host-{key}-{}-{start}", self.pid))
    }
}

struct HostBuild {
    pending: PathBuf,
    owner: BuilderIdentity,
    _lock: BuilderLock,
}

impl Drop for HostBuild {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.pending);
    }
}

struct BuilderLock(fs::File);

impl Drop for BuilderLock {
    fn drop(&mut self) {
        // A child can still hold an inherited descriptor until it has exec'd.
        let _ = self.0.unlock();
    }
}

impl HostBuild {
    fn publish(self, host: &Path) -> Result<()> {
        let pending = &self.pending;
        fs::remove_file(pending.join(BUILDER_HOLDER))
            .and_then(|()| fs::rename(pending, host))
            .map_err(|e| {
                format!(
                    "publish prebuilt host {}: {e}; check the host cache and retry",
                    host.display()
                )
                .into()
            })
    }
}

fn claim_host_build(host: &Path, key: &str) -> Result<Option<HostBuild>> {
    claim_host_build_with(
        host,
        key,
        open_builder_lock,
        HOST_BUILD_WAIT,
        builder_wait_notice,
    )
}

const HOST_BUILD_WAIT: Duration = Duration::from_secs(30 * 60);

fn builder_wait_notice(key: &str) {
    eprintln!("prebuilt host {key} is being built by another process. Waiting.");
}

fn open_builder_lock(path: &Path) -> std::io::Result<fs::File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

fn claim_host_build_with(
    host: &Path,
    key: &str,
    open_lock: impl FnOnce(&Path) -> std::io::Result<fs::File>,
    wait: Duration,
    notice: impl FnOnce(&str),
) -> Result<Option<HostBuild>> {
    let pending = host.with_extension(HOST_BUILD_MARKER);
    let unavailable = |e| {
        format!(
            "prebuilt host {key} rebuild unavailable: {e}; check the host cache directory and retry"
        )
    };
    let lock_path = host.with_extension("lock");
    let waiting = || {
        format!(
            "prebuilt host {key} rebuild unavailable; wait for its builder (lock: {})",
            lock_path.display()
        )
    };
    let lock = open_lock(&lock_path).map_err(unavailable)?;
    let deadline = Instant::now() + wait;
    let mut notice = Some(notice);
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::Error(e)) => return Err(unavailable(e).into()),
            Err(fs::TryLockError::WouldBlock) => {}
        }
        if let Some(notice) = notice.take() {
            notice(key);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(waiting().into());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
    let lock = BuilderLock(lock);
    if host.exists() {
        return Ok(None);
    }
    let holder = pending.join(BUILDER_HOLDER);
    match fs::read(&holder) {
        Ok(record) => {
            let owner: BuilderIdentity = serde_json::from_slice(&record).map_err(|e| {
                format!("prebuilt host {key} has an unreadable builder identity: {e}; check its .{HOST_BUILD_MARKER} entry")
            })?;
            if owner.still_running()? {
                return Err(waiting().into());
            }
        }
        // A builder can exit before publishing its holder record.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(unavailable(e).into()),
    }
    let pid = std::process::id();
    let process = process_identity(pid)?.ok_or("cannot identify the host builder; check ps")?;
    let owner = BuilderIdentity { pid, process };
    let record = serde_json::to_vec(&owner).map_err(|e| e.to_string())?;
    match fs::remove_dir_all(&pending) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(unavailable(e).into()),
    }
    fs::create_dir(&pending).map_err(unavailable)?;
    let temporary = pending.join("holder.tmp");
    let build = HostBuild {
        pending,
        owner,
        _lock: lock,
    };
    fs::write(&temporary, record)
        .and_then(|()| fs::rename(temporary, holder))
        .map_err(unavailable)?;
    Ok(Some(build))
}

fn workspace(work: &Path) -> Result<()> {
    let parent = work
        .parent()
        .ok_or("host workspace needs a parent directory")?;
    fs::create_dir_all(parent)
        .and_then(|()| fs::create_dir(work))
        .map_err(|e| format!("cannot create host workspace {}: {e}; repair its parent directory or remove an abandoned workspace", work.display()).into())
}

pub(super) fn prepare_for(
    kind: ResidentKind,
    mut stage: impl FnMut(&str) -> Result<()>,
) -> Result<Prepared> {
    let workspace_root = root();
    let recipe = Recipe::new(kind);
    let env: BTreeMap<_, _> = std::env::vars_os().collect();
    let read =
        catalogue::ReadFiles::with_cargo_home(&workspace_root, cargo_home(&workspace_root, &env));
    let wrapper_source = workspace_root.join(catalogue::REMAP_WRAPPER);
    read.watch(&wrapper_source).map_err(|e| e.to_string())?;
    let wrapper_bytes = catalogue::DeviceWrapper::read(&workspace_root)?;
    let Identity { key, sdk } = recipe.key(|file| {
        if file == wrapper_source {
            Ok(wrapper_bytes.clone())
        } else {
            read.read(file)
        }
    })?;
    let selection = recipe.selection(sdk, recipe.ordinary_swift_selection());
    let cache = cache()?;
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let host = cache.join(&key);
    let building = if host.exists() {
        None
    } else {
        if kind == ResidentKind::Core && super::catalogue::declared("cache:apple-resident") {
            return Err(Failure::environment(format!(
                "resident simulator host {key} was not published; rerun the resident_host publisher"
            )));
        }
        claim_host_build(&host, &key)?
    };
    let Some(building) = building else {
        let validate_started = Instant::now();
        validate(&host, &key)?;
        let elapsed = validate_started.elapsed().as_millis() as u64;
        let steps = [
            step(
                ARCHIVE,
                BuildStatus::Reused,
                format!("restored from catalogue cache {key}"),
                Some(0),
            ),
            step(
                LINK,
                BuildStatus::Reused,
                format!("restored from catalogue cache {key}"),
                Some(elapsed),
            ),
        ];
        return Ok(Prepared {
            host,
            key,
            selection,
            steps,
        });
    };
    let pending = &building.pending;
    let work = building.owner.work_path(&workspace_root, &key);
    workspace(&work)?;
    let _work = Building(work.clone());
    stage("compile")?;
    let directory = format!("target/skelios/{}", recipe.archive());
    let wrapper = catalogue::DeviceWrapper::publish(
        &workspace_root,
        &workspace_root.join(&directory),
        &wrapper_bytes,
    )?;
    let mut rust_args = rust_archive_in(
        catalogue::target(true),
        &directory,
        "exact-apple-development",
    );
    rust_args.extend(strings(&[
        "--config",
        &format!("build.rustflags={}", recipe.rust_flags(true, true)),
    ]));
    if kind == ResidentKind::Calls {
        rust_args.extend(strings(&["--features", "app-calls"]));
    }
    let archive_started = Instant::now();
    let frozen_home = read.freeze_cargo_home(&work)?;
    let (archive, fresh, inputs) = catalogue::compile_resident_in(
        &workspace_root,
        rust_args,
        &wrapper,
        &key,
        &work,
        frozen_home.as_deref(),
    )?;
    let archive_step = if fresh {
        step(
            ARCHIVE,
            BuildStatus::Reused,
            "Cargo reported the selected archive fresh",
            Some(archive_started.elapsed().as_millis() as u64),
        )
    } else {
        step(
            ARCHIVE,
            BuildStatus::Rebuilt,
            "Cargo reported the selected archive out of date or absent",
            Some(archive_started.elapsed().as_millis() as u64),
        )
    };
    let link_started = Instant::now();
    let mut swift = String::new();
    let product = app_product_at(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        ("host", &root().join("apple/development/app.contract")),
        false,
        false,
        Some(("host", &work, kind)),
        BuildAction::RecordSwift {
            selection: &mut swift,
            archive: Some(&archive),
        },
        None,
    )?;
    if selection["swift flag selection"] != swift {
        return Err(format!(
            "resident Swift arguments differ from its build record: compiled {swift:?}, recorded {:?}",
            selection["swift flag selection"]
        )
        .into());
    }
    let link = step(
        LINK,
        BuildStatus::Rebuilt,
        format!("no prebuilt host at catalogue key {key}"),
        Some(link_started.elapsed().as_millis() as u64),
    );
    for file in ["hello.plan", "hello.sites", "hello.selections"] {
        fs::remove_file(product.bundle.join(file)).map_err(|e| e.to_string())?;
    }
    resident::copy(&product.bundle, &pending.join("Hello.app"))?;
    fs::copy(work.join("link.map"), pending.join("link.map")).map_err(|e| e.to_string())?;
    fs::write(
        pending.join(CHECKSUM),
        digest(&fs::read(&product.executable).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    commit_inputs(inputs, &key, &read, || {
        Ok(recipe.key(|file| fs::read(file))?.key)
    })?;
    building.publish(&host)?;

    Ok(Prepared {
        host,
        key,
        selection,
        steps: [archive_step, link],
    })
}

/// A source edit during construction can neither publish an executable under an earlier key
/// nor leave intermediates that a retry under that key would reuse, even an edit undone
/// before this check.
fn commit_inputs(
    inputs: catalogue::ResidentInputs,
    key: &str,
    read: &catalogue::ReadFiles,
    current: impl FnOnce() -> Result<String>,
) -> Result<()> {
    read.unchanged()?;
    read.configured(&inputs.configuration)?;
    if current()? != key {
        return Err("development host inputs changed during rebuild; retry open ios".into());
    }
    inputs.verify()
}

fn validate(host: &Path, key: &str) -> Result<()> {
    let expected = fs::read_to_string(host.join(CHECKSUM))
        .map_err(|e| format!("prebuilt host {key}: {e}; remove this cache entry and rebuild"))?;
    let actual = digest(&fs::read(host.join("Hello.app/Hello")).map_err(|e| e.to_string())?);
    if expected != actual {
        return Err(
            format!("prebuilt host {key} is corrupt; remove this cache entry and rebuild").into(),
        );
    }
    Ok(())
}
