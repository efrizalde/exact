//! LLP 1207 D7. Format 2 NativeDirectory retains every acknowledged strict commit
//! across SIGKILL on iOS Simulator, and the native cut suite run inside the
//! simulator refuses its omitted-flush seed.
#![cfg(unix)]

const SIGKILL_CUTS: usize = 20;
const STRICT_INTERVAL: u32 = 4;

// On alternate cuts, wait for a second strict reply so recovery must
// also retain the relaxed writes covered by that barrier.
fn min_strict_acks(attempt: usize) -> usize {
    1 + attempt % 2
}

type Rows = Vec<(Vec<u8>, Vec<u8>)>;

fn pair(seq: u32) -> Rows {
    let mut first = seq.to_be_bytes().to_vec();
    first.push(1);
    let mut second = first.clone();
    second[4] = 2;
    let value = seq.to_le_bytes().repeat(if seq == 1 { 2_048 } else { 160 });
    vec![(first, value.clone()), (second, value)]
}

fn verify_prefix(rows: &Rows, strict: u32) -> Result<usize, &'static str> {
    let (pairs, remainder) = rows.as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("a batch recovered only one row");
    }
    if pairs.len() < strict as usize {
        return Err("an acknowledged strict batch is missing");
    }
    for (i, chunk) in pairs.iter().enumerate() {
        if chunk.as_slice() != pair(i as u32 + 1).as_slice() {
            return Err("recovery does not contain a whole ordered prefix");
        }
    }
    Ok(pairs.len())
}

