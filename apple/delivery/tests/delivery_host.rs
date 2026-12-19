use exact_apple_delivery::{
    activate_with_clock, apply_update_with_clock, exact_delivery_abandon, exact_delivery_activate,
    exact_delivery_apply_update, exact_delivery_close, exact_delivery_crash_marker_mark,
    exact_delivery_crash_marker_release, exact_delivery_crash_marker_retain, exact_delivery_error,
    exact_delivery_has_boot_attempt, exact_delivery_is_staged, exact_delivery_launch_sequence,
    exact_delivery_mark_abnormal_exit, exact_delivery_mark_clean_exit,
    exact_delivery_mark_first_pixel, exact_delivery_mark_healthy, exact_delivery_open,
    exact_delivery_open_asset, exact_delivery_open_bootstrap, exact_delivery_open_with_prior,
    exact_delivery_reject_launch, exact_delivery_report_unhealthy, exact_delivery_resume,
    exact_delivery_stage_blob_file, exact_delivery_stage_metadata, exact_delivery_status,
    exact_delivery_suspend, BootstrapTrust, HostConfig, SignedUpdateBundle, SignedUpdateMetadata,
};
use exact_delivery::{encode_hex, BinaryEnvelope, Blob, BundleManifest, DeliveryBootstrap, Schema};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DOMAIN: &str = "app.exact.apple";
const CHANNEL: &str = "prod";
const TARGET: &str = "ios-arm64";

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

struct Keys {
    root: Ed25519KeyPair,
    targets: Ed25519KeyPair,
    timestamp: Ed25519KeyPair,
}

