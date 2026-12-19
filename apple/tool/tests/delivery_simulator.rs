//! Signed delivery on the iOS Simulator (LLP 1172.014 E1, E3, E4, E5 and P9).
//! Hello checks a loopback origin after first pixel and runs through its 30-second
//! stability window. Each launch uses a fresh process. The test reads the rendered
//! tree, the boot record, the origin's requests and the app's log.
//!
//! Sequence 2 replaces the embedded release and survives a forged signature and a
//! signed rollback. When sequence 3 fails to decode, that same launch must show
//! sequence 2 and refuse another offer of sequence 3 without fetching its bytes.
//! The bundle and link map checks keep delivery out of plain Hello.
#[allow(dead_code)]
#[path = "account_origin/link.rs"]
mod link;

use exact_apple_tool::build::{self, Options, Product};
use exact_apple_tool::simulator::{simctl, Simulator};
use exact_delivery::host::SignedUpdateMetadata;
use exact_delivery::{encode_hex, Blob, BundleManifest, Schema};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DOMAIN: &str = "app.exact.delivery";
const CHANNEL: &str = "prod";
const TARGET: &str = "ios-simulator";
const OPTIONS: Options = Options {
    simulator: true,
    development: false,
    reference: false,
};

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_id(pair: &Ed25519KeyPair) -> String {
    encode_hex(sha256(pair.public_key().as_ref()))
}

fn key_line(pair: &Ed25519KeyPair) -> String {
    format!("{} {}", key_id(pair), hex(pair.public_key().as_ref()))
}

fn sign(payload: &str, signer: &Ed25519KeyPair) -> String {
    let sig = signer.sign(payload.as_bytes());
    format!(
        "{payload}\n---\nsig {} {}\n",
        key_id(signer),
        hex(sig.as_ref())
    )
}

/// The same envelope with one nibble of its signature flipped; the key id stays intact.
fn flip_signature(envelope: &str) -> String {
    let at = envelope.rfind(' ').unwrap() + 1;
    let flipped = if &envelope[at..at + 1] == "0" {
        "1"
    } else {
        "0"
    };
    format!("{}{flipped}{}", &envelope[..at], &envelope[at + 1..])
}

struct Keys {
    root: Ed25519KeyPair,
    targets: Ed25519KeyPair,
    timestamp: Ed25519KeyPair,
}

impl Keys {
    fn new() -> Self {
        let pair = |seed: u8| Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        Self {
            root: pair(41),
            targets: pair(42),
            timestamp: pair(43),
        }
    }

    fn root(&self, issued_at: u64) -> String {
        let body = format!(
            "exact-trust-v1:root\ndomain {DOMAIN}\nchannel {CHANNEL}\nversion 1\n\
             issued_at {issued_at}\nexpires_at {}\nfreshness automated:86400\n\
             max_targets_validity 86400\nroot_threshold 1\nroot_keys 1\n{}\n\
             targets_threshold 1\ntargets_keys 1\n{}\ntimestamp_threshold 1\n\
             timestamp_keys 1\n{}",
            issued_at + 86_400 * 90,
            key_line(&self.root),
            key_line(&self.targets),
            key_line(&self.timestamp),
        );
        sign(&body, &self.root)
    }

    fn timestamp(&self, sequence: u64, issued_at: u64, targets: &str) -> String {
        let body = format!(
            "exact-trust-v1:timestamp\ndomain {DOMAIN}\nchannel {CHANNEL}\n\
             timestamp_seq {sequence}\nissued_at {issued_at}\nexpires_at {}\n\
             targets_sequence {sequence}\ntargets_sha256 {}",
            issued_at + 3_600,
            encode_hex(sha256(targets.as_bytes())),
        );
        sign(&body, &self.timestamp)
    }

