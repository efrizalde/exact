//! LLP 1207 D7. Format 2 NativeDirectory retains every acknowledged strict commit
//! across SIGKILL on Android, and the native cut suite run on the device refuses
//! its omitted-flush seed.
#![cfg(unix)]

const SIGKILL_CUTS: usize = 20;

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
    complete
        .trim_end_matches('\r')
        .strip_prefix("STRICT ")?
        .parse()
        .ok()
}

#[cfg(target_os = "android")]
mod android_device {
    use super::{pair, parse_strict_line, verify_prefix, Rows, SIGKILL_CUTS};
    use exact_store_api::{
        Batch, Bound, Durability, Operation, Range, Refusal, Store, StoreDirectory,
    };
    use exact_store_file_host::NativeDirectory;
    use exact_store_reader::{native_directory, read_native, Outcome};
    use std::{
        collections::BTreeMap,
        fs,
        io::{BufRead, BufReader, Write},
        os::unix::process::ExitStatusExt,
        path::Path,
        process::{Child, Command, Stdio},
        sync::mpsc,
        time::{Duration, Instant},
    };

    const PARTITION: u128 = 7;
    const MAX_STRICT_BEFORE_MAINTENANCE: u32 = 64;
    const WAIT_LIMIT: Duration = Duration::from_secs(15);
    const LOCK_CHECK_LIMIT: Duration = Duration::from_secs(5);

    fn directory() -> NativeDirectory {
        NativeDirectory::new(
            PARTITION,
            exact_store_web::Options {
                freeze_bytes: 12 * 1024,
                slice_bytes: 4096,
                ..Default::default()
            },
        )
    }

    struct ChildGuard(Option<Child>);