impl Keys {
    fn generate() -> Self {
        let mk = |seed: u8| Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        Self {
            root: mk(31),
            targets: mk(32),
            timestamp: mk(33),
        }
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_id(pair: &Ed25519KeyPair) -> String {
    encode_hex(sha256(pair.public_key().as_ref()))
}

fn sign_envelope(payload: &str, signer: &Ed25519KeyPair) -> String {
    let sig = signer.sign(payload.as_bytes());
    format!(
        "{payload}\n---\nsig {} {}\n",
        key_id(signer),
        hex_bytes(sig.as_ref())
    )
}

/// Preserves the 64-hex `key_id` intact and flips one hex nibble inside the 128-hex signature.
fn flip_signature_nibble(envelope: &str) -> String {
    let (payload, sig_block) = envelope.split_once("\n---\n").unwrap();
    let mut parts = sig_block.trim().split(' ');
    let tag = parts.next().unwrap();
    let kid = parts.next().unwrap();
    let sig_hex = parts.next().unwrap();
    assert_eq!(tag, "sig");
    assert_eq!(kid.len(), 64);
    assert_eq!(sig_hex.len(), 128);
    let flipped = if sig_hex.starts_with('0') { '1' } else { '0' };
    format!("{payload}\n---\nsig {kid} {flipped}{}\n", &sig_hex[1..])
}

fn build_root(keys: &Keys, version: u64, issued_at: u64) -> String {
    let rk = format!(
        "{} {}",
        key_id(&keys.root),
        hex_bytes(keys.root.public_key().as_ref())
    );
    let tk = format!(
        "{} {}",
        key_id(&keys.targets),
        hex_bytes(keys.targets.public_key().as_ref())
    );
    let ts = format!(
        "{} {}",
        key_id(&keys.timestamp),
        hex_bytes(keys.timestamp.public_key().as_ref())
    );
    let body = format!(
        "exact-trust-v1:root\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         version {version}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         freshness automated:86400\n\
         max_targets_validity 86400\n\
         root_threshold 1\n\
         root_keys 1\n\
         {rk}\n\
         targets_threshold 1\n\
         targets_keys 1\n\
         {tk}\n\
         timestamp_threshold 1\n\
         timestamp_keys 1\n\
         {ts}",
        issued_at + 86_400 * 90
    );
    sign_envelope(&body, &keys.root)
}

fn build_timestamp(keys: &Keys, sequence: u64, issued_at: u64, targets: &str) -> String {
    let targets_sha = encode_hex(sha256(targets.as_bytes()));
    let body = format!(
        "exact-trust-v1:timestamp\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         timestamp_seq {sequence}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         targets_sequence {sequence}\n\
         targets_sha256 {targets_sha}",
        issued_at + 3_600
    );
    sign_envelope(&body, &keys.timestamp)
}

fn build_signed_bundle(
    keys: &Keys,
    sequence: u64,
    issued_at: u64,
    plan_bytes: &[u8],
) -> SignedUpdateBundle {
    build_release(keys, sequence, issued_at, plan_bytes, None)
}

fn build_release(
    keys: &Keys,
    sequence: u64,
    issued_at: u64,
    plan_bytes: &[u8],
    bytecode: Option<&[u8]>,
) -> SignedUpdateBundle {
    let mut assets = BTreeMap::new();
    let mut blobs = BTreeMap::new();
    let mut add = |name: &str, bytes: &[u8]| {
        let sha256 = sha256(bytes);
        assets.insert(
            name.to_owned(),
            Blob {
                sha256,
                bytes: bytes.len() as u64,
            },
        );
        blobs.insert(encode_hex(sha256), bytes.to_vec());
    };
    add("app.plan", plan_bytes);
    if let Some(bytes) = bytecode {
        add("app.ibc", bytes);
    }
    let manifest = BundleManifest {
        target: TARGET.to_string(),
        runtime_abi: 1,
        plan_format: 1,
        grants: BTreeSet::new(),
        linked_capabilities: BTreeSet::new(),
        schema: Schema {
            min_read: 1,
            max_read: 2,
            writes: 1,
        },
        assets,
        plan_requirements: None,
    };
    let manifest_text = serde_json::to_string(&manifest).unwrap();
    let manifest_sha = encode_hex(sha256(manifest_text.as_bytes()));
    let targets_body = format!(
        "exact-trust-v1:targets\n\
         domain {DOMAIN}\n\
         channel {CHANNEL}\n\
         sequence {sequence}\n\
         issued_at {issued_at}\n\
         expires_at {}\n\
         target {TARGET}\n\
         commit {:040x}\n\
         manifest_sha256 {manifest_sha}\n\
         manifest_bytes {}",
        issued_at + 3_600,
        sequence,
        manifest_text.len()
    );
    let targets = sign_envelope(&targets_body, &keys.targets);
    let timestamp = build_timestamp(keys, sequence, issued_at, &targets);
    SignedUpdateBundle {
        root_chain: Vec::new(),
        timestamp: Some(timestamp),
        targets,
        manifest: manifest_text,
        blobs,
    }
}

fn forge_bundle_signature(
    keys: &Keys,
    bundle: &SignedUpdateBundle,
    seq: u64,
    issued_at: u64,
) -> SignedUpdateBundle {
    let forged_targets = flip_signature_nibble(&bundle.targets);
    let timestamp = build_timestamp(keys, seq, issued_at, &forged_targets);
    SignedUpdateBundle {
        root_chain: bundle.root_chain.clone(),
        timestamp: Some(timestamp),
        targets: forged_targets,
        manifest: bundle.manifest.clone(),
        blobs: bundle.blobs.clone(),
    }
}

fn make_config(
    store_dir: &Path,
    embedded_dir: &Path,
    keys: &Keys,
    base_now: u64,
    embedded_plan: &[u8],
) -> Vec<u8> {
    fs::create_dir_all(embedded_dir).unwrap();
    fs::write(embedded_dir.join("app.plan"), embedded_plan).unwrap();
    let mut embedded_assets = BTreeMap::new();
    embedded_assets.insert(
        "app.plan".to_string(),
        Blob {
            sha256: sha256(embedded_plan),
            bytes: embedded_plan.len() as u64,
        },
    );
    let cfg = HostConfig {
        store_root: store_dir.join("delivery-store"),
        embedded_dir: embedded_dir.to_path_buf(),
        envelope: BinaryEnvelope {
            target: TARGET.to_string(),
            runtime_abi: 1,
            plan_format: 1,
            grants: BTreeSet::new(),
            linked_capabilities: BTreeSet::new(),
            min_schema_version: 1,
            embedded_bundle_id: "apple-v1".to_string(),
            plan_format_contract: None,
        },
        embedded_schema: Schema {
            min_read: 1,
            max_read: 2,
            writes: 1,
        },
        embedded_assets,
        bootstrap: BootstrapTrust {
            domain: DOMAIN.to_string(),
            channel: CHANNEL.to_string(),
            root_version: 1,
            root_text: build_root(keys, 1, base_now),
            targets_seq_floor: 0,
            time_floor: base_now,
        },
        schema_version: 1,
    };
    serde_json::to_vec(&cfg).unwrap()
}

struct MockServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn start(routes: BTreeMap<String, (u16, Vec<u8>, Option<String>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut req = [0u8; 2048];
                        let n = stream.read(&mut req).unwrap_or(0);
                        let first = std::str::from_utf8(&req[..n])
                            .unwrap_or("")
                            .lines()
                            .next()
                            .unwrap_or("");
                        let path = first.split_whitespace().nth(1).unwrap_or("/");
                        if let Some((status, body, location)) = routes.get(path) {
                            let loc_hdr = location
                                .as_ref()
                                .map(|l| format!("Location: {l}\r\n"))
                                .unwrap_or_default();
                            let header = format!(
                                "HTTP/1.1 {status} OK\r\n{loc_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = stream.write_all(header.as_bytes());
                            let _ = stream.write_all(body);
                            let _ = stream.flush();
                        } else {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base_url: format!("http://{addr}"),
            stop,
            handle: Some(handle),
        }
    }

    fn shutdown(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

unsafe fn read_c_bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(ptr, len)
    }
}

unsafe fn last_error_string(h: *mut std::ffi::c_void) -> String {
    let mut len = 0;
    let ptr = exact_delivery_error(h, &mut len);
    String::from_utf8_lossy(read_c_bytes(ptr, len)).into_owned()
}

#[test]
fn apple_c_abi_handles_null_and_empty_inputs_without_ub() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 60;
    let cfg = make_config(
        tmp.path(),
        &tmp.path().join("embedded"),
        &keys,
        base_now,
        b"plan-v1",
    );

    unsafe {
        // Null handle must fail cleanly across every entry point.
        let (mut p, mut n) = (std::ptr::null(), 99);
        assert!(!exact_delivery_status(std::ptr::null_mut(), &mut p, &mut n));
        assert!(p.is_null() && n == 0);
        assert!(!exact_delivery_open_asset(
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            &mut p,
            &mut n
        ));
        assert!(!exact_delivery_mark_first_pixel(std::ptr::null_mut(), 0));
        assert!(!exact_delivery_mark_healthy(std::ptr::null_mut(), 0));
        assert!(!exact_delivery_mark_abnormal_exit(std::ptr::null_mut(), 0));
        assert!(!exact_delivery_mark_clean_exit(std::ptr::null_mut()));
        assert!(exact_delivery_crash_marker_retain(std::ptr::null_mut()).is_null());
        assert!(!exact_delivery_crash_marker_mark(std::ptr::null(), 0));
        exact_delivery_crash_marker_release(std::ptr::null_mut());
        assert!(!exact_delivery_suspend(std::ptr::null_mut()));
        assert!(!exact_delivery_resume(std::ptr::null_mut()));
        assert!(!exact_delivery_abandon(std::ptr::null_mut()));
        assert!(!exact_delivery_reject_launch(std::ptr::null_mut()));
        assert!(!exact_delivery_report_unhealthy(
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            0,
            &mut p,
            &mut n
        ));
        assert!(!exact_delivery_apply_update(
            std::ptr::null_mut(),
            std::ptr::null(),
            0,
            base_now
        ));
        let mut err_len = 7;
        assert!(exact_delivery_error(std::ptr::null_mut(), &mut err_len).is_null());
        assert_eq!(err_len, 0);
        exact_delivery_close(std::ptr::null_mut());

        // Null pointer + zero length on open_asset / report_unhealthy must not trigger UB.
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        assert!(!exact_delivery_open_asset(
            h,
            std::ptr::null(),
            0,
            &mut p,
            &mut n
        ));
        assert!(!exact_delivery_open_asset(
            h,
            std::ptr::null(),
            4,
            &mut p,
            &mut n
        ));
        assert!(last_error_string(h).contains("null pointer"));
        assert!(exact_delivery_report_unhealthy(
            h,
            std::ptr::null(),
            0,
            0,
            &mut p,
            &mut n
        ));
        assert!(!exact_delivery_report_unhealthy(
            h,
            std::ptr::null(),
            3,
            0,
            &mut p,
            &mut n
        ));
        assert!(last_error_string(h).contains("null pointer"));

        // Zero host clock must be loudly refused.
        let v2 = build_signed_bundle(&keys, 2, base_now + 10, b"plan-v2");
        let v2_json = serde_json::to_vec(&v2).unwrap();
        assert!(!exact_delivery_apply_update(
            h,
            v2_json.as_ptr(),
            v2_json.len(),
            0
        ));
        assert!(last_error_string(h).contains("clock") || last_error_string(h).contains("Clock"));

        // Attacker-supplied bundle.now must be refused by deny_unknown_fields.
        let mut with_now: serde_json::Value = serde_json::to_value(&v2).unwrap();
        with_now["now"] = serde_json::json!(base_now + 10);
        let with_now_bytes = serde_json::to_vec(&with_now).unwrap();
        assert!(!exact_delivery_apply_update(
            h,
            with_now_bytes.as_ptr(),
            with_now_bytes.len(),
            base_now + 10
        ));
        assert!(last_error_string(h).contains("unknown field"));

        exact_delivery_close(h);
    }
}

/// A clock that reads `valid` while the recovery's pin is free and `expired` once it is held:
/// activation pins the recovery while it verifies it, and holds the pin until it commits.
/// `pinned` records that the clock was read with the pin held.
fn recovery_clock(
    pin: &Path,
    valid: u64,
    expired: u64,
    pinned: &Arc<AtomicBool>,
) -> impl FnOnce() -> Option<u64> {
    let (pin, pinned) = (pin.to_path_buf(), pinned.clone());
    move || {
        let held = fs::File::open(&pin).unwrap().try_lock().is_err();
        pinned.store(held, Ordering::SeqCst);
        Some(if held { expired } else { valid })
    }
}

/// Metadata valid when a bridge is entered that expires while activation verifies the
/// recovery is refused, and the healthy release stays selected: both bridges read the clock
/// when activation asks for it, after the recovery is verified.
#[test]
fn metadata_expiring_during_recovery_verification_is_refused_at_activation() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let now = current_unix_secs();
    let cfg = make_config(
        tmp.path(),
        &tmp.path().join("embedded"),
        &keys,
        now - 120,
        b"plan-v1",
    );
    let launch = |expected: u64| unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(status["sequence"], expected);
        h
    };
    // v2 becomes the healthy release a candidate falls back to.
    let v2 = build_signed_bundle(&keys, 2, now - 60, b"plan-v2");
    let v2_json = serde_json::to_vec(&v2).unwrap();
    let pin = tmp
        .path()
        .join("delivery-store/releases")
        .join(encode_hex(sha256(v2.manifest.as_bytes())))
        .join("pin");
    unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        assert!(exact_delivery_apply_update(
            h,
            v2_json.as_ptr(),
            v2_json.len(),
            now
        ));
        exact_delivery_close(h);
    }
    let v3 = build_signed_bundle(&keys, 3, now - 30, b"plan-v3");
    let v3_json = serde_json::to_vec(&v3).unwrap();
    let (valid, expired) = (now - 30 + 3_590, now - 30 + 3_610);
    let pinned = Arc::new(AtomicBool::new(false));
    unsafe {
        let h = launch(2);
        assert!(exact_delivery_mark_first_pixel(h, 1_000));
        assert!(exact_delivery_mark_healthy(h, 31_000));
        // Suspending drops this launch's pin on v2: only activation's recovery pin holds it.
        assert!(exact_delivery_suspend(h));
        let meta_json = serde_json::to_vec(&SignedUpdateMetadata {
            root_chain: v3.root_chain.clone(),
            timestamp: v3.timestamp.clone(),
            targets: v3.targets.clone(),
            manifest: v3.manifest.clone(),
        })
        .unwrap();
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(
            exact_delivery_stage_metadata(
                h,
                meta_json.as_ptr(),
                meta_json.len(),
                now,
                &mut p,
                &mut n
            ),
            "{}",
            last_error_string(h)
        );
        let staged: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        let seq = staged["sequence"].as_u64().unwrap();
        let manifest_sha = staged["manifest_sha256"].as_str().unwrap().to_string();
        for blob in staged["missing_blobs"].as_array().unwrap() {
            let digest = blob["sha256"].as_str().unwrap();
            let file = tmp.path().join(format!("download-{digest}"));
            fs::write(&file, &v3.blobs[digest]).unwrap();
            let path = file.display().to_string();
            assert!(exact_delivery_stage_blob_file(
                h,
                seq,
                manifest_sha.as_ptr(),
                manifest_sha.len(),
                digest.as_ptr(),
                digest.len(),
                path.as_ptr(),
                path.len(),
            ));
        }
        let clock = recovery_clock(&pin, valid, expired, &pinned);
        assert!(!activate_with_clock(
            h,
            seq,
            manifest_sha.as_ptr(),
            manifest_sha.len(),
            clock
        ));
        let streamed = last_error_string(h);
        assert!(streamed.contains("Expired"), "{streamed}");
        assert!(
            pinned.swap(false, Ordering::SeqCst),
            "read with the recovery pinned"
        );

        let clock = recovery_clock(&pin, valid, expired, &pinned);
        assert!(!apply_update_with_clock(
            h,
            v3_json.as_ptr(),
            v3_json.len(),
            now,
            clock
        ));
        let inline = last_error_string(h);
        assert!(inline.contains("Expired"), "{inline}");
        assert!(
            pinned.load(Ordering::SeqCst),
            "read with the recovery pinned"
        );
        exact_delivery_close(h);
    }
    unsafe {
        let h = launch(2);
        assert!(exact_delivery_suspend(h));
        let at_valid = || Some(valid);
        assert!(
            apply_update_with_clock(h, v3_json.as_ptr(), v3_json.len(), now, at_valid),
            "{}",
            last_error_string(h)
        );
        exact_delivery_close(h);
        exact_delivery_close(launch(3));
    }
}