    /// Signed metadata for a release whose one asset is `hello.plan`, and its blob.
    fn release(&self, sequence: u64, issued_at: u64, plan: &[u8]) -> Release {
        let blob = Blob {
            sha256: sha256(plan),
            bytes: plan.len() as u64,
        };
        let manifest = serde_json::to_string(&BundleManifest {
            target: TARGET.into(),
            runtime_abi: 1,
            plan_format: 1,
            grants: BTreeSet::new(),
            linked_capabilities: BTreeSet::new(),
            schema: Schema {
                min_read: 1,
                max_read: 1,
                writes: 1,
            },
            assets: BTreeMap::from([("hello.plan".to_string(), blob)]),
            plan_requirements: None,
        })
        .unwrap();
        let manifest_sha = encode_hex(sha256(manifest.as_bytes()));
        let targets = sign(
            &format!(
                "exact-trust-v1:targets\ndomain {DOMAIN}\nchannel {CHANNEL}\nsequence {sequence}\n\
                 issued_at {issued_at}\nexpires_at {}\ntarget {TARGET}\ncommit {sequence:040x}\n\
                 manifest_sha256 {manifest_sha}\nmanifest_bytes {}",
                issued_at + 3_600,
                manifest.len(),
            ),
            &self.targets,
        );
        Release {
            metadata: SignedUpdateMetadata {
                root_chain: Vec::new(),
                timestamp: Some(self.timestamp(sequence, issued_at, &targets)),
                targets,
                manifest,
            },
            manifest_sha,
            blob: (encode_hex(blob.sha256), plan.to_vec()),
        }
    }
}

struct Release {
    metadata: SignedUpdateMetadata,
    manifest_sha: String,
    blob: (String, Vec<u8>),
}

impl Release {
    fn json(&self) -> Vec<u8> {
        serde_json::to_vec(&self.metadata).unwrap()
    }

    /// The same release with its targets signature forged and a timestamp naming it.
    fn forged(&self, keys: &Keys, sequence: u64, issued_at: u64) -> Vec<u8> {
        let mut metadata = self.metadata.clone();
        metadata.targets = flip_signature(&metadata.targets);
        metadata.timestamp = Some(keys.timestamp(sequence, issued_at, &metadata.targets));
        serde_json::to_vec(&metadata).unwrap()
    }
}

/// A loopback origin: `/metadata.json` answers what the journey serves now (not found while it
/// serves nothing), `/blobs/<hex>` every blob it was given, and each request is logged.
struct Origin {
    port: u16,
    metadata: Arc<Mutex<Vec<u8>>>,
    log: Arc<Mutex<Vec<(String, SystemTime)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Origin {
    fn start(blobs: BTreeMap<String, Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let metadata = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (served, logged, stopped) = (metadata.clone(), log.clone(), stop.clone());
        let thread = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let mut stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut request = [0u8; 4096];
                let n = stream.read(&mut request).unwrap_or(0);
                let line = String::from_utf8_lossy(&request[..n]);
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                logged
                    .lock()
                    .unwrap()
                    .push((path.clone(), SystemTime::now()));
                let body = match path.strip_prefix("/blobs/") {
                    _ if path == "/metadata.json" => {
                        Some(served.lock().unwrap().clone()).filter(|m| !m.is_empty())
                    }
                    Some(digest) => blobs.get(digest).cloned(),
                    None => None,
                };
                let head = match &body {
                    Some(body) => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len()),
                    None => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n".into(),
                };
                let _ = stream.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes());
                let _ = stream.write_all(&body.unwrap_or_default());
            }
        });
        Self {
            port,
            metadata,
            log,
            stop,
            thread: Some(thread),
        }
    }

    fn serve(&self, metadata: Vec<u8>) {
        *self.metadata.lock().unwrap() = metadata;
        self.log.lock().unwrap().clear();
    }

    fn requests(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// When the metadata of the current check was asked for.
    fn checked_at(&self) -> SystemTime {
        self.log.lock().unwrap()[0].1
    }
}