    impl ChildGuard {
        fn kill_and_wait(&mut self) -> std::process::ExitStatus {
            let child = self.0.as_mut().expect("child already reaped");
            child.kill().expect("SIGKILL Android writer child");
            let status = child.wait().expect("wait writer child");
            self.0 = None;
            status
        }
    }

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn read_all_rows(store: &exact_store_file_host::Handle) -> Rows {
        let mut out = Vec::new();
        store
            .range(
                Range {
                    lo: Bound::Unbounded,
                    hi: Bound::Unbounded,
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |key, value| {
                    out.push((key.to_vec(), value.to_vec()));
                    true
                },
            )
            .expect("range read after recovery");
        out
    }

    fn read_independent(path: &Path) -> exact_store_reader::Store {
        let selector = fs::read(path.join("selector")).expect("read native selector");
        let dir_name =
            native_directory(PARTITION, &selector).expect("decode native incarnation directory");
        let incarnation = path.join(dir_name);
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(&incarnation).expect("read incarnation directory") {
            let entry = entry.expect("incarnation dir entry");
            if entry.file_type().expect("file type").is_file() {
                let name = entry
                    .file_name()
                    .to_str()
                    .expect("utf8 file name")
                    .to_owned();
                files.insert(name, fs::read(entry.path()).expect("read partition file"));
            }
        }
        match read_native(PARTITION, &selector, &files) {
            Outcome::Store(read) => read,
            other => panic!("independent native reader refused after SIGKILL: {other:?}"),
        }
    }

    fn assert_overlapping_open_refused(path: &Path) {
        let target = path.to_path_buf();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = directory().open(&target, 1).err();
            let _ = tx.send(result);
        });
        let err = rx
            .recv_timeout(LOCK_CHECK_LIMIT)
            .expect("overlapping open blocked instead of failing nonblocking flock");
        assert!(
            matches!(err, Some(Refusal::Busy)),
            "live Android writer must exclude overlapping opener, got {err:?}"
        );
    }

    fn verify_recovered(path: &Path, strict: u32, check_continuation: bool) {
        let read = read_independent(path);
        assert_eq!(read.epoch, 1, "recovered epoch must remain 1");
        let commits = verify_prefix(&read.rows, strict).expect("recovered prefix invalid");
        assert_eq!(
            verify_prefix(&read.rows, u32::try_from(commits + 1).unwrap()),
            Err("an acknowledged strict batch is missing"),
            "recovery predicate must reject a strict floor above the recovered rows"
        );

        let mut reopened = directory()
            .open(path, 1)
            .expect("NativeDirectory reopen after SIGKILL");
        let actual = read_all_rows(&reopened);
        assert_eq!(
            actual, read.rows,
            "NativeDirectory and independent reader disagreed after SIGKILL"
        );

        if check_continuation {
            let next_seq = u32::try_from(commits + 1).expect("commit count fits u32");
            let batch = Batch::new(
                pair(next_seq)
                    .into_iter()
                    .map(|(key, value)| Operation::Put(key, value)),
            )
            .expect("build continuation batch");
            reopened
                .commit(&batch, Durability::Strict)
                .expect("continuation strict commit after recovery");
            directory()
                .close(reopened)
                .expect("close after continuation commit");

            let epoch2 = directory()
                .open(path, 2)
                .expect("reopen at epoch 2 after continuation commit");
            let after = read_all_rows(&epoch2);
            verify_prefix(&after, next_seq).expect("continuation strict commit lost on reopen");
            directory().close(epoch2).expect("close epoch 2 store");
            assert_eq!(
                directory().open(path, 1).err(),
                Some(Refusal::Superseded {
                    requested: 1,
                    recorded: 2,
                }),
                "lower epoch must be refused after epoch 2 reopen"
            );
        } else {
            directory().close(reopened).expect("close reopened store");
        }
    }

    #[test]
    fn android_sigkill_writer_child() {
        let Ok(path) = std::env::var("EXACT_ANDROID_STORE_CHILD") else {
            return;
        };
        let mut store = directory()
            .open(Path::new(&path), 1)
            .expect("child open NativeDirectory");
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout).expect("start child receipts on fresh line");
        stdout.flush().expect("flush initial newline");
        let mut record = |line: &str| {
            writeln!(stdout, "{line}").expect("write child receipt");
            stdout.flush().expect("flush child receipt");
        };
        for seq in 1u32..=u32::MAX {
            let durability = if seq % 4 == 1 {
                Durability::Strict
            } else {
                Durability::Relaxed
            };
            let batch = Batch::new(
                pair(seq)
                    .into_iter()
                    .map(|(key, value)| Operation::Put(key, value)),
            )
            .expect("build child batch");
            store.commit(&batch, durability).expect("child commit");
            if durability == Durability::Strict {
                record(&format!("STRICT {seq}"));
            }
            if store.maintain().expect("child maintain") {
                record("MAINTENANCE");
            }
        }
    }

    #[test]
    fn android_native_store_sigkill_durability() {
        let tmp = tempfile::tempdir().expect("create Android tempdir");
        let executable = std::env::current_exe().expect("resolve current_exe");
        let mut rng = 0x15b9_6f1c_a62c_3b79_u64;
        let mut strict_total = 0usize;

        for attempt in 0..SIGKILL_CUTS {
            let path = tmp.path().join(format!("cut-{attempt}"));
            let created = directory()
                .create(&path, 11, 1)
                .expect("create Format 2 NativeDirectory partition");
            directory().close(created).expect("close created partition");

            let mut child = Command::new(&executable)
                .args([
                    "--exact",
                    "android_device::android_sigkill_writer_child",
                    "--nocapture",
                ])
                .env("EXACT_ANDROID_STORE_CHILD", &path)
                .stdout(Stdio::piped())
                .spawn()
                .expect("spawn Android store writer child");

            let child_stdout = child.stdout.take().expect("child stdout");
            let mut guard = ChildGuard(Some(child));
            let (line_tx, line_rx) = mpsc::channel();
            let reader_thread = std::thread::spawn(move || -> Result<(), String> {
                let mut reader = BufReader::new(child_stdout);
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => return Ok(()),
                        Ok(_) => {
                            if line_tx.send(line).is_err() {
                                return Ok(());
                            }
                        }
                        Err(err) => return Err(format!("read writer child stdout: {err}")),
                    }
                }
            });

            let deadline = Instant::now() + WAIT_LIMIT;
            let mut strict = 0u32;
            let mut saw_maintenance = false;
            while strict == 0 || !saw_maintenance {
                let remaining = deadline
                    .checked_duration_since(Instant::now())
                    .expect("timed out waiting for child STRICT and MAINTENANCE receipts");
                let line = line_rx
                    .recv_timeout(remaining)
                    .expect("writer child exited or stalled before strict commit and maintenance");
                if let Some(seq) = parse_strict_line(&line) {
                    assert!(
                        seq >= strict,
                        "STRICT sequence moved backwards: {seq} < {strict}"
                    );
                    strict = seq;
                    assert!(
                        saw_maintenance || strict <= MAX_STRICT_BEFORE_MAINTENANCE,
                        "maintenance did not trigger within {MAX_STRICT_BEFORE_MAINTENANCE} commits"
                    );
                } else if line.strip_suffix('\n').map(str::trim_end) == Some("MAINTENANCE") {
                    saw_maintenance = true;
                }
            }

            if attempt == 0 {
                assert_overlapping_open_refused(&path);
            }
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            std::thread::sleep(Duration::from_micros(rng % 15_000));
            let status = guard.kill_and_wait();
            assert_eq!(
                status.signal(),
                Some(9),
                "writer child must terminate via SIGKILL"
            );

            reader_thread
                .join()
                .expect("join stdout reader thread")
                .expect("read Android writer child stdout cleanly");
            for line in line_rx.try_iter() {
                if let Some(seq) = parse_strict_line(&line) {
                    assert!(
                        seq >= strict,
                        "trailing STRICT moved backwards: {seq} < {strict}"
                    );
                    strict = seq;
                }
            }
            strict_total += strict.div_ceil(4) as usize;

            verify_recovered(&path, strict, attempt == 0);
            fs::remove_dir_all(&path).expect("clean attempt dir");
        }

        println!("sigkill_verified cuts={SIGKILL_CUTS} strict_acks={strict_total}");
    }
}

