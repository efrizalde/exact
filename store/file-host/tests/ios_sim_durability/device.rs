use super::{
    min_strict_acks, pair, verify_prefix, Rows, WriterReceipts, SIGKILL_CUTS, STRICT_INTERVAL,
};
use exact_store_api::{Batch, Bound, Durability, Operation, Range, Refusal, Store, StoreDirectory};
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
        child.kill().expect("SIGKILL iOS Simulator writer child");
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
        "live iOS Simulator writer must exclude overlapping opener, got {err:?}"
    );
}

fn verify_recovered(path: &Path, strict: u32, check_continuation: bool) {
    let read = read_independent(path);
    assert_eq!(read.epoch, 1, "recovered epoch must remain 1");
    let commits = verify_prefix(&read.rows, strict).expect("recovered prefix invalid");
    assert_eq!(
        read.last_commit,
        u64::try_from(commits).expect("commit count fits u64"),
        "recovered last_commit must equal recovered batch count"
    );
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
        let after_read = read_independent(path);
        assert_eq!(
            after_read.epoch, 2,
            "epoch 2 continuation must record epoch 2"
        );
        assert_eq!(
            after_read.last_commit,
            u64::from(next_seq),
            "epoch 2 continuation last_commit must advance"
        );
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
fn ios_sim_sigkill_writer_child() {
    let Ok(path) = std::env::var("EXACT_IOS_SIM_STORE_CHILD") else {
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
        let durability = if seq % STRICT_INTERVAL == 1 {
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
fn ios_sim_native_store_sigkill_durability() {
    let udid = std::env::var("SIMULATOR_UDID")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .expect("SIMULATOR_UDID must be set inside the iOS Simulator process");
    let tmp = tempfile::tempdir().expect("create iOS Simulator tempdir");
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
                "ios_sim_device::ios_sim_sigkill_writer_child",
                "--nocapture",
            ])
            .env("EXACT_IOS_SIM_STORE_CHILD", &path)
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn iOS Simulator store writer child");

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
        let mut receipts = WriterReceipts::default();
        while !receipts.maintenance || receipts.strict_acks() < min_strict_acks(attempt) {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("timed out waiting for child STRICT and MAINTENANCE receipts");
            let line = line_rx
                .recv_timeout(remaining)
                .expect("writer child exited or stalled before strict commit and maintenance");
            receipts.observe(&line).expect("read writer receipts");
            assert!(
                receipts.strict <= MAX_STRICT_BEFORE_MAINTENANCE,
                "maintenance did not trigger within {MAX_STRICT_BEFORE_MAINTENANCE} commits"
            );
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
            .expect("read iOS Simulator writer child stdout cleanly");
        for line in line_rx.try_iter() {
            receipts
                .observe(&line)
                .expect("read trailing writer receipts");
        }
        strict_total += receipts.strict_acks();

        verify_recovered(&path, receipts.strict, attempt == 0);
        fs::remove_dir_all(&path).expect("clean attempt dir");
    }

    println!("sigkill_verified udid={udid} cuts={SIGKILL_CUTS} strict_acks={strict_total}");
}