impl Drop for Origin {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn plan(text: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.contract");
    fs::write(
        &source,
        format!("component Hello\n  view\n    text \"{text}\"\n"),
    )
    .unwrap();
    match contract::compile_path_ported_for_target(&source, "ios") {
        Ok(contract::PortCompiled::Ordinary(plan, _)) => plan.encode(),
        Ok(_) => panic!("{text}: an ordinary plan"),
        Err(errors) => panic!("{text}: {errors:?}"),
    }
}

/// Hello with `delivery.json` naming `origin`, built for the Simulator.
fn delivered_hello(app: &Path, root_text: &str, origin: &str, time_floor: u64) -> Product {
    let hello = exact_apple_tool::root().join("apps/hello");
    for name in ["app.contract", "app.json"] {
        fs::copy(hello.join(name), app.join(name)).unwrap();
    }
    write_bootstrap(app, root_text, origin, time_floor);
    build::build_app_from(OPTIONS, "delivery-hello", &app.join("app.contract"))
        .unwrap_or_else(|e| panic!("delivered Hello: {e}"))
}

fn write_bootstrap(app: &Path, root_text: &str, origin: &str, time_floor: u64) {
    let bootstrap = json!({
        "domain": DOMAIN, "channel": CHANNEL, "origin": origin, "root_version": 1,
        "root_text": root_text, "time_floor": time_floor, "target": TARGET,
        "runtime_abi": 1, "plan_format": 1, "schema_version": 1,
    });
    fs::write(app.join("delivery.json"), bootstrap.to_string()).unwrap();
}

/// One launch: its PID, the tree it wrote and the files its standard output and error go to.
struct Launch {
    pid: i32,
    tree: Value,
    tree_path: PathBuf,
    stdout: PathBuf,
    stderr: PathBuf,
}

impl Launch {
    fn press(&self) {
        fs::write(self.tree_path.with_extension("press"), []).unwrap();
    }