#[cfg(not(target_os = "android"))]
mod host_runner {
    use super::{pair, parse_strict_line, verify_prefix, SIGKILL_CUTS};
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

    const MIN_API: u32 = 29;
    const REQUIRED_ABI: &str = "arm64-v8a";
    const PINNED_NDK: &str = "27.1.12297006";
    const ANDROID_TARGET: &str = "aarch64-linux-android";

    const CUTS_TESTS: [&str; 3] = [
        "native::cuts_tests::cut_preserves_promised_prefix",
        "native::cuts_tests::the_reader_keeps_the_recovered_rows_through_a_second_cut",
        "native::cuts_tests::seeded_root_slot_before_its_appended_file_is_synced_is_refused",
    ];

    fn repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("canonical repo root")
    }

    fn compatible_arm64_api(sdk: &str, primary_abi: &str) -> Option<(u32, String)> {
        let api: u32 = sdk.trim().parse().ok()?;
        if api < MIN_API {
            return None;
        }
        let primary = primary_abi.trim();
        (primary == REQUIRED_ABI).then(|| (api, primary.to_owned()))
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct SigkillReceipt {
        cuts: usize,
        strict_acks: usize,
    }

    fn test_section<'a>(output: &'a str, name: &str) -> Option<Vec<&'a str>> {
        let prefix = format!("test {name} ... ");
        let mut lines = output.lines();
        let first = lines.find_map(|line| line.trim().strip_prefix(&prefix))?;
        if first == "ok" {
            return Some(Vec::new());
        }
        if first == "FAILED" || first.starts_with("ignored") {
            return None;
        }
        let mut body = Vec::new();
        if !first.is_empty() {
            body.push(first);
        }
        for line in lines {
            let trimmed = line.trim();
            if trimmed == "ok" {
                return Some(body);
            }
            if trimmed == "FAILED" || trimmed.starts_with("ignored") || trimmed.starts_with("test ")
            {
                return None;
            }
            body.push(trimmed);
        }
        None
    }

    fn parse_sigkill_receipt(succeeded: bool, output: &str) -> Option<SigkillReceipt> {
        if !succeeded {
            return None;
        }
        let body = test_section(
            output,
            "android_device::android_native_store_sigkill_durability",
        )?;
        let passed_summary = output.lines().any(|line| {
            line.trim()
                .starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;")
        });
        if !passed_summary {
            return None;
        }
        let summary = body
            .iter()
            .find_map(|line| line.strip_prefix("sigkill_verified "))?;
        let mut cuts = None;
        let mut strict_acks = None;
        for token in summary.split_whitespace() {
            if let Some(val) = token.strip_prefix("cuts=") {
                cuts = val.parse::<usize>().ok();
            } else if let Some(val) = token.strip_prefix("strict_acks=") {
                strict_acks = val.parse::<usize>().ok();
            }
        }
        let cuts = cuts?;
        let strict_acks = strict_acks?;
        (cuts == SIGKILL_CUTS && strict_acks >= SIGKILL_CUTS)
            .then_some(SigkillReceipt { cuts, strict_acks })
    }

    fn parse_cuts_receipt(succeeded: bool, output: &str) -> Option<&str> {
        if !succeeded {
            return None;
        }
        let cut_body = test_section(output, CUTS_TESTS[0])?;
        test_section(output, CUTS_TESTS[1])?;
        let slot_seed_body = test_section(output, CUTS_TESTS[2])?;
        let summary_ok = output.lines().any(|line| {
            line.trim()
                .starts_with("test result: ok. 3 passed; 0 failed; 0 ignored;")
        });
        let barrier_line = cut_body.iter().copied().find(|line| {
            line.starts_with("reply before barrier: reply preceded its log barrier;")
        })?;
        let dir_sync_caught = cut_body.iter().any(|line| {
            *line == "host never syncs a directory: published root names unavailable bytes"
        });
        let slot_seed_caught = slot_seed_body
            .iter()
            .any(|line| line.contains("invalid data"));
        (summary_ok && dir_sync_caught && slot_seed_caught).then_some(barrier_line)
    }

    fn format_cargo_json_errors(stdout: &str, stderr: &str) -> String {
        let rendered: Vec<String> = stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|v| {
                v.get("reason").and_then(serde_json::Value::as_str) == Some("compiler-message")
            })
            .filter_map(|v| {
                v.get("message")
                    .and_then(|m| m.get("rendered"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .collect();
        if !rendered.is_empty() {
            format!("{}\n{stderr}", rendered.join("\n"))
        } else if !stdout.trim().is_empty() {
            format!("{stdout}\n{stderr}")
        } else {
            stderr.to_owned()
        }
    }

    struct Emulator {
        serial: String,
        transport: String,
        api: u32,
        abi: String,
    }

    impl Emulator {
        fn adb(&self, args: &[&str]) -> (bool, String, String) {
            let out = Command::new("adb")
                .args(["-t", &self.transport])
                .args(args)
                .output()
                .expect("invoke adb");
            (
                out.status.success(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        }

        fn require_accessible(&self) -> Result<(), &'static str> {
            let (ok, serial, _) = self.adb(&["get-serialno"]);
            if !ok || serial.trim() != self.serial {
                return Err("the selected emulator disconnected");
            }
            for key in ["ro.kernel.qemu", "sys.boot_completed"] {
                let (ok, value, _) = self.adb(&["shell", "getprop", key]);
                if !ok || value.trim() != "1" {
                    return Err("the selected device is not a booted emulator");
                }
            }
            let (ok, dump, _) = self.adb(&["shell", "dumpsys", "accessibility"]);
            if !ok
                || dump.trim().is_empty()
                || dump.contains("Can't find service")
                || dump.contains("Ui Automation[")
            {
                return Err("accessibility is unavailable or busy");
            }
            Ok(())
        }

        fn compatible_api_and_abi(&self) -> Option<(u32, String)> {
            let (sdk_ok, sdk, _) = self.adb(&["shell", "getprop", "ro.build.version.sdk"]);
            let (abi_ok, primary, _) = self.adb(&["shell", "getprop", "ro.product.cpu.abi"]);
            if !sdk_ok || !abi_ok {
                return None;
            }
            compatible_arm64_api(&sdk, &primary)
        }
    }

    fn pick_available_device() -> Result<Emulator, &'static str> {
        let requested = std::env::var("EXACT_ANDROID_SERIAL").unwrap_or_default();
        let requested = requested.trim();
        let out = Command::new("adb")
            .args(["devices", "-l"])
            .output()
            .expect("run adb devices");
        assert!(
            out.status.success(),
            "adb devices failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines().skip(1) {
            let mut parts = line.split_whitespace();
            let (Some(serial), Some("device")) = (parts.next(), parts.next()) else {
                continue;
            };
            if !serial.starts_with("emulator-") || (!requested.is_empty() && serial != requested) {
                continue;
            }
            let Some(transport) = parts.find_map(|part| part.strip_prefix("transport_id:")) else {
                continue;
            };
            let mut emulator = Emulator {
                serial: serial.to_owned(),
                transport: transport.to_owned(),
                api: 0,
                abi: String::new(),
            };
            if emulator.require_accessible().is_err() {
                continue;
            }
            if let Some((api, abi)) = emulator.compatible_api_and_abi() {
                emulator.api = api;
                emulator.abi = abi;
                return Ok(emulator);
            }
        }
        Err("no matching idle API 29+ arm64-v8a emulator")
    }

    struct NdkTools {
        clang: PathBuf,
        ar: PathBuf,
    }

    fn resolve_ndk_tools() -> Result<NdkTools, &'static str> {
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let libdir_out = Command::new(rustc)
            .args(["--print", "target-libdir", "--target", ANDROID_TARGET])
            .output()
            .map_err(|_| "failed to invoke rustc for aarch64-linux-android target-libdir")?;
        if !libdir_out.status.success() {
            return Err("aarch64-linux-android Rust target is not installed");
        }
        let libdir = PathBuf::from(String::from_utf8_lossy(&libdir_out.stdout).trim());
        let has_std = fs::read_dir(&libdir).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let name = entry.file_name();
                let bytes = name.as_encoded_bytes();
                bytes.starts_with(b"libstd-") && bytes.ends_with(b".rlib") && entry.path().is_file()
            })
        });
        if !has_std {
            return Err("aarch64-linux-android Rust stdlib is missing");
        }

        let mut ndk_roots = Vec::new();
        for key in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
            if let Some(val) = std::env::var_os(key).filter(|v| !v.is_empty()) {
                ndk_roots.push(PathBuf::from(val));
            }
        }
        let sdk = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
            .into_iter()
            .find_map(|key| {
                std::env::var_os(key)
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| {
                let home = std::env::var_os("HOME")?;
                let rel = if cfg!(target_os = "macos") {
                    "Library/Android/sdk"
                } else {
                    "Android/Sdk"
                };
                Some(PathBuf::from(home).join(rel))
            });
        if let Some(sdk) = sdk {
            ndk_roots.push(sdk.join("ndk").join(PINNED_NDK));
            if let Ok(entries) = fs::read_dir(sdk.join("ndk")) {
                let mut found: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();
                found.sort();
                found.reverse();
                ndk_roots.extend(found);
            }
            ndk_roots.push(sdk.join("ndk-bundle"));
        }

        let host_tag = if cfg!(target_os = "macos") {
            "darwin-x86_64"
        } else {
            "linux-x86_64"
        };
        for root in ndk_roots {
            let bin = root
                .join("toolchains/llvm/prebuilt")
                .join(host_tag)
                .join("bin");
            let ar = bin.join("llvm-ar");
            for api in ["29", "28"] {
                let clang = bin.join(format!("{ANDROID_TARGET}{api}-clang"));
                if clang.is_file() && ar.is_file() {
                    return Ok(NdkTools { clang, ar });
                }
            }
        }
        Err("Android NDK aarch64-linux-android clang/llvm-ar not found")
    }

    struct AndroidBinaries {
        lib_tests: PathBuf,
        sigkill_tests: PathBuf,
    }

    fn build_android_binaries(root: &Path, ndk: &NdkTools) -> AndroidBinaries {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = Command::new(cargo)
            .current_dir(root)
            .env("CC_aarch64_linux_android", &ndk.clang)
            .env("AR_aarch64_linux_android", &ndk.ar)
            .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &ndk.clang)
            .args([
                "test",
                "--locked",
                "--release",
                "--no-run",
                "--offline",
                "--message-format=json",
                "--target",
                ANDROID_TARGET,
                "-p",
                "exact-store-file-host",
                "--lib",
                "--test",
                "defect_store_durability_android",
            ])
            .output()
            .expect("invoke cargo test --no-run for aarch64-linux-android");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "Android cross-compile failed:\n{}",
            format_cargo_json_errors(&stdout, &stderr)
        );
        let mut lib_tests = None;
        let mut sigkill_tests = None;
        for line in stdout.lines() {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if value.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact")
            {
                continue;
            }
            if value
                .get("profile")
                .and_then(|p| p.get("test"))
                .and_then(serde_json::Value::as_bool)
                != Some(true)
            {
                continue;
            }
            let Some(exec) = value.get("executable").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let target_name = value
                .get("target")
                .and_then(|t| t.get("name"))
                .and_then(serde_json::Value::as_str);
            let kinds: Vec<&str> = value
                .get("target")
                .and_then(|t| t.get("kind"))
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .collect();
            if target_name == Some("exact_store_file_host") && kinds.contains(&"lib") {
                lib_tests = Some(PathBuf::from(exec));
            } else if target_name == Some("defect_store_durability_android")
                && kinds.contains(&"test")
            {
                sigkill_tests = Some(PathBuf::from(exec));
            }
        }
        AndroidBinaries {
            lib_tests: lib_tests.expect("exact-store-file-host Android lib test binary"),
            sigkill_tests: sigkill_tests
                .expect("defect_store_durability_android Android test binary"),
        }
    }

    struct RemoteDir<'a> {
        emulator: &'a Emulator,
        root: String,
        tmp: String,
    }

    impl<'a> RemoteDir<'a> {
        fn create(emulator: &'a Emulator) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                % 1_000_000_000;
            let pid = std::process::id();
            let root = format!("/data/local/tmp/exact-store-durability-{pid}-{nanos}");
            let tmp = format!("{root}/tmp");
            let (ok, out, err) = emulator.adb(&["shell", "mkdir", "-p", &tmp]);
            assert!(
                ok,
                "mkdir {tmp} on {} failed: stdout={out:?} stderr={err:?}",
                emulator.serial
            );
            Self {
                emulator,
                root,
                tmp,
            }
        }

        fn push_executable(&self, local: &Path, remote_name: &str) -> String {
            let remote = format!("{}/{remote_name}", self.root);
            let (ok, out, err) =
                self.emulator
                    .adb(&["push", local.to_str().expect("utf8 local path"), &remote]);
            assert!(
                ok,
                "adb push {remote_name} failed: stdout={out:?} stderr={err:?}"
            );
            let (ok, out, err) = self.emulator.adb(&["shell", "chmod", "755", &remote]);
            assert!(
                ok,
                "chmod 755 {remote} failed: stdout={out:?} stderr={err:?}"
            );
            remote
        }
    }

    impl Drop for RemoteDir<'_> {
        fn drop(&mut self) {
            let _ = self.emulator.adb(&["shell", "rm", "-rf", &self.root]);
        }
    }

    #[test]
    #[ignore = "requires an attached Android emulator and Android NDK"]
    fn android_store_survives_sigkill_and_catches_omitted_flush_seed() {
        if let Err(reason) = run_probe() {
            eprintln!("Android store durability probe unavailable (exit 77): {reason}");
            std::process::exit(77);
        }
    }

    fn run_probe() -> Result<(), &'static str> {
        let emulator = pick_available_device()?;
        let ndk = resolve_ndk_tools()?;
        let root = repo_root();
        let binaries = build_android_binaries(&root, &ndk);

        emulator.require_accessible()?;
        let remote = RemoteDir::create(&emulator);
        let remote_sigkill = remote.push_executable(&binaries.sigkill_tests, "sigkill_tests");
        let remote_lib = remote.push_executable(&binaries.lib_tests, "file_host_lib");
        let tmp_env = format!("TMPDIR={}", remote.tmp);

        let (sigkill_ok, sigkill_out, sigkill_err) = emulator.adb(&[
            "shell",
            "env",
            &tmp_env,
            &remote_sigkill,
            "--exact",
            "android_device::android_native_store_sigkill_durability",
            "--nocapture",
            "--test-threads=1",
        ]);
        let sigkill_combined = format!("{sigkill_out}\n{sigkill_err}");
        let sigkill = parse_sigkill_receipt(sigkill_ok, &sigkill_combined).unwrap_or_else(|| {
            panic!(
                "Android NativeDirectory SIGKILL check did not qualify (ok={sigkill_ok}):\n{sigkill_combined}"
            )
        });

        emulator.require_accessible()?;
        let (cuts_ok, cuts_out, cuts_err) = emulator.adb(&[
            "shell",
            "env",
            &tmp_env,
            &remote_lib,
            "--exact",
            CUTS_TESTS[0],
            CUTS_TESTS[1],
            CUTS_TESTS[2],
            "--nocapture",
            "--test-threads=1",
        ]);
        let cuts_combined = format!("{cuts_out}\n{cuts_err}");
        let barrier_line = parse_cuts_receipt(cuts_ok, &cuts_combined).unwrap_or_else(|| {
            panic!(
                "Android NativeDirectory omitted-flush crash-cut suite did not qualify (ok={cuts_ok}):\n{cuts_combined}"
            )
        });

        eprintln!();
        eprintln!(
            "seed refused: android-store-omitted-flush :: Android API {} ({}) NativeDirectory recovered {} strict commits across {} SIGKILL cuts; {barrier_line}",
            emulator.api, emulator.abi, sigkill.strict_acks, sigkill.cuts
        );
        Ok(())
    }

    mod host_checks {
        use super::*;

        #[test]
        fn recovery_predicate_rejects_lost_strict_batch_and_torn_pair() {
            let rows = pair(1);
            assert_eq!(verify_prefix(&rows, 1), Ok(1));
            assert_eq!(
                verify_prefix(&rows, 2),
                Err("an acknowledged strict batch is missing")
            );
            assert_eq!(
                verify_prefix(&vec![rows[0].clone()], 1),
                Err("a batch recovered only one row")
            );
            let wrong_order = pair(2);
            assert_eq!(
                verify_prefix(&wrong_order, 1),
                Err("recovery does not contain a whole ordered prefix")
            );
        }

        #[test]
        fn strict_line_parser_requires_newline_termination() {
            assert_eq!(parse_strict_line("STRICT 1\n"), Some(1));
            assert_eq!(parse_strict_line("STRICT 13\r\n"), Some(13));
            assert_eq!(parse_strict_line("STRICT 1"), None);
            assert_eq!(parse_strict_line("STRICT "), None);
            assert_eq!(
                parse_strict_line("test android_device::child ... STRICT 1\n"),
                None
            );
            assert_eq!(parse_strict_line("MAINTENANCE\n"), None);
        }

        #[test]
        fn sigkill_receipt_requires_pass_zero_ignored_and_expected_cuts() {
            let good = "\
running 1 test
test android_device::android_native_store_sigkill_durability ... sigkill_verified cuts=20 strict_acks=22
ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 1.20s
";
            assert_eq!(
                parse_sigkill_receipt(true, good),
                Some(SigkillReceipt {
                    cuts: 20,
                    strict_acks: 22
                })
            );
            assert_eq!(parse_sigkill_receipt(false, good), None);

            for bad in [
                "test android_device::android_native_store_sigkill_durability ... sigkill_verified cuts=20 strict_acks=0\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored;",
                "test android_device::android_native_store_sigkill_durability ... sigkill_verified cuts=20 strict_acks=19\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored;",
                "test android_device::android_native_store_sigkill_durability ... sigkill_verified cuts=10 strict_acks=20\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored;",
                "test android_device::android_native_store_sigkill_durability ... sigkill_verified cuts=20 strict_acks=22\nFAILED\ntest result: ok. 1 passed; 0 failed; 0 ignored;",
                "test android_device::android_native_store_sigkill_durability ... ignored\ntest result: ok. 0 passed; 0 failed; 1 ignored;",
                "",
            ] {
                assert_eq!(parse_sigkill_receipt(true, bad), None, "{bad}");
            }
        }

        #[test]
        fn cuts_receipt_requires_all_three_tests_and_omitted_flush_refusal() {
            let good = "\
running 3 tests
test native::cuts_tests::cut_preserves_promised_prefix ... 112 cuts of a second group retained the first strict reply
host never syncs a directory: published root names unavailable bytes
reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts
ok
test native::cuts_tests::seeded_root_slot_before_its_appended_file_is_synced_is_refused ... HostFailure(\"invalid data\")
ok
test native::cuts_tests::the_reader_keeps_the_recovered_rows_through_a_second_cut ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 387 filtered out; finished in 2.10s
";
            assert_eq!(
                parse_cuts_receipt(true, good),
                Some("reply before barrier: reply preceded its log barrier; 460 commit cuts, 838 restarted recovery cuts")
            );
            assert_eq!(parse_cuts_receipt(false, good), None);

            let missing_barrier = good.replace("reply preceded its log barrier", "other");
            assert_eq!(parse_cuts_receipt(true, &missing_barrier), None);

            let missing_dir_sync = good.replace(
                "host never syncs a directory: published root names unavailable bytes",
                "unrelated",
            );
            assert_eq!(parse_cuts_receipt(true, &missing_dir_sync), None);

            let missing_slot_seed = good.replace("invalid data", "other");
            assert_eq!(parse_cuts_receipt(true, &missing_slot_seed), None);

            let ignored_one = good.replace(
                "3 passed; 0 failed; 0 ignored;",
                "2 passed; 0 failed; 1 ignored;",
            );
            assert_eq!(parse_cuts_receipt(true, &ignored_one), None);
        }

        #[test]
        fn compatible_arm64_api_requires_native_arm64_primary_abi_and_min_api() {
            assert_eq!(
                compatible_arm64_api("36\r\n", "arm64-v8a"),
                Some((36, "arm64-v8a".to_owned()))
            );
            assert_eq!(
                compatible_arm64_api("29", "arm64-v8a"),
                Some((29, "arm64-v8a".to_owned()))
            );
            assert_eq!(compatible_arm64_api("28", "arm64-v8a"), None);
            assert_eq!(compatible_arm64_api("36", "x86_64"), None);
            assert_eq!(compatible_arm64_api("36", ""), None);
            assert_eq!(compatible_arm64_api("", "arm64-v8a"), None);
        }

        #[test]
        fn cargo_json_error_formatter_extracts_rendered_compiler_messages() {
            let stdout = r#"{"reason":"compiler-message","message":{"rendered":"error[E0425]: cannot find value `x`"}}"#;
            let formatted = format_cargo_json_errors(stdout, "error: could not compile");
            assert!(formatted.contains("error[E0425]"), "{formatted}");
            assert!(formatted.contains("could not compile"), "{formatted}");
        }
    }
}