#[test]
fn apple_delivery_c_abi_lifecycle_crash_marker_rollback_and_seeded_refusals() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 120;
    let cfg = make_config(
        tmp.path(),
        &tmp.path().join("embedded"),
        &keys,
        base_now,
        b"plan-v1",
    );

    // 1. Launch embedded -> verify embedded asset -> refuse genuine forged Ed25519 signature -> stage v2 via two-phase streaming.
    unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(status["kind"], "embedded");

        let name = b"app.plan";
        assert!(exact_delivery_open_asset(
            h,
            name.as_ptr(),
            name.len(),
            &mut p,
            &mut n
        ));
        assert_eq!(read_c_bytes(p, n), b"plan-v1");

        // W1 seeded refusal: flip one nibble in the 128-hex Ed25519 signature (keeping key_id intact & recomputing timestamp).
        let valid_v2 = build_signed_bundle(&keys, 2, base_now + 10, b"plan-forged");
        let forged = forge_bundle_signature(&keys, &valid_v2, 2, base_now + 10);
        let forged_json = serde_json::to_vec(&forged).unwrap();
        assert!(
            !exact_delivery_apply_update(h, forged_json.as_ptr(), forged_json.len(), base_now + 10),
            "forged Ed25519 signature must be refused"
        );
        let err = last_error_string(h);
        assert!(
            err.contains("InsufficientSignatures"),
            "expected InsufficientSignatures refusal, got: {err}"
        );

        // Two-phase streaming update for v2: verify bounded metadata first, then stage missing blob, then activate.
        let v2 = build_signed_bundle(&keys, 2, base_now + 20, b"plan-v2");
        let meta = SignedUpdateMetadata {
            root_chain: v2.root_chain.clone(),
            timestamp: v2.timestamp.clone(),
            targets: v2.targets.clone(),
            manifest: v2.manifest.clone(),
        };
        let meta_json = serde_json::to_vec(&meta).unwrap();
        assert!(exact_delivery_stage_metadata(
            h,
            meta_json.as_ptr(),
            meta_json.len(),
            base_now + 20,
            &mut p,
            &mut n
        ));
        let staged: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        let seq = staged["sequence"].as_u64().unwrap();
        let manifest_sha = staged["manifest_sha256"].as_str().unwrap();
        for blob in staged["missing_blobs"].as_array().unwrap() {
            let digest = blob["sha256"].as_str().unwrap();
            let file = tmp.path().join(format!("download-{digest}"));
            let path = file.display().to_string();
            // A truncated download is refused against the signed length; the full file stages.
            fs::write(&file, &v2.blobs[digest][1..]).unwrap();
            let stage = |path: &str| {
                exact_delivery_stage_blob_file(
                    h,
                    seq,
                    manifest_sha.as_ptr(),
                    manifest_sha.len(),
                    digest.as_ptr(),
                    digest.len(),
                    path.as_ptr(),
                    path.len(),
                )
            };
            assert!(!stage(&path), "a truncated blob file must be refused");
            assert!(!stage(""), "an empty blob path must be refused");
            fs::write(&file, &v2.blobs[digest]).unwrap();
            assert!(stage(&path), "{}", last_error_string(h));
        }
        assert!(exact_delivery_activate(
            h,
            seq,
            manifest_sha.as_ptr(),
            manifest_sha.len()
        ));
        assert_eq!(
            exact_delivery_launch_sequence(h),
            0,
            "activation keeps the embedded plan running"
        );
        exact_delivery_close(h);
    }

    // 2. Two armed pre-pixel exits of v2: the first counts as abnormal, so only the host's
    // OsTermination classification of the second keeps v2 from being demoted.
    let launch_v2 = |resume_first: bool| unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(status["kind"], "staged");
        assert_eq!(status["sequence"], 2);
        assert_eq!(exact_delivery_launch_sequence(h), 2);
        if resume_first {
            assert!(exact_delivery_suspend(h));
            assert!(exact_delivery_resume(h));
        }
        exact_delivery_close(h);
        status["boot_id"].as_u64().unwrap()
    };
    launch_v2(true);
    let v2_boot_id = launch_v2(false);

    unsafe {
        let h = exact_delivery_open_with_prior(cfg.as_ptr(), cfg.len(), v2_boot_id);
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(
            status["sequence"], 2,
            "an OS termination of the matching boot must not count toward demotion"
        );
        let name = b"app.plan";
        assert!(exact_delivery_open_asset(
            h,
            name.as_ptr(),
            name.len(),
            &mut p,
            &mut n
        ));
        assert_eq!(read_c_bytes(p, n), b"plan-v2");

        assert!(exact_delivery_mark_first_pixel(h, 1_000));
        assert!(!exact_delivery_mark_healthy(h, 5_000));
        assert!(exact_delivery_mark_healthy(h, 31_000));

        // W1 seeded refusal: downgraded sequence below floor 2 is refused.
        let downgrade = build_signed_bundle(&keys, 1, base_now + 30, b"plan-old");
        let down_json = serde_json::to_vec(&downgrade).unwrap();
        assert!(!exact_delivery_apply_update(
            h,
            down_json.as_ptr(),
            down_json.len(),
            base_now + 30
        ));

        // Stage signed v3.
        let v3 = build_signed_bundle(&keys, 3, base_now + 40, b"plan-v3-bad");
        let v3_json = serde_json::to_vec(&v3).unwrap();
        assert!(exact_delivery_apply_update(
            h,
            v3_json.as_ptr(),
            v3_json.len(),
            base_now + 40
        ));
        exact_delivery_close(h);
    }

    // 3. Two post-first-pixel crashes written through a retained crash-marker handle, from
    // another thread while the session handle is in use and after it is closed, roll back to v2.
    for attempt in 0..2 {
        unsafe {
            let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
            let (mut p, mut n) = (std::ptr::null(), 0);
            assert!(exact_delivery_status(h, &mut p, &mut n));
            let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
            assert_eq!(status["sequence"], 3, "attempt {attempt} launches v3");
            let marker = exact_delivery_crash_marker_retain(h) as usize;
            assert_ne!(marker, 0);
            let writer = thread::spawn(move || {
                (0..200).all(|_| exact_delivery_crash_marker_mark(marker as *const _, 500))
            });
            for _ in 0..200 {
                assert!(exact_delivery_status(h, &mut p, &mut n));
            }
            assert!(
                writer.join().unwrap(),
                "pre-pixel marks write while the session works"
            );
            assert!(exact_delivery_mark_first_pixel(h, 1_000));
            exact_delivery_close(h);
            assert!(
                exact_delivery_crash_marker_mark(marker as *const _, 2_500),
                "a retained marker writes after its session handle is closed"
            );
            exact_delivery_crash_marker_release(marker as *mut _);
        }
    }

    // 4. Third launch automatically rolls back to healthy v2; stage v4 and test report_unhealthy updates live status & asset!
    unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let status: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(status["kind"], "staged");
        assert_eq!(status["sequence"], 2);
        let v4 = build_signed_bundle(&keys, 4, base_now + 50, b"plan-v4");
        let v4_json = serde_json::to_vec(&v4).unwrap();
        assert!(exact_delivery_apply_update(
            h,
            v4_json.as_ptr(),
            v4_json.len(),
            base_now + 50
        ));
        exact_delivery_close(h);
    }

    unsafe {
        let h = exact_delivery_open(cfg.as_ptr(), cfg.len());
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(exact_delivery_mark_first_pixel(h, 1_000));
        assert!(exact_delivery_is_staged(h));
        assert!(exact_delivery_has_boot_attempt(h));
        assert!(!exact_delivery_reject_launch(h));
        let why = b"render-fault";
        assert!(exact_delivery_report_unhealthy(
            h,
            why.as_ptr(),
            why.len(),
            2_000,
            &mut p,
            &mut n
        ));
        let demoted: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(demoted["sequence"], 2);

        // Immediately after demotion, status_json and open_asset must reflect recovered v2!
        assert!(exact_delivery_status(h, &mut p, &mut n));
        let after: serde_json::Value = serde_json::from_slice(read_c_bytes(p, n)).unwrap();
        assert_eq!(after["kind"], "staged");
        assert_eq!(after["sequence"], 2);
        assert!(after["boot_id"].is_null());
        assert!(!exact_delivery_has_boot_attempt(h));
        let name = b"app.plan";
        assert!(exact_delivery_open_asset(
            h,
            name.as_ptr(),
            name.len(),
            &mut p,
            &mut n
        ));
        assert_eq!(read_c_bytes(p, n), b"plan-v2");

        // Second report_unhealthy with active == Staged(_) and boot_id == None must fail with StaleBoot!
        assert!(!exact_delivery_report_unhealthy(
            h,
            why.as_ptr(),
            why.len(),
            2_500,
            &mut p,
            &mut n
        ));
        assert!(last_error_string(h).contains("stale"));
        exact_delivery_close(h);
    }

    // 5. Verify unified author-facing delivery.json bootstrap open works via C ABI.
    let emb_dir = tmp.path().join("unified-emb");
    fs::create_dir_all(&emb_dir).unwrap();
    fs::write(emb_dir.join("hello.plan"), b"unified-plan-v1").unwrap();
    let bootstrap = DeliveryBootstrap {
        domain: DOMAIN.to_string(),
        channel: CHANNEL.to_string(),
        origin: "https://updates.exact.example/update.json".to_string(),
        root_version: 1,
        root_text: build_root(&keys, 1, base_now),
        targets_seq_floor: 0,
        time_floor: base_now,
        target: TARGET.to_string(),
        runtime_abi: 1,
        plan_format: 1,
        schema_version: 1,
        grants: BTreeSet::new(),
        linked_capabilities: BTreeSet::new(),
        min_schema_version: Some(1),
        embedded_bundle_id: Some("apple-unified".to_string()),
    };
    let bs_json = serde_json::to_vec(&bootstrap).unwrap();
    let mut ea = BTreeMap::new();
    ea.insert(
        "hello.plan",
        Blob {
            sha256: sha256(b"unified-plan-v1"),
            bytes: 15,
        },
    );
    let ea_json = serde_json::to_vec(&ea).unwrap();
    let u_store = tmp.path().join("unified-store").display().to_string();
    let u_emb = emb_dir.display().to_string();
    unsafe {
        let h = exact_delivery_open_bootstrap(
            bs_json.as_ptr(),
            bs_json.len(),
            u_store.as_ptr(),
            u_store.len(),
            u_emb.as_ptr(),
            u_emb.len(),
            ea_json.as_ptr(),
            ea_json.len(),
            0,
        );
        let (mut p, mut n) = (std::ptr::null(), 0);
        let name = b"hello.plan";
        assert!(exact_delivery_open_asset(
            h,
            name.as_ptr(),
            name.len(),
            &mut p,
            &mut n
        ));
        assert_eq!(read_c_bytes(p, n), b"unified-plan-v1");
        assert!(exact_delivery_mark_clean_exit(h));
        exact_delivery_close(h);
    }

    // 6. An expired embedded root still launches offline; a forged one refuses with its reason.
    let open = |bootstrap: &DeliveryBootstrap, store: &str| unsafe {
        let json = serde_json::to_vec(bootstrap).unwrap();
        exact_delivery_open_bootstrap(
            json.as_ptr(),
            json.len(),
            store.as_ptr(),
            store.len(),
            u_emb.as_ptr(),
            u_emb.len(),
            ea_json.as_ptr(),
            ea_json.len(),
            0,
        )
    };
    let expired = DeliveryBootstrap {
        root_text: build_root(&keys, 1, base_now - 86_400 * 100),
        time_floor: 0,
        ..bootstrap.clone()
    };
    assert!(DeliveryBootstrap::parse_and_validate(&serde_json::to_vec(&expired).unwrap()).is_err());
    let expired_store = tmp.path().join("expired-store").display().to_string();
    unsafe {
        let h = open(&expired, &expired_store);
        let (mut p, mut n) = (std::ptr::null(), 0);
        let name = b"hello.plan";
        assert!(
            exact_delivery_open_asset(h, name.as_ptr(), name.len(), &mut p, &mut n),
            "an expired embedded root must launch the embedded release: {}",
            last_error_string(h)
        );
        assert_eq!(read_c_bytes(p, n), b"unified-plan-v1");
        exact_delivery_close(h);
    }
    let forged = DeliveryBootstrap {
        root_text: flip_signature_nibble(&bootstrap.root_text),
        ..bootstrap.clone()
    };
    let forged_store = tmp.path().join("forged-store").display().to_string();
    unsafe {
        let h = open(&forged, &forged_store);
        let (mut p, mut n) = (std::ptr::null(), 0);
        assert!(!exact_delivery_status(h, &mut p, &mut n));
        assert!(last_error_string(h).contains("InsufficientSignatures"));
        exact_delivery_close(h);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn swift_delivery_host_streams_bounded_update_refuses_redirects_and_rolls_back() {
    use std::ffi::{c_char, c_void, CString};
    use std::process::Command;

    extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    type SwiftDeliveryVerify = unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        u64,
        *mut u8,
        usize,
    ) -> isize;

    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 120;
    let cfg = make_config(
        tmp.path(),
        &tmp.path().join("embedded"),
        &keys,
        base_now,
        b"swift-v1",
    );
    let v2 = build_signed_bundle(&keys, 2, base_now + 100, b"swift-v2");
    let v2_meta = SignedUpdateMetadata {
        root_chain: v2.root_chain.clone(),
        timestamp: v2.timestamp.clone(),
        targets: v2.targets.clone(),
        manifest: v2.manifest.clone(),
    };
    let mut routes = BTreeMap::new();
    routes.insert(
        "/metadata.json".to_string(),
        (200, serde_json::to_vec(&v2_meta).unwrap(), None),
    );
    for (digest, bytes) in &v2.blobs {
        routes.insert(format!("/blobs/{digest}"), (200, bytes.clone(), None));
    }
    routes.insert(
        "/redirect.json".to_string(),
        (302, Vec::new(), Some("/metadata.json".to_string())),
    );
    let server = MockServer::start(routes);
    let meta_url = format!("{}/metadata.json", server.base_url);
    let redir_url = format!("{}/redirect.json", server.base_url);

    // Genuine Ed25519 signature nibble flip with intact key_id and valid matching timestamp.
    let signed_v3 = build_signed_bundle(&keys, 3, base_now + 110, b"swift-v3");
    let forged = forge_bundle_signature(&keys, &signed_v3, 3, base_now + 110);
    let forged_json = serde_json::to_vec(&forged).unwrap();

    let dir = tmp.path().join("swift-build");
    fs::create_dir_all(&dir).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let header = manifest.join("include/exact_delivery.h");
    let harness = dir.join("Harness.swift");
    let signed_v4 = build_signed_bundle(&keys, 4, base_now + 110, b"swift-v4");
    let updates = [
        signed_v3,
        signed_v4,
        build_signed_bundle(&keys, 5, base_now + 110, b"unlinked"),
        build_release(&keys, 6, base_now + 110, b"linked", Some(b"good")),
        build_release(&keys, 7, base_now + 110, b"unlinked", Some(b"new")),
    ]
    .map(|update| {
        format!(
            "Data(#\"{}\"#.utf8)",
            serde_json::to_string(&update).unwrap()
        )
    });
    fs::write(
        &harness,
        SWIFT_HARNESS.replace("SIGNED_UPDATES", &format!("[{}]", updates.join(", ")))
            + include_str!("../swift/SessionCheck.swift"),
    )
    .unwrap();

    // A seed run names a mutated host (`seeded_swift_host_mutations_are_refused`).
    let swift_host = std::env::var_os(SWIFT_SEED)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| manifest.join("swift/DeliveryHost.swift"));
    // Fail at the C boundary after the store commits a real demotion.
    let source = fs::read_to_string(swift_host).unwrap();
    let swift_host = dir.join("DeliveryHost.swift");
    fs::write(
        &swift_host,
        source.replace("exact_delivery_report_unhealthy(", "reportWithReopenFault("),
    )
    .unwrap();
    let cache = manifest.join("../../target/swift-cache");
    let library = dir.join("delivery_host.dylib");
    let s = |p: &Path| p.display().to_string();
    let out = Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-module-name",
            "ExactDeliveryHostCheck",
            "-Xlinker",
            "-undefined",
            "-Xlinker",
            "dynamic_lookup",
        ])
        .args(["-import-objc-header", &s(&header)])
        .args(["-module-cache-path", &s(&cache), "-o", &s(&library)])
        .args([s(&swift_host), s(&harness)])
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let mut reply = vec![0u8; 64];
    let n = unsafe {
        let handle = dlopen(CString::new(s(&library)).unwrap().as_ptr(), 2);
        assert!(!handle.is_null(), "Swift delivery dylib loads");
        let sym = dlsym(
            handle,
            CString::new("exact_swift_verify_delivery")
                .unwrap()
                .as_ptr(),
        );
        assert!(!sym.is_null(), "Swift delivery entrypoint resolves");
        let verify: SwiftDeliveryVerify = std::mem::transmute(sym);
        verify(
            cfg.as_ptr(),
            cfg.len(),
            meta_url.as_ptr(),
            meta_url.len(),
            redir_url.as_ptr(),
            redir_url.len(),
            forged_json.as_ptr(),
            forged_json.len(),
            base_now + 100,
            reply.as_mut_ptr(),
            reply.len(),
        )
    };
    server.shutdown();
    assert!(n > 0, "Swift DeliveryHost verification failed: {n}");
    assert_eq!(&reply[..n as usize], b"swift-v1");
}