    fn screen(&self, expected: &str) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let tree: Value = serde_json::from_slice(&fs::read(&self.tree_path).unwrap()).unwrap();
            let mut texts = Vec::new();
            collect_texts(&tree["sessions"], &mut texts);
            if texts.iter().any(|t| t == expected) {
                eprintln!("Presented {texts:?}");
                return texts;
            }
            assert!(
                Instant::now() < until,
                "waiting for {expected}, saw {texts:?}\n{}",
                self.log()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn texts(&self) -> Vec<String> {
        let mut texts = Vec::new();
        collect_texts(&self.tree["sessions"], &mut texts);
        texts
    }

    fn refusal(&self) -> String {
        self.tree["sessions"][0]["refusal"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// The launch's standard output, then its standard error, where the host logs.
    fn log(&self) -> String {
        let read = |path: &PathBuf| fs::read_to_string(path).unwrap_or_default();
        read(&self.stdout) + &read(&self.stderr)
    }
}

fn collect_texts(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get("text") {
                out.push(text.clone());
            }
            map.values().for_each(|v| collect_texts(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| collect_texts(v, out)),
        _ => {}
    }
}

struct Journey {
    device: Simulator,
    app: Product,
    evidence: PathBuf,
    launches: usize,
}

impl Journey {
    fn store(&self) -> PathBuf {
        let data = simctl(&[
            "get_app_container",
            &self.device.id,
            &self.app.identifier,
            "data",
        ])
        .unwrap();
        PathBuf::from(data.trim()).join("Library/Application Support/ExactDelivery")
    }

    /// The store's boot record as the app last wrote it.
    fn record(&self) -> Value {
        let bytes = fs::read(self.store().join("record.json")).unwrap_or_default();
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    }

    fn launch(&mut self) -> Launch {
        self.launches += 1;
        let name = format!("delivery-{}", self.launches);
        let documents = self.device.documents(&self.app).unwrap();
        let _ = fs::remove_file(documents.join(&name));
        let stdout = self.evidence.join(format!("{name}.stdout"));
        let stderr = self.evidence.join(format!("{name}.stderr"));
        for path in [&stdout, &stderr] {
            let _ = fs::remove_file(path);
        }
        let answer = simctl(&[
            "launch",
            &format!("--stdout={}", stdout.display()),
            &format!("--stderr={}", stderr.display()),
            &self.device.id,
            &self.app.identifier,
            "--tree",
            &name,
        ])
        .unwrap();
        let pid: i32 = answer.rsplit(':').next().unwrap().trim().parse().unwrap();
        self.device.adopt(pid);
        let tree = self.device.tree_in(&documents, &name, pid).unwrap();
        let proxy = tree["launchProxyMs"].as_f64().unwrap_or(f64::NAN);
        eprintln!(
            "reading: launch {} presented its first frame {proxy:.0} ms after process start",
            self.launches
        );
        Launch {
            pid,
            tree,
            tree_path: documents.join(name),
            stdout,
            stderr,
        }
    }

    fn stop(&mut self, launch: &Launch) {
        self.device.stop(launch.pid).unwrap();
        // The next launch must find this process gone, its locks released.
        let until = Instant::now() + Duration::from_secs(10);
        while alive(launch.pid) {
            assert!(Instant::now() < until, "PID {} did not end", launch.pid);
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Milliseconds from `since` to the boot record's last write.
    fn written_ms(&self, since: SystemTime) -> u128 {
        let written = fs::metadata(self.store().join("record.json"))
            .unwrap()
            .modified()
            .unwrap();
        written.duration_since(since).unwrap().as_millis()
    }

    /// Waits until the boot record satisfies `holds`, or panics with the record.
    fn until(&self, what: &str, seconds: u64, holds: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(seconds);
        loop {
            let record = self.record();
            if holds(&record) {
                return record;
            }
            assert!(
                Instant::now() < until,
                "{what} within {seconds} s; record {record}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn alive(pid: i32) -> bool {
    let mut probe = Command::new("/bin/kill");
    probe.args(["-0", &pid.to_string()]);
    probe.stderr(std::process::Stdio::null());
    probe.status().unwrap().success()
}

/// What of delivery a Simulator product carries: its two resources, the delivery archive its
/// link map takes, and the delivery symbols the link map holds live. Plain Hello carries none.
fn delivery_carried(bundle: &Path, map: &[u8]) -> Vec<String> {
    let mut carried = Vec::new();
    for name in ["delivery.json", "delivery-assets.json"] {
        if bundle.join(name).exists() {
            carried.push(format!("the resource {name}"));
        }
    }
    if link::archives(&String::from_utf8_lossy(map)).contains(&"libexact_apple_delivery") {
        carried.push("the archive libexact_apple_delivery".into());
    }
    for prefix in ["exact_delivery_", "DeliveryHost"] {
        let held = link::live(map, prefix);
        if !held.is_empty() {
            carried.push(format!("{} live {prefix} symbols", held.len()));
        }
    }
    carried
}

/// Every file of a bundle, by its path inside the bundle.
fn bundle_files(bundle: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![bundle.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let name = path.strip_prefix(bundle).unwrap().display().to_string();
                files.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// A release's sequence in the boot record's compact form.
fn sequence(release: &Value) -> Option<u64> {
    release.get("i").and_then(Value::as_u64)
}

/// Whether the active release is blessed: marked stable, its boot attempt closed.
fn blessed(record: &Value) -> bool {
    record["s"] == true && record["p"]["stage"] == "Closed"
}

const SEED: &str = "EXACT_DELIVERY_SIMULATOR_SEED";

/// The store's refusal of a release in its quarantine, as the host logs it.
const QUARANTINED: &str = "release was quarantined";

/// A copy of `app` whose bundled `delivery.json` names an origin nobody serves, so no launch
/// finds an update: as if the host never checked after first pixel.
fn dead_origin(app: Product, dir: &Path) -> Product {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let bundle = dir.join(app.bundle.file_name().unwrap());
    let copied = Command::new("/bin/cp")
        .args(["-R"])
        .arg(&app.bundle)
        .arg(&bundle)
        .status()
        .unwrap();
    assert!(copied.success());
    let config = bundle.join("delivery.json");
    let mut bootstrap: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    bootstrap["origin"] = json!(format!("http://127.0.0.1:{port}/metadata.json"));
    fs::write(&config, bootstrap.to_string()).unwrap();
    let mut product = serde_json::to_value(&app).unwrap();
    product["bundle"] = json!(bundle);
    serde_json::from_value(product).unwrap()
}

/// A dead origin prevents the embedded release from checking for updates.
/// A valid sequence 3 runs in place of the expected fallback.
#[test]
#[ignore = "runs the Simulator journey once per seed; the hourly row runs it"]
fn seeded_simulator_journeys_are_refused() {
    let mut failures = Vec::new();
    for (seed, step) in [
        (
            "dead-origin",
            "the embedded release checks for an update after first pixel",
        ),
        ("valid-plan", "the first launch recovers sequence 2"),
    ] {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "simulator_hello_stages_refuses_and_rolls_back_signed_releases",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(SEED, seed)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        match text.lines().find(|line| line.contains(step)) {
            Some(line) if !out.status.success() => {
                eprintln!("seed {seed} refused: {}", line.trim())
            }
            _ => failures.push(format!("seed {seed} was not refused at {step:?}:\n{text}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
#[ignore = "builds two Simulator apps and runs six launches; the hourly row runs it"]
fn simulator_hello_stages_refuses_and_rolls_back_signed_releases() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let base = now - 120;
    let keys = Keys::new();
    let v2 = keys.release(2, base + 20, &plan("Hello sequence 2"));
    let v1 = keys.release(1, base + 30, &plan("Hello sequence 1"));
    let seed = std::env::var(SEED).unwrap_or_default();
    let candidate = if seed == "valid-plan" {
        plan("Hello sequence 3")
    } else {
        b"a plan that does not decode".to_vec()
    };
    let v3 = keys.release(3, base + 40, &candidate);
    let forged = keys
        .release(4, base + 50, &plan("Hello forged"))
        .forged(&keys, 4, base + 50);
    let origin = Origin::start(
        [&v1, &v2, &v3]
            .iter()
            .map(|release| release.blob.clone())
            .collect(),
    );
    let app_dir = tempfile::tempdir().unwrap();
    let url = format!("http://127.0.0.1:{}/metadata.json", origin.port);
    let app = delivered_hello(app_dir.path(), &keys.root(base), &url, base);
    let evidence = exact_apple_tool::root().join("target/skelios/evidence/delivery-simulator");
    fs::create_dir_all(&evidence).unwrap();

    // Check what delivery adds to the bundle and what the linker keeps (P9).
    let hello = build::build_app(OPTIONS, "hello").unwrap();
    for (name, product) in [("plain Hello", &hello), ("delivered Hello", &app)] {
        eprintln!(
            "reading: {name}: executable {} B, bundle {} B",
            product.executable_bytes, product.bundle_bytes
        );
    }
    let (plain_files, mut delivered_files) =
        (bundle_files(&hello.bundle), bundle_files(&app.bundle));
    for name in ["delivery.json", "delivery-assets.json"] {
        assert!(
            delivered_files.remove(name).is_some(),
            "the delivered app lacks {name}"
        );
    }
    assert_eq!(
        plain_files.keys().collect::<Vec<_>>(),
        delivered_files.keys().collect::<Vec<_>>(),
        "plain Hello's bundle holds the delivered app's files less its delivery resources"
    );
    let plist = |product: &Product, scheme: &str| {
        let out = Command::new("/usr/bin/plutil")
            .args(["-convert", "json", "-o", "-"])
            .arg(product.bundle.join("Info.plist"))
            .output()
            .unwrap();
        assert!(out.status.success());
        let mut plist: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(plist["CFBundleIdentifier"].take(), product.identifier);
        assert_eq!(
            plist["CFBundleURLTypes"][0]["CFBundleURLSchemes"][0].take(),
            scheme
        );
        plist
    };
    assert_eq!(
        plist(&hello, "exact3-hello-release"),
        plist(&app, "exact3-delivery-hello-release"),
        "only the bundle identifier and its URL scheme may differ"
    );
    let executable = hello.executable.file_name().unwrap().to_str().unwrap();
    let differing: Vec<&str> = plain_files
        .iter()
        .filter(|(name, bytes)| delivered_files[*name] != **bytes)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        differing,
        [executable, "Info.plist", "_CodeSignature/CodeResources"],
        "only the executable, the Info.plist and the bundle's signature differ"
    );
    // The release executable is stripped; its link map says what it took and holds live.
    let (plain, delivered) = (link::link_map(&hello), link::link_map(&app));
    for symbol in [
        "take_delivery_check",
        "delivery_checked",
        "drainDeliveryChecks",
    ] {
        assert!(
            link::live(&plain, symbol).is_empty(),
            "plain Hello links {symbol}"
        );
    }
    let carried = delivery_carried(&hello.bundle, &plain);
    assert!(carried.is_empty(), "plain Hello carries {carried:?}");
    let carried = delivery_carried(&app.bundle, &delivered);
    assert_eq!(carried.len(), 5, "the delivered app carries {carried:?}");
    // The same check refuses plain Hello's bundle beside the delivered app's link map.
    let seeded = delivery_carried(&hello.bundle, &delivered);
    assert_eq!(
        seeded.len(),
        3,
        "the delivered link map is refused: {seeded:?}"
    );

    // A seed of the bundle applies after the link maps beside it are read.
    let seeded_bundle = tempfile::tempdir().unwrap();
    let app = match seed.as_str() {
        "dead-origin" => dead_origin(app, seeded_bundle.path()),
        _ => app,
    };
    let device = Simulator::fresh_named("delivery-simulator").unwrap();
    device.install(&app).unwrap();
    let mut journey = Journey {
        device,
        app,
        evidence,
        launches: 0,
    };

    // The store arms no boot attempt for the embedded release, so its blessing is the host's
    // own: the launch outlives its window, its healthy mark reports no error, and the record
    // gains no release and no attempt.
    eprintln!(
        "1. cold launch: the embedded release runs, finds no update, and outlives its window"
    );
    let first = journey.launch();
    let presented = Instant::now();
    assert_eq!(first.texts(), ["Hello world"], "{}", first.tree);
    let until = presented + Duration::from_secs(30);
    while origin.requests().is_empty() {
        assert!(
            Instant::now() < until,
            "the embedded release checks for an update after first pixel"
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(origin.requests(), ["/metadata.json"]);
    thread::sleep((presented + Duration::from_secs(32)).saturating_duration_since(Instant::now()));
    assert!(
        alive(first.pid),
        "the embedded release outlives its stability window:\n{}",
        first.log()
    );
    let record = journey.record();
    assert!(
        record.get("a").is_none_or(Value::is_null) && record.get("p").is_none_or(Value::is_null),
        "the embedded release leaves no release and no attempt: {record}"
    );
    let log = first.log();
    let errors: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("ExactDelivery"))
        .collect();
    assert!(
        errors.len() == 1
            && errors[0].ends_with("ExactDelivery error: delivery fetch returned HTTP 404"),
        "the embedded release's only delivery error is its check finding no update:\n{log}"
    );
    journey.stop(&first);

    eprintln!("2. the embedded release runs again and stages sequence 2 after first pixel");
    origin.serve(v2.json());
    let first = journey.launch();
    assert_eq!(first.texts(), ["Hello world"], "{}", first.tree);
    let record = journey.until("sequence 2 activated", 30, |r| sequence(&r["a"]) == Some(2));
    assert_eq!(
        record["a"]["d"].as_str(),
        Some(v2.manifest_sha.as_str()),
        "{record}"
    );
    assert_eq!(
        origin.requests(),
        [
            "/metadata.json".to_string(),
            format!("/blobs/{}", v2.blob.0)
        ]
    );
    let activated = journey.written_ms(origin.checked_at());
    eprintln!("reading: sequence 2 fetched, staged and activated in {activated} ms");
    journey.stop(&first);

    eprintln!("3. sequence 2 runs by digest; a forged targets signature is refused; blessed");
    origin.serve(forged);
    let second = journey.launch();
    assert_eq!(second.texts(), ["Hello sequence 2"], "{}", second.tree);
    journey.until("sequence 2 blessed", 45, |r| {
        sequence(&r["a"]) == Some(2) && blessed(r)
    });
    let log = second.log();
    assert!(
        log.contains("InsufficientSignatures"),
        "forged metadata refused by its signature:\n{log}"
    );
    journey.stop(&second);

    eprintln!("4. a validly signed sequence 1 is refused as a rollback; sequence 2 stays");
    origin.serve(v1.json());
    let third = journey.launch();
    assert_eq!(third.texts(), ["Hello sequence 2"], "{}", third.tree);
    let until = Instant::now() + Duration::from_secs(20);
    while !third.log().contains("TimestampRollback") {
        assert!(
            Instant::now() < until,
            "sequence 1 refused as a rollback:\n{}",
            third.log()
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(sequence(&journey.record()["a"]), Some(2));
    journey.stop(&third);

    eprintln!("5. sequence 3 is staged and activated");
    origin.serve(v3.json());
    let fourth = journey.launch();
    assert_eq!(fourth.texts(), ["Hello sequence 2"], "{}", fourth.tree);
    journey.until("sequence 3 activated", 30, |r| sequence(&r["a"]) == Some(3));
    let activated = journey.written_ms(origin.checked_at());
    eprintln!("reading: sequence 3 fetched, staged and activated in {activated} ms");
    journey.stop(&fourth);

    eprintln!("6. the first launch recovers sequence 2 and refuses sequence 3 on its next check");
    // Sequence 3 stays on offer, so the recovered launch's check offers it again.
    origin.serve(v3.json());
    let recovered = journey.launch();
    assert_eq!(
        recovered.texts(),
        ["Hello sequence 2"],
        "the first launch recovers sequence 2, refusal {:?}, tree {}",
        recovered.refusal(),
        recovered.tree
    );
    let record = journey.until("sequence 2 blessed again", 45, |r| {
        sequence(&r["a"]) == Some(2) && blessed(r)
    });
    assert_eq!(
        record["q"].as_u64(),
        Some(1),
        "one quarantine entry: {record}"
    );
    let entry: Value =
        serde_json::from_slice(&fs::read(journey.store().join("quarantine-1.json")).unwrap())
            .unwrap();
    assert_eq!(
        entry,
        json!({
            "release": {"sequence": 3, "manifest_sha256": v3.manifest_sha},
            "reason": "session-creation",
        }),
        "the quarantine names sequence 3's release"
    );
    let until = Instant::now() + Duration::from_secs(20);
    while !recovered.log().contains(QUARANTINED) {
        assert!(
            Instant::now() < until,
            "sequence 3 offered again is refused as quarantined:\n{}",
            recovered.log()
        );
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        origin.requests(),
        ["/metadata.json"],
        "no blob of the quarantined release is fetched"
    );
    let record = journey.record();
    assert!(
        sequence(&record["a"]) == Some(2) && blessed(&record),
        "{record}"
    );
    journey.stop(&recovered);
    eprintln!("record after the journey: {record}");
}

#[test]
#[ignore = "links a signed app and presses Check Now on the Simulator"]
fn simulator_manual_delivery_check() {
    let base = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        - 120;
    let keys = Keys::new();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("app.contract");
    let screen = |title: &str| {
        format!(
            r#"type Delivery = {{ checkStatus: string, staged: bool, seq: number }}
component App:
  resource delivery = exactDelivery() as shape Delivery
  state taps = 0
  action check:
    taps = taps + 1
    deliveryCheck()
  view:
    column padding=32 gap=16:
      text "{title}"
      text `Release ${{delivery.seq}}`
      text `Check ${{delivery.checkStatus}} after ${{taps}}`
      if delivery.staged:
        text "Ready on next launch"
      button "Check Now" aria-label="Check Now" press=check
"#
        )
    };
    fs::write(&source, screen("Successor")).unwrap();
    let successor = contract::compile_path(&source).unwrap().encode();
    let release = keys.release(2, base + 20, &successor);
    let forged = keys
        .release(3, base + 30, &plan("Forged"))
        .forged(&keys, 3, base + 30);
    let origin = Origin::start(BTreeMap::from([release.blob.clone()]));
    write_bootstrap(
        dir.path(),
        &keys.root(base),
        &format!("http://127.0.0.1:{}/metadata.json", origin.port),
        base,
    );
    fs::write(&source, screen("Embedded")).unwrap();
    let app = build::build_app_core_from(OPTIONS, "scene-admission", &source).unwrap();
    let device = Simulator::fresh_named("i4842-manual-delivery").unwrap();
    device.install(&app).unwrap();
    let mut journey = Journey {
        device,
        app,
        evidence: dir.path().to_owned(),
        launches: 0,
    };

    let first = journey.launch();
    first.screen("Check current after 0");
    assert_eq!(origin.requests(), ["/metadata.json"]);

    origin.serve(release.json());
    // Hold the reply until both taps have reached the Contract action.
    let pending = origin.metadata.lock().unwrap();
    first.press();
    first.screen("Check checking after 1");
    first.press();
    first.screen("Check checking after 2");
    drop(pending);
    let selected = first.screen("Check selected after 2");
    for text in ["Embedded", "Release 0", "Ready on next launch"] {
        assert!(selected.iter().any(|t| t == text), "{selected:?}");
    }
    assert_eq!(
        origin.requests(),
        ["/metadata.json", &format!("/blobs/{}", release.blob.0)]
    );
    assert_eq!(sequence(&journey.record()["a"]), Some(2));

    origin.serve(forged);
    first.press();
    let failed = first.screen("Check failed after 3");
    assert!(failed.iter().any(|t| t == "Ready on next launch"));
    let errors = simctl(&[
        "spawn",
        &journey.device.id,
        "log",
        "show",
        "--style",
        "compact",
        "--last",
        "1m",
        "--predicate",
        &format!(
            "processIdentifier == {} AND eventMessage CONTAINS 'ExactDelivery error'",
            first.pid
        ),
    ])
    .unwrap();
    eprintln!("{errors}");
    assert!(errors.contains("InsufficientSignatures"), "{errors}");
    assert_eq!(origin.requests(), ["/metadata.json"]);
    assert_eq!(sequence(&journey.record()["a"]), Some(2));
    journey.stop(&first);

    origin.serve(release.json());
    let pending = origin.metadata.lock().unwrap();
    let next = journey.launch();
    next.screen("Check checking after 0");
    next.press();
    next.screen("Check checking after 1");
    drop(pending);
    let running = next.screen("Check current after 1");
    assert!(running.iter().any(|t| t == "Successor"));
    assert!(running.iter().any(|t| t == "Release 2"));
    assert!(!running.iter().any(|t| t == "Ready on next launch"));
    assert_eq!(origin.requests(), ["/metadata.json"]);
    journey.stop(&next);
}