fn parse_strict_line(line: &str) -> Option<u32> {
    let complete = line.strip_suffix('\n')?;
    let digits = complete
        .strip_suffix('\r')
        .unwrap_or(complete)
        .strip_prefix("STRICT ")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

#[derive(Default)]
struct WriterReceipts {
    strict: u32,
    maintenance: bool,
}

impl WriterReceipts {
    fn strict_acks(&self) -> usize {
        self.strict.div_ceil(STRICT_INTERVAL) as usize
    }

    fn observe(&mut self, line: &str) -> Result<(), &'static str> {
        // A kill may leave one unfinished line at EOF. Libtest prints its
        // header before the writer starts with STRICT 1.
        if !line.ends_with('\n') || (self.strict == 0 && !line.starts_with("STRICT")) {
            return Ok(());
        }
        if matches!(line, "MAINTENANCE\n" | "MAINTENANCE\r\n") {
            self.maintenance = true;
            return Ok(());
        }
        let seq = parse_strict_line(line).ok_or("malformed writer receipt")?;
        let expected = if self.strict == 0 {
            1
        } else {
            self.strict
                .checked_add(STRICT_INTERVAL)
                .ok_or("sequence overflow")?
        };
        if seq != expected {
            return Err("missing or out-of-order strict acknowledgement");
        }
        self.strict = seq;
        Ok(())
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim"))]
#[path = "ios_sim_durability/device.rs"]
mod ios_sim_device;

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
#[path = "ios_sim_durability/parsers.rs"]
mod parsers;

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
mod host_runner {
    pub(super) use super::parsers::*;
    use std::{
        collections::BTreeSet,
        fs,
        io::{self, Read, Seek},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        time::{Duration, Instant, SystemTime},
    };

    const SIMULATOR_PIN_JSON: &str = include_str!("../../../apple/tool/simulator-pin.json");
    const SIMCTL_LIMIT: Duration = Duration::from_secs(60);
    const BOOT_LIMIT: Duration = Duration::from_secs(240);
    const SPAWN_LIMIT: Duration = Duration::from_secs(120);

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("canonical repo root")
    }

    fn load_simulator_pin() -> SimulatorPin {
        let parsed: serde_json::Value =
            parse_json_unique_keys(SIMULATOR_PIN_JSON).expect("valid simulator-pin.json");
        SimulatorPin {
            runtime: parsed["runtime"]
                .as_str()
                .expect("simulator-pin runtime")
                .to_owned(),
            device_type: parsed["device_type"]
                .as_str()
                .expect("simulator-pin device_type")
                .to_owned(),
        }
    }

    fn open_unlinked_capture(label: &str, stream: &str) -> Result<fs::File, String> {
        tempfile::tempfile().map_err(|e| format!("create capture file for {label} ({stream}): {e}"))
    }

    fn read_capture(file: &mut fs::File, label: &str, stream: &str) -> Result<String, String> {
        let mut bytes = Vec::new();
        file.rewind()
            .and_then(|_| file.read_to_end(&mut bytes))
            .map_err(|e| format!("read capture for {label} ({stream}): {e}"))?;
        String::from_utf8(bytes).map_err(|e| format!("non-UTF-8 {stream} from {label}: {e}"))
    }

    enum BoundedCommandError {
        NotFound(String),
        Failed(String),
    }

    impl BoundedCommandError {
        fn into_message(self) -> String {
            match self {
                Self::NotFound(msg) | Self::Failed(msg) => msg,
            }
        }
    }

    fn run_command_bounded_typed(
        mut command: Command,
        label: &str,
        limit: Duration,
    ) -> Result<CommandOutput, BoundedCommandError> {
        let mut stdout_file =
            open_unlinked_capture(label, "stdout").map_err(BoundedCommandError::Failed)?;
        let mut stderr_file =
            open_unlinked_capture(label, "stderr").map_err(BoundedCommandError::Failed)?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(stdout_file.try_clone().map_err(|e| {
                BoundedCommandError::Failed(format!("clone stdout capture for {label}: {e}"))
            })?)
            .stderr(stderr_file.try_clone().map_err(|e| {
                BoundedCommandError::Failed(format!("clone stderr capture for {label}: {e}"))
            })?)
            .spawn()
            .map_err(|e| {
                let msg = format!("spawn {label}: {e}");
                if e.kind() == io::ErrorKind::NotFound {
                    BoundedCommandError::NotFound(msg)
                } else {
                    BoundedCommandError::Failed(msg)
                }
            })?;

        let deadline = Instant::now() + limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                result => {
                    let killed = child.kill();
                    child.wait().map_err(|e| {
                        BoundedCommandError::Failed(format!("reap {label} after stop: {e}"))
                    })?;
                    if let Err(err) = result {
                        return Err(BoundedCommandError::Failed(format!("wait {label}: {err}")));
                    }
                    if let Err(err) = killed {
                        if err.kind() != io::ErrorKind::InvalidInput {
                            return Err(BoundedCommandError::Failed(format!(
                                "kill stalled {label}: {err}"
                            )));
                        }
                    }
                    return Err(BoundedCommandError::Failed(format!(
                        "{label} exceeded its {limit:?} deadline"
                    )));
                }
            }
        };
        let stdout =
            read_capture(&mut stdout_file, label, "stdout").map_err(BoundedCommandError::Failed)?;
        let stderr =
            read_capture(&mut stderr_file, label, "stderr").map_err(BoundedCommandError::Failed)?;
        Ok(CommandOutput {
            code: status.code(),
            success: status.success(),
            stdout,
            stderr,
        })
    }

    pub(super) fn run_command_bounded(
        command: Command,
        label: &str,
        limit: Duration,
    ) -> Result<CommandOutput, String> {
        run_command_bounded_typed(command, label, limit).map_err(BoundedCommandError::into_message)
    }

    fn simctl(args: &[&str], limit: Duration) -> Result<CommandOutput, String> {
        let mut cmd = Command::new("xcrun");
        cmd.arg("simctl").args(args);
        run_command_bounded(cmd, &format!("simctl {}", args.join(" ")), limit)
    }

    fn parse_borrowed_simulator_env() -> Result<Option<String>, String> {
        parse_borrowed_simulator_value(std::env::var("EXACT_TEST_BOOTED_SIMULATOR"))
    }

    fn verify_device_deleted_with(
        udid: &str,
        run_simctl: &mut impl FnMut(&[&str], Duration) -> Result<CommandOutput, String>,
    ) -> Result<(), String> {
        let post = run_simctl(&["list", "devices", "-j"], SIMCTL_LIMIT)?;
        if !post.success || is_guard_refusal(&post) {
            return Err(format!(
                "post-delete inventory check failed (exit {:?}): {}",
                post.code,
                post.stderr.trim()
            ));
        }
        match device_exists_in_inventory(&post.stdout, udid) {
            Ok(false) => Ok(()),
            Ok(true) => Err(format!(
                "simulator {udid} remained in inventory after delete"
            )),
            Err(e) => Err(format!("post-delete inventory check failed: {e}")),
        }
    }

    pub(super) fn cleanup_unverified_created_device_with(
        pin: &SimulatorPin,
        candidate_udid: Option<&str>,
        name: &str,
        preexisting_udids: &BTreeSet<String>,
        err: String,
        run_simctl: &mut impl FnMut(&[&str], Duration) -> Result<CommandOutput, String>,
    ) -> String {
        let mut notes = Vec::new();
        let mut deleted = false;
        let mut verified_udid: Option<String> = None;
        let mut found_by_name = false;
        match run_simctl(&["list", "devices", "-j"], SIMCTL_LIMIT) {
            Ok(retry) if retry.success && !is_guard_refusal(&retry) => {
                let target = if let Some(udid) = candidate_udid {
                    if preexisting_udids.contains(&udid.to_ascii_lowercase()) {
                        notes.push(format!(
                            "candidate simulator {udid} pre-existed before simctl create; refusing to delete it"
                        ));
                        None
                    } else {
                        match verify_created_device(pin, &retry.stdout, udid, name) {
                            Ok(()) => {
                                verified_udid = Some(udid.to_owned());
                                Some(udid.to_owned())
                            }
                            Err(verify_err) => {
                                if !err.contains(&verify_err) {
                                    notes.push(format!(
                                        "cleanup ownership check failed: {verify_err}"
                                    ));
                                }
                                match find_unique_created_device_by_name(pin, &retry.stdout, name) {
                                    Ok(Some(by_name))
                                        if preexisting_udids
                                            .contains(&by_name.to_ascii_lowercase()) =>
                                    {
                                        notes.push(format!(
                                            "simulator {by_name} matching name {name:?} pre-existed before simctl create; refusing to delete it"
                                        ));
                                        None
                                    }
                                    Ok(Some(by_name)) => {
                                        verified_udid = Some(by_name.clone());
                                        found_by_name = true;
                                        Some(by_name)
                                    }
                                    Ok(None) => None,
                                    Err(find_err) => {
                                        if !err.contains(&find_err)
                                            && !notes.iter().any(|note| note.contains(&find_err))
                                        {
                                            notes.push(format!(
                                                "cleanup name fallback check failed: {find_err}"
                                            ));
                                        }
                                        None
                                    }
                                }
                            }
                        }
                    }
                } else {
                    match find_unique_created_device_by_name(pin, &retry.stdout, name) {
                        Ok(Some(udid))
                            if preexisting_udids.contains(&udid.to_ascii_lowercase()) =>
                        {
                            notes.push(format!(
                                "simulator {udid} matching name {name:?} pre-existed before simctl create; refusing to delete it"
                            ));
                            None
                        }
                        Ok(Some(udid)) => {
                            verified_udid = Some(udid.clone());
                            found_by_name = true;
                            Some(udid)
                        }
                        Ok(None) => {
                            notes.push(format!(
                                "cleanup lookup found no simulator uniquely matching name {name:?}"
                            ));
                            None
                        }
                        Err(find_err) => {
                            if !err.contains(&find_err)
                                && !notes.iter().any(|note| note.contains(&find_err))
                            {
                                notes.push(format!("cleanup ownership check failed: {find_err}"));
                            }
                            None
                        }
                    }
                };
                if let Some(target_udid) = target {
                    match run_simctl(&["shutdown", &target_udid], SIMCTL_LIMIT) {
                        Ok(out) if simctl_shutdown_ok(&out) => {}
                        Ok(out) => notes.push(format!(
                            "cleanup shutdown failed (exit {:?}): {}",
                            out.code,
                            out.stderr.trim()
                        )),
                        Err(e) => notes.push(format!("cleanup shutdown failed: {e}")),
                    }
                    let delete_ok = match run_simctl(&["delete", &target_udid], SIMCTL_LIMIT) {
                        Ok(out) if out.success && !is_guard_refusal(&out) => true,
                        Ok(out) => {
                            notes.push(format!(
                                "cleanup delete failed (exit {:?}): {}",
                                out.code,
                                out.stderr.trim()
                            ));
                            false
                        }
                        Err(e) => {
                            notes.push(format!("cleanup delete failed: {e}"));
                            false
                        }
                    };
                    match verify_device_deleted_with(&target_udid, run_simctl) {
                        Ok(()) => {
                            deleted = true;
                            if delete_ok && found_by_name {
                                notes
                                    .push(format!("deleted simulator {target_udid} found by name"));
                            } else if !delete_ok {
                                notes.push(format!(
                                    "verified simulator {target_udid} is absent after delete error"
                                ));
                            }
                        }
                        Err(e) => notes.push(format!("cleanup {e}")),
                    }
                }
            }
            Ok(retry) => notes.push(format!(
                "cleanup inventory retry failed (exit {:?}): {}",
                retry.code,
                retry.stderr.trim()
            )),
            Err(retry_err) => notes.push(format!("cleanup inventory retry failed: {retry_err}")),
        }
        if !deleted {
            if let Some(udid) = verified_udid {
                notes.push(format!("simulator {udid} ({name}) may remain"));
            } else {
                notes.push(format!("simulator created with name {name:?} may remain"));
            }
        }
        if notes.is_empty() {
            err
        } else {
            format!("{err}; {}", notes.join("; "))
        }
    }

    fn cleanup_unverified_created_device(
        pin: &SimulatorPin,
        candidate_udid: Option<&str>,
        name: &str,
        preexisting_udids: &BTreeSet<String>,
        err: String,
    ) -> String {
        cleanup_unverified_created_device_with(
            pin,
            candidate_udid,
            name,
            preexisting_udids,
            err,
            &mut simctl,
        )
    }

    struct IosSimulator {
        udid: String,
        owns_device: bool,
        runtime_version: String,
        device_name: String,
        data_path: PathBuf,
    }

    impl IosSimulator {
        fn acquire_borrowed(
            pin: &SimulatorPin,
            validated: &ValidatedPin,
            borrowed: &str,
        ) -> Result<Self, String> {
            let list = simctl(&["list", "devices", "-j"], SIMCTL_LIMIT)?;
            if !list.success || is_guard_refusal(&list) {
                return Err(format!(
                    "simctl list devices failed (exit {:?}): {}",
                    list.code, list.stderr
                ));
            }
            let data_path = find_booted_device_data_path(pin, &list.stdout, borrowed)?;
            Ok(Self {
                udid: borrowed.to_owned(),
                owns_device: false,
                runtime_version: validated.runtime_version.clone(),
                device_name: validated.device_name.clone(),
                data_path,
            })
        }

        fn acquire_owned(pin: &SimulatorPin, validated: &ValidatedPin) -> Result<Self, String> {
            let pre_list = simctl(&["list", "devices", "-j"], SIMCTL_LIMIT)?;
            if !pre_list.success || is_guard_refusal(&pre_list) {
                return Err(format!(
                    "simctl list devices before create failed (exit {:?}): {}",
                    pre_list.code, pre_list.stderr
                ));
            }
            let preexisting_udids = collect_inventory_udids(&pre_list.stdout)?;
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                % 1_000_000_000;
            let name = format!("exact3-store-durability-{}-{nanos}", std::process::id());
            let created = simctl(
                &["create", &name, &pin.device_type, &pin.runtime],
                SIMCTL_LIMIT,
            )
            .map_err(|err| {
                cleanup_unverified_created_device(pin, None, &name, &preexisting_udids, err)
            })?;
            if is_guard_refusal(&created) {
                return Err(format!(
                    "simctl create refused by guard (exit {:?}): {}",
                    created.code, created.stderr
                ));
            }
            if !created.success {
                let candidate = extract_candidate_create_udid(&created.stdout);
                return Err(cleanup_unverified_created_device(
                    pin,
                    candidate,
                    &name,
                    &preexisting_udids,
                    format!(
                        "simctl create failed (exit {:?}): {}",
                        created.code,
                        created.stderr.trim()
                    ),
                ));
            }
            let raw_udid = created.stdout.trim();
            if !is_uuid(raw_udid) {
                let candidate = extract_candidate_create_udid(&created.stdout);
                return Err(cleanup_unverified_created_device(
                    pin,
                    candidate,
                    &name,
                    &preexisting_udids,
                    format!("simctl create returned non-UUID identifier {raw_udid:?}"),
                ));
            }
            let udid = raw_udid.to_owned();
            if preexisting_udids.contains(&udid.to_ascii_lowercase()) {
                return Err(format!(
                    "simctl create returned pre-existing simulator UUID {udid}; refusing to adopt or delete it"
                ));
            }
            let verify_or_cleanup = |err: String| {
                cleanup_unverified_created_device(pin, Some(&udid), &name, &preexisting_udids, err)
            };
            let check_list =
                simctl(&["list", "devices", "-j"], SIMCTL_LIMIT).map_err(&verify_or_cleanup)?;
            if !check_list.success || is_guard_refusal(&check_list) {
                return Err(verify_or_cleanup(format!(
                    "simctl list devices after create failed (exit {:?}): {}",
                    check_list.code, check_list.stderr
                )));
            }
            verify_created_device(pin, &check_list.stdout, &udid, &name)
                .map_err(&verify_or_cleanup)?;

            let mut sim = Self {
                udid,
                owns_device: true,
                runtime_version: validated.runtime_version.clone(),
                device_name: validated.device_name.clone(),
                data_path: PathBuf::new(),
            };
            let booted = simctl(&["boot", &sim.udid], SIMCTL_LIMIT)?;
            if !simctl_boot_ok(&booted) {
                return Err(format!(
                    "simctl boot {} failed (exit {:?}): {}",
                    sim.udid, booted.code, booted.stderr
                ));
            }
            let status = simctl(&["bootstatus", &sim.udid, "-b"], BOOT_LIMIT)?;
            if !status.success || is_guard_refusal(&status) {
                return Err(format!(
                    "simctl bootstatus {} failed (exit {:?}): {}",
                    sim.udid, status.code, status.stderr
                ));
            }
            let booted_list = simctl(&["list", "devices", "-j"], SIMCTL_LIMIT)?;
            if !booted_list.success || is_guard_refusal(&booted_list) {
                return Err(format!(
                    "simctl list devices after boot failed (exit {:?}): {}",
                    booted_list.code, booted_list.stderr
                ));
            }
            sim.data_path = find_booted_device_data_path(pin, &booted_list.stdout, &sim.udid)?;
            Ok(sim)
        }

        fn spawn_test(
            &self,
            tmp_dir: &Path,
            binary: &Path,
            args: &[&str],
        ) -> Result<CommandOutput, String> {
            let mut cmd = Command::new("xcrun");
            cmd.args([
                "simctl",
                "spawn",
                &self.udid,
                binary.to_str().expect("utf8 binary path"),
            ])
            .args(args)
            .env("SIMCTL_CHILD_TMPDIR", tmp_dir);
            run_command_bounded(
                cmd,
                &format!("simctl spawn {} {}", self.udid, binary.display()),
                SPAWN_LIMIT,
            )
        }

        fn dispose(mut self) -> Result<(), String> {
            dispose_owned_device_with(&self.udid, &mut self.owns_device, &mut simctl)
        }
    }

    pub(super) fn dispose_owned_device_with(
        udid: &str,
        owns_device: &mut bool,
        run_simctl: &mut impl FnMut(&[&str], Duration) -> Result<CommandOutput, String>,
    ) -> Result<(), String> {
        if !*owns_device || udid.is_empty() {
            return Ok(());
        }
        let shutdown = run_simctl(&["shutdown", udid], SIMCTL_LIMIT)?;
        if !simctl_shutdown_ok(&shutdown) {
            return Err(format!(
                "simctl shutdown {udid} failed (exit {:?}): {}",
                shutdown.code,
                shutdown.stderr.trim()
            ));
        }
        let deleted = run_simctl(&["delete", udid], SIMCTL_LIMIT)?;
        if !deleted.success || is_guard_refusal(&deleted) {
            let delete_err = format!(
                "simctl delete {udid} failed (exit {:?}): {}",
                deleted.code,
                deleted.stderr.trim()
            );
            return match verify_device_deleted_with(udid, run_simctl) {
                Ok(()) => {
                    *owns_device = false;
                    Err(format!(
                        "{delete_err}; verified simulator {udid} is absent in inventory"
                    ))
                }
                Err(verify_err) => Err(format!("{delete_err}; owned {verify_err}")),
            };
        }
        verify_device_deleted_with(udid, run_simctl).map_err(|e| format!("owned {e}"))?;
        *owns_device = false;
        Ok(())
    }

    pub(super) fn fallback_cleanup_device_with(
        udid: &str,
        run_simctl: &mut impl FnMut(&[&str], Duration) -> Result<CommandOutput, String>,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        match run_simctl(&["shutdown", udid], SIMCTL_LIMIT) {
            Ok(out) if simctl_shutdown_ok(&out) => {}
            Ok(out) => warnings.push(format!(
                "fallback simctl shutdown {udid} failed (exit {:?}): {}",
                out.code,
                out.stderr.trim()
            )),
            Err(err) => warnings.push(format!("fallback simctl shutdown {udid} failed: {err}")),
        }
        let mut deleted = false;
        match run_simctl(&["delete", udid], SIMCTL_LIMIT) {
            Ok(out) if out.success && !is_guard_refusal(&out) => {}
            Ok(out) => warnings.push(format!(
                "fallback simctl delete {udid} failed (exit {:?}): {}",
                out.code,
                out.stderr.trim()
            )),
            Err(err) => warnings.push(format!("fallback simctl delete {udid} failed: {err}")),
        }
        match verify_device_deleted_with(udid, run_simctl) {
            Ok(()) => deleted = true,
            Err(err) => warnings.push(format!("fallback {err}")),
        }
        if !deleted {
            warnings.push(format!("simulator {udid} may remain"));
        }
        warnings
    }

    impl Drop for IosSimulator {
        fn drop(&mut self) {
            if self.owns_device && !self.udid.is_empty() {
                for warning in fallback_cleanup_device_with(&self.udid, &mut simctl) {
                    eprintln!("warning: {warning}");
                }
            }
        }
    }

    pub(super) fn simulator_tempdir(data_path: &Path) -> io::Result<tempfile::TempDir> {
        let tmp = data_path.join("tmp");
        // A missing data directory means the device disappeared.
        if let Err(error) = fs::create_dir(&tmp) {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        tempfile::Builder::new()
            .prefix("exact-store-durability-")
            .tempdir_in(tmp)
    }

    pub(super) fn check_target_std_libdir(libdir: &Path) -> Result<(), EnvError> {
        let entries = match fs::read_dir(libdir) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(EnvError::Unavailable(format!(
                    "{IOS_SIM_TARGET} Rust stdlib directory is missing: {}",
                    libdir.display()
                )));
            }
            Err(err) => {
                return Err(EnvError::Failed(format!(
                    "read {IOS_SIM_TARGET} Rust stdlib directory {}: {err}",
                    libdir.display()
                )));
            }
        };
        for entry in entries {
            let entry = entry.map_err(|err| {
                EnvError::Failed(format!(
                    "iterate {IOS_SIM_TARGET} Rust stdlib directory {}: {err}",
                    libdir.display()
                ))
            })?;
            let name = entry.file_name();
            let bytes = name.as_encoded_bytes();
            if bytes.starts_with(b"libstd-") && bytes.ends_with(b".rlib") {
                match fs::metadata(entry.path()) {
                    Ok(meta) if meta.is_file() => return Ok(()),
                    Ok(_) => continue,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        return Err(EnvError::Failed(format!(
                            "stat {IOS_SIM_TARGET} Rust stdlib entry {}: {err}",
                            entry.path().display()
                        )));
                    }
                }
            }
        }
        Err(EnvError::Unavailable(format!(
            "{IOS_SIM_TARGET} Rust stdlib is missing"
        )))
    }

    fn resolve_ios_sim_toolchain(root: &Path) -> Result<PathBuf, EnvError> {
        if !cfg!(target_os = "macos") {
            return Err(EnvError::Unavailable(
                "iOS Simulator durability probe requires macOS".to_owned(),
            ));
        }
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let mut rustc_cmd = Command::new(rustc);
        rustc_cmd
            .current_dir(root)
            .args(["--print", "target-libdir", "--target", IOS_SIM_TARGET]);
        let libdir_out =
            run_command_bounded(rustc_cmd, "rustc --print target-libdir", SIMCTL_LIMIT)
                .map_err(EnvError::Failed)?;
        if !libdir_out.success {
            return Err(EnvError::Failed(format!(
                "rustc --print target-libdir --target {IOS_SIM_TARGET} failed (exit {:?}): {}",
                libdir_out.code, libdir_out.stderr
            )));
        }
        let libdir_str =
            validate_single_abs_path(&libdir_out.stdout, "rustc --print target-libdir")?;
        check_target_std_libdir(Path::new(libdir_str))?;

        let mut simctl_cmd = Command::new("xcrun");
        simctl_cmd.args(["--find", "simctl"]);
        let simctl_check =
            match run_command_bounded_typed(simctl_cmd, "xcrun --find simctl", SIMCTL_LIMIT) {
                Ok(out) => out,
                Err(BoundedCommandError::NotFound(err)) => {
                    return Err(EnvError::Unavailable(format!(
                        "xcrun is unavailable: {err}"
                    )));
                }
                Err(BoundedCommandError::Failed(err)) => return Err(EnvError::Failed(err)),
            };
        if is_guard_refusal(&simctl_check) {
            return Err(EnvError::Failed(format!(
                "xcrun --find simctl refused by guard (exit {:?}): {}",
                simctl_check.code, simctl_check.stderr
            )));
        }
        if !simctl_check.success {
            if is_missing_xcrun_tool(&simctl_check) {
                return Err(EnvError::Unavailable(format!(
                    "xcrun simctl is unavailable: {}",
                    simctl_check.stderr.trim()
                )));
            }
            return Err(EnvError::Failed(format!(
                "xcrun --find simctl failed (exit {:?}): {}",
                simctl_check.code, simctl_check.stderr
            )));
        }

        let mut sdk_cmd = Command::new("xcrun");
        sdk_cmd.args(["--sdk", "iphonesimulator", "--show-sdk-path"]);
        let sdk_out = run_command_bounded(
            sdk_cmd,
            "xcrun --sdk iphonesimulator --show-sdk-path",
            SIMCTL_LIMIT,
        )
        .map_err(EnvError::Failed)?;
        if is_guard_refusal(&sdk_out) {
            return Err(EnvError::Failed(format!(
                "xcrun iphonesimulator SDK lookup refused by guard (exit {:?}): {}",
                sdk_out.code, sdk_out.stderr
            )));
        }
        if !sdk_out.success {
            if is_missing_ios_sim_sdk(&sdk_out) {
                return Err(EnvError::Unavailable(format!(
                    "iphonesimulator SDK is unavailable: {}",
                    sdk_out.stderr.trim()
                )));
            }
            return Err(EnvError::Failed(format!(
                "xcrun iphonesimulator SDK lookup failed (exit {:?}): {}",
                sdk_out.code, sdk_out.stderr
            )));
        }
        let sdk_str = validate_single_abs_path(
            &sdk_out.stdout,
            "xcrun --sdk iphonesimulator --show-sdk-path",
        )?;
        let sdk_path = PathBuf::from(sdk_str);
        match fs::metadata(&sdk_path) {
            Ok(meta) if meta.is_dir() => Ok(sdk_path),
            Ok(_) => Err(EnvError::Failed(format!(
                "iphonesimulator SDK path is not a directory: {}",
                sdk_path.display()
            ))),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                Err(EnvError::Unavailable(format!(
                    "iphonesimulator SDK path does not exist: {}",
                    sdk_path.display()
                )))
            }
            Err(err) => Err(EnvError::Failed(format!(
                "stat iphonesimulator SDK path {}: {err}",
                sdk_path.display()
            ))),
        }
    }

    struct IosSimBinaries {
        lib_tests: PathBuf,
        sigkill_tests: PathBuf,
    }

    fn build_ios_sim_binaries(root: &Path, sdk_path: &Path) -> IosSimBinaries {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = Command::new(cargo)
            .current_dir(root)
            .env("SDKROOT", sdk_path)
            .args([
                "test",
                "--locked",
                "--release",
                "--no-run",
                "--offline",
                "--message-format=json",
                "--target",
                IOS_SIM_TARGET,
                "-p",
                "exact-store-file-host",
                "--lib",
                "--test",
                "defect_store_durability_ios_simulator",
            ])
            .output()
            .expect("invoke cargo test --no-run for aarch64-apple-ios-sim");
        let stdout =
            String::from_utf8(out.stdout).expect("cargo test --no-run stdout must be valid UTF-8");
        let stderr =
            String::from_utf8(out.stderr).expect("cargo test --no-run stderr must be valid UTF-8");
        assert!(
            out.status.success(),
            "iOS Simulator cross-compile failed:\n{}",
            format_cargo_json_errors(&stdout, &stderr)
        );
        let (lib_tests, sigkill_tests) =
            parse_cargo_artifact_binaries(&stdout).expect("parse cargo artifact JSON");
        IosSimBinaries {
            lib_tests,
            sigkill_tests,
        }
    }

    fn prepare_environment(root: &Path) -> Result<(PathBuf, SimulatorPin, ValidatedPin), EnvError> {
        let sdk_path = resolve_ios_sim_toolchain(root)?;
        let pin = load_simulator_pin();
        let inv = simctl(&["list", "devicetypes", "runtimes", "-j"], SIMCTL_LIMIT)
            .map_err(EnvError::Failed)?;
        if !inv.success || is_guard_refusal(&inv) {
            return Err(EnvError::Failed(format!(
                "simctl inventory failed (exit {:?}): {}",
                inv.code, inv.stderr
            )));
        }
        let validated = validate_pin_inventory(&pin, &inv.stdout)?;
        Ok((sdk_path, pin, validated))
    }

    #[test]
    #[ignore = "requires macOS Xcode iphonesimulator SDK, aarch64-apple-ios-sim target, and CoreSimulator"]
    fn ios_sim_store_survives_sigkill_and_catches_omitted_flush_seed() {
        super::host_checks::run_all();

        let borrowed_udid =
            parse_borrowed_simulator_env().expect("validate EXACT_TEST_BOOTED_SIMULATOR");
        let root = repo_root();
        let (sdk_path, pin, validated) = match prepare_environment(&root) {
            Ok(env) => env,
            Err(EnvError::Unavailable(reason)) => {
                eprintln!("iOS Simulator store durability probe unavailable (exit 77): {reason}");
                std::process::exit(77);
            }
            Err(EnvError::Failed(reason)) => {
                panic!("iOS Simulator store durability probe failed setup: {reason}");
            }
        };

        let borrowed_sim = borrowed_udid.map(|udid| {
            IosSimulator::acquire_borrowed(&pin, &validated, &udid)
                .expect("acquire borrowed iOS Simulator")
        });

        let binaries = build_ios_sim_binaries(&root, &sdk_path);

        let sim = match borrowed_sim {
            Some(sim) => sim,
            None => {
                IosSimulator::acquire_owned(&pin, &validated).expect("acquire owned iOS Simulator")
            }
        };
        let sim_tmp =
            simulator_tempdir(&sim.data_path).expect("create iOS Simulator probe tempdir");

        let sigkill_run = sim
            .spawn_test(
                sim_tmp.path(),
                &binaries.sigkill_tests,
                &[
                    "--exact",
                    "ios_sim_device::ios_sim_native_store_sigkill_durability",
                    "--nocapture",
                    "--test-threads=1",
                ],
            )
            .expect("execute iOS Simulator NativeDirectory SIGKILL test");
        let sigkill = parse_sigkill_receipt(
            sigkill_run.success && !is_guard_refusal(&sigkill_run),
            &sigkill_run.stdout,
            &sigkill_run.stderr,
            &sim.udid,
        )
        .unwrap_or_else(|| {
            panic!(
                "iOS Simulator NativeDirectory SIGKILL check did not qualify (ok={}, guard_refusal={}):\nstdout:\n{}\nstderr:\n{}",
                sigkill_run.success,
                is_guard_refusal(&sigkill_run),
                sigkill_run.stdout,
                sigkill_run.stderr
            )
        });

        let cuts_run = sim
            .spawn_test(
                sim_tmp.path(),
                &binaries.lib_tests,
                &[
                    "--exact",
                    CUTS_TESTS[0],
                    CUTS_TESTS[1],
                    CUTS_TESTS[2],
                    CUTS_TESTS[3],
                    "--nocapture",
                    "--test-threads=1",
                ],
            )
            .expect("execute iOS Simulator NativeDirectory crash-cut suite");
        let barrier_line = parse_cuts_receipt(
            cuts_run.success && !is_guard_refusal(&cuts_run),
            &cuts_run.stdout,
            &cuts_run.stderr,
        )
        .unwrap_or_else(|| {
            panic!(
                "iOS Simulator NativeDirectory omitted-flush crash-cut suite did not qualify (ok={}, guard_refusal={}):\nstdout:\n{}\nstderr:\n{}",
                cuts_run.success,
                is_guard_refusal(&cuts_run),
                cuts_run.stdout,
                cuts_run.stderr
            )
        })
        .to_owned();

        let runtime_version = sim.runtime_version.clone();
        let device_name = sim.device_name.clone();
        sim_tmp
            .close()
            .expect("remove iOS Simulator probe tempdir before qualifying");
        sim.dispose()
            .expect("dispose owned iOS Simulator before qualifying");

        eprintln!();
        eprintln!(
            "seed refused: ios-simulator-store-omitted-flush :: iOS {runtime_version} ({device_name}) Simulator NativeDirectory recovered {} strict commits across {} SIGKILL cuts; {barrier_line}",
            sigkill.strict_acks, sigkill.cuts
        );
    }
}

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
#[path = "ios_sim_durability/host_tests.rs"]
mod host_checks;