const SWIFT_SEED: &str = "EXACT_DELIVERY_SWIFT_SEED";

/// Each mutation of the Swift host fails the harness above, run as a child so a trap ends only
/// the child: deinit waiting on its own queue, a followed redirect, and a refused plan read
/// that leaves its host attached.
#[cfg(target_os = "macos")]
#[test]
fn seeded_swift_host_mutations_are_refused() {
    use std::os::unix::process::ExitStatusExt;
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = fs::read_to_string(manifest.join("swift/DeliveryHost.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let redirect = "    failure = Self.err(\"delivery fetch refused HTTP redirect (\\(response.statusCode))\")\n    completionHandler(nil)\n    task.cancel()\n";
    for (name, from, to, refused) in [
        (
            "deinit_waits_on_its_queue",
            "  deinit {\n",
            "  deinit {\n    close()\n",
            None,
        ),
        (
            "follows_redirects",
            redirect,
            "    completionHandler(request)\n",
            Some(-23),
        ),
        (
            "refused_plan_stays_attached",
            "      detach(from: owner)\n      return nil\n    }\n  }\n\n  public func statusJSON",
            "      return nil\n    }\n  }\n\n  public func statusJSON",
            Some(-6),
        ),
        (
            "origin_host_stays_with_the_startup",
            "    attach(nil, to: owner)\n    attach(host, to: view)\n",
            "    attach(host, to: view)\n",
            Some(-10),
        ),
        (
            "latches_first_pixel_on_failure",
            "        self.firstPixelRequested = false\n        self.reportError(Self.lastErr(h))\n",
            "        self.reportError(Self.lastErr(h))\n",
            Some(-52),
        ),
        (
            "skips_demotion_on_reopen_failure",
            "if demoted { onDemoted?(result) }",
            "if demoted && !result.isEmpty { onDemoted?(result) }",
            Some(-56),
        ),
    ] {
        assert_eq!(
            source.matches(from).count(),
            1,
            "{name}: anchor the seed once"
        );
        let path = tmp.path().join(format!("{name}.swift"));
        fs::write(&path, source.replacen(from, to, 1)).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "swift_delivery_host_streams_bounded_update_refuses_redirects_and_rolls_back",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(SWIFT_SEED, &path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(
            text.contains("running 1 test"),
            "{name}: run the harness\n{text}"
        );
        match refused {
            None => assert_eq!(out.status.signal(), Some(5), "{name}: trap\n{text}"),
            Some(code) => assert!(
                text.contains(&format!("verification failed: {code}")),
                "{name}: refuse with {code}\n{text}"
            ),
        }
    }
}

/// Drives the Swift host through the C ABI: forged and redirected updates refused, the
/// post-first-pixel origin check streaming v2, a failed plan read falling back, deinit on the
/// host's own queue, and two crash marks (one through a handle retained past close) rolling back.
const SWIFT_HARNESS: &str = r#"import Foundation

// A refused constructor returns a session carrying the diagnostic.
func createAppSession(_ bytes: UnsafePointer<UInt8>?, _ count: Int, _ id: UInt64,
  _ width: Float, _ height: Float, _ font: Float, _ open: Bool) -> Data? {
  precondition(!open)
  return Data(bytes: bytes!, count: count)
}
func exact_session_error(_ plan: Data, _ count: Int) -> String {
  plan == Data("unlinked".utf8) ? "evaluator.body-unlinked" : ""
}
func stringBytes(_ read: (Int) -> String) -> String { read(0) }
func exact_session_free(_ session: Data) {}

final class Box: @unchecked Sendable {
  var sequence: UInt64 = 0
  var host: DeliveryHost?
}

func reportWithReopenFault(
  _ h: UnsafeMutableRawPointer, _ reason: UnsafePointer<UInt8>?, _ count: Int,
  _ time: UInt64, _ bytes: UnsafeMutablePointer<UnsafePointer<UInt8>?>, _ length: UnsafeMutablePointer<Int>
) -> Bool {
  let ok = exact_delivery_report_unhealthy(h, reason, count, time, bytes, length)
  let message = String(decoding: UnsafeBufferPointer(start: reason, count: count), as: UTF8.self)
  return ok && message != "failed reopen"
}

@_cdecl("exact_swift_verify_delivery")
public func exactSwiftVerifyDelivery(
  _ cfgPtr: UnsafePointer<UInt8>, _ cfgLen: Int,
  _ urlPtr: UnsafePointer<UInt8>, _ urlLen: Int,
  _ redirPtr: UnsafePointer<UInt8>, _ redirLen: Int,
  _ forgedPtr: UnsafePointer<UInt8>, _ forgedLen: Int,
  _ nowSec: UInt64,
  _ outPtr: UnsafeMutablePointer<UInt8>, _ outCap: Int
) -> Int {
  let cfg = Data(bytes: cfgPtr, count: cfgLen)
  let urlStr = String(decoding: UnsafeBufferPointer(start: urlPtr, count: urlLen), as: UTF8.self)
  let redirStr = String(decoding: UnsafeBufferPointer(start: redirPtr, count: redirLen), as: UTF8.self)
  let forged = Data(bytes: forgedPtr, count: forgedLen)
  guard let url = URL(string: urlStr), let redir = URL(string: redirStr),
    let host1 = try? DeliveryHost(configJSON: cfg, origin: url)
  else { return -1 }
  do { try host1.applyUpdate(bundleJSON: forged, nowUnixSeconds: nowSec); host1.close(); return -2 } catch {
    if !error.localizedDescription.contains("InsufficientSignatures") { host1.close(); return -22 }
  }
  do { _ = try host1.fetchAndApplyUpdateSync(from: redir, nowUnixSeconds: nowSec); host1.close(); return -23 } catch {}
  // First pixel starts one background check of the configured origin, which streams v2.
  let box = Box()
  let updated = DispatchSemaphore(value: 0)
  host1.onUpdate = { result in
    if case .success(let sequence) = result { box.sequence = sequence }
    updated.signal()
  }
  host1.notifyFirstPixelAndScheduleHealth()
  host1.notifyFirstPixelAndScheduleHealth()
  guard updated.wait(timeout: .now() + 20) == .success, box.sequence == 2 else { host1.close(); return -3 }
  host1.close()
  // An origin start reads the active release's plan from a file before any view exists, and
  // the view it mounts takes the host, reports first pixel and exits cleanly.
  let startup = NSObject()
  let mounted = NSObject()
  guard
    let originPlan = DeliveryHost.originPlanPath(
      attachedTo: startup, name: "app.plan", open: { try? DeliveryHost(configJSON: cfg) }),
    (try? String(contentsOfFile: originPlan, encoding: .utf8)) == "swift-v2",
    let started = DeliveryHost.attached(to: startup)
  else { return -9 }
  DeliveryHost.transfer(from: startup, to: mounted)
  guard DeliveryHost.attached(to: startup) == nil, DeliveryHost.attached(to: mounted) === started,
    (try? started.markFirstPixel(nowMs: 100)) != nil, (try? started.markCleanExit()) != nil
  else { return -10 }
  DeliveryHost.detach(from: mounted)
  // A refused plan read abandons, closes and detaches the view's host; the app runs its embedded plan.
  let view = NSObject()
  DeliveryHost.attach(try? DeliveryHost(configJSON: cfg), to: view)
  guard DeliveryHost.attached(to: view) != nil,
    DeliveryHost.loadPlan(attachedTo: view, name: "absent.plan") == nil,
    DeliveryHost.attached(to: view) == nil
  else { return -6 }
  // A transient failure in `notifyFirstPixelAndScheduleHealth` (e.g. while suspended) must NOT
  // latch `firstPixelRequested` forever: once resumed, a subsequent call marks first pixel.
  if let retryHost = try? DeliveryHost(configJSON: cfg) {
    let failed = DispatchSemaphore(value: 0)
    retryHost.onError = { _ in failed.signal() }
    guard (try? retryHost.suspend()) != nil else { retryHost.close(); return -49 }
    retryHost.notifyFirstPixelAndScheduleHealth()
    guard failed.wait(timeout: .now() + 5) == .success else { retryHost.close(); return -50 }
    retryHost.onError = nil
    guard (try? retryHost.resume()) != nil else { retryHost.close(); return -51 }
    retryHost.notifyFirstPixelAndScheduleHealth()
    guard let statusData = try? retryHost.statusJSON(),
      let statusObj = try? JSONSerialization.jsonObject(with: statusData) as? [String: Any],
      statusObj["first_pixel_ms"] is NSNumber
    else { retryHost.close(); return -52 }
    _ = try? retryHost.markCleanExit()
    retryHost.close()
  } else { return -53 }
  // Releasing the last reference from a block on the host's own queue must not wait on it.
  let released = DispatchSemaphore(value: 0)
  // Only `box` and that block hold the host, so the block's end runs deinit on the queue.
  box.host = try? DeliveryHost(configJSON: cfg)
  guard (try? box.host?.suspend()) != nil else { return -7 }
  box.host?.onError = { _ in
    box.host = nil
    released.signal()
  }
  box.host?.notifyFirstPixelAndScheduleHealth()
  guard released.wait(timeout: .now() + 5) == .success else { return -8 }
  Thread.sleep(forTimeInterval: 0.2)
  // Two post-first-pixel crashes, the second written after close through a retained handle.
  for attempt in 0..<2 {
    guard let h = try? DeliveryHost(configJSON: cfg),
      let asset = try? h.openAsset("app.plan"),
      String(decoding: asset, as: UTF8.self) == "swift-v2",
      (try? h.markFirstPixel(nowMs: 100)) != nil
    else { return -4 }
    if attempt == 0 {
      guard h.markCrashMarker(nowMs: 200), (try? h.abandon()) != nil else { h.close(); return -44 }
      h.close()
    } else {
      guard let handle = h.retainCrashMarker() else { h.close(); return -45 }
      h.close()
      let marked = DeliveryHost.markCrashMarker(handle, nowMs: 200)
      DeliveryHost.releaseCrashMarker(handle)
      guard marked else { return -46 }
    }
  }
  // Atomic pair read: missing `app.ibc` in the active generation fails closed, abandons, and detaches.
  if let missingIbcHost = try? DeliveryHost(configJSON: cfg) {
    let pairOwner = NSObject()
    DeliveryHost.attach(missingIbcHost, to: pairOwner)
    guard DeliveryHost.loadPlanAndAsset(attachedTo: pairOwner, planName: "app.plan", assetName: "app.ibc") == nil,
      DeliveryHost.attached(to: pairOwner) == nil
    else { return -47 }
  } else { return -48 }
  guard let recovered = try? DeliveryHost(configJSON: cfg),
    let finalAsset = try? recovered.openAsset("app.plan"),
    finalAsset.count <= outCap
  else { return -5 }
  recovered.close()
  let updates: [Data] = SIGNED_UPDATES
  for (reason, update) in zip(["rollback", "failed reopen"], updates) {
    guard let host = try? DeliveryHost(configJSON: cfg),
      (try? host.applyUpdate(bundleJSON: update, nowUnixSeconds: nowSec + 10)) != nil
    else { return -54 }
    host.close()
    guard let release = try? DeliveryHost(configJSON: cfg) else { return -55 }
    defer { release.close() }
    var demotions: [Data] = []
    release.onDemoted = { demotions.append($0) }
    guard (try? release.reportUnhealthy("too early", nowMs: 100)) == nil, demotions.isEmpty,
      (try? release.markFirstPixel(nowMs: 200)) != nil
    else { return -56 }
    let result = try? release.reportUnhealthy(reason, nowMs: 300)
    if reason == "rollback" {
      guard let result, !result.isEmpty, demotions == [result] else { return -57 }
    } else {
      guard result == nil, demotions == [Data()] else { return -56 }
    }
  }
  // A constructor refusal must switch both files before either reaches a window.
  for (index, update) in updates.dropFirst(2).enumerated() {
    guard let host = try? DeliveryHost(configJSON: cfg),
      (try? host.applyUpdate(bundleJSON: update, nowUnixSeconds: nowSec + 10)) != nil
    else { return -58 }
    host.close()
    let owner = NSObject()
    guard let candidate = try? DeliveryHost(configJSON: cfg) else { return -59 }
    DeliveryHost.attach(candidate, to: owner)
    defer { DeliveryHost.detach(from: owner) }
    if index == 0 {
      guard DeliveryHost.loadPlan(attachedTo: owner, name: "app.plan") == finalAsset,
        DeliveryHost.attached(to: owner) === candidate
      else { return -63 }
      continue
    }
    guard let pair = DeliveryHost.loadPlanAndAsset(
      attachedTo: owner, planName: "app.plan", assetName: "app.ibc"),
      pair.plan == Data("linked".utf8), pair.asset == Data("good".utf8)
    else { return -60 }
    if index == 1 {
      guard (try? candidate.markFirstPixel(nowMs: 1)) != nil,
        (try? candidate.markHealthy(nowMs: 30001)) != nil else { return -61 }
    } else {
      guard (try? candidate.applyUpdate(bundleJSON: update, nowUnixSeconds: nowSec + 10)) == nil
      else { return -62 }
    }
  }
  finalAsset.copyBytes(to: outPtr, count: finalAsset.count)
  return finalAsset.count
}
"#;
