use exact_static_web::{build, check, Build};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DOMAIN: &str = "app.exact.web";
const CHANNEL: &str = "prod";
const TARGET: &str = "web-static";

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
            root: mk(51),
            targets: mk(52),
            timestamp: mk(53),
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
    hex_bytes(&sha256(pair.public_key().as_ref()))
}

fn sign_envelope(payload: &str, signer: &Ed25519KeyPair) -> String {
    let sig = signer.sign(payload.as_bytes());
    format!(
        "{payload}\n---\nsig {} {}\n",
        key_id(signer),
        hex_bytes(sig.as_ref())
    )
}

/// Keeps the 64-hex `key_id` intact and flips one hex nibble inside the 128-hex signature.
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
    let targets_sha = hex_bytes(&sha256(targets.as_bytes()));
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
    payload: &[u8],
) -> serde_json::Value {
    let digest = sha256(payload);
    let digest_hex = hex_bytes(&digest);
    let manifest = serde_json::json!({
        "target": TARGET,
        "runtime_abi": 1,
        "plan_format": 1,
        "grants": [],
        "linked_capabilities": [],
        "schema": { "min_read": 1, "max_read": 2, "writes": 1 },
        "assets": {
            "app.html": { "sha256": digest_hex, "bytes": payload.len() }
        }
    });
    let manifest_text = serde_json::to_string(&manifest).unwrap();
    let manifest_sha = hex_bytes(&sha256(manifest_text.as_bytes()));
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
    let mut blobs = BTreeMap::new();
    blobs.insert(digest_hex, payload.to_vec());
    serde_json::json!({
        "root_chain": [],
        "timestamp": timestamp,
        "targets": targets,
        "manifest": manifest_text,
        "blobs": blobs,
    })
}

fn root_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn check_resource_after_viewport(provider: &str, check: impl Fn(&[exact_diag::Diagnostic])) {
    let source = r#"type Window = { width: number }
type Delivery = { seq: number }
component App:
  resource viewport = exactViewport() as shape Window
  resource installed = exactDelivery() as shape Delivery
  view:
    text `Width ${viewport.width}, bundle ${installed.seq}`
"#
    .replace("exactDelivery", provider);
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Test","app":{"id":"exact.test","name":"Test"}}"#,
    )
    .unwrap();
    for development in [false, true] {
        let options = Build {
            app: app.clone(),
            out: temp.path().join("site"),
            development,
            fragment: None,
        };
        let result = build(&options);
        check(&result.findings);
        assert!(!options.out.exists());
    }
}

#[test]
fn live_web_refuses_exact_delivery_at_its_declaration() {
    check_resource_after_viewport("exactDelivery", |findings| {
        assert_eq!(findings.len(), 1, "{findings:?}");
        let finding = &findings[0];
        assert_eq!(finding.id, "web.static-required");
        assert!(finding.message.contains("exactDelivery()"));
        assert!(finding.message.contains("installed"));
        assert!(finding.fixes[0].title.contains("Remove `installed`"));
        let range = finding.range.as_ref().unwrap();
        assert_eq!(range.file, "app/app.contract");
        assert_eq!(range.line, 5);
    });
}

#[test]
fn a_missing_provider_names_its_own_resource_after_viewport() {
    check_resource_after_viewport("exactActivities", |findings| {
        let finding = findings
            .iter()
            .find(|f| f.message.contains("needs a resource answer or refresh"))
            .unwrap_or_else(|| panic!("{findings:?}"));
        assert!(
            finding.message.contains("Declaration installed"),
            "{finding:?}"
        );
        assert_eq!(finding.range.as_ref().unwrap().line, 5);
    });
}

#[test]
fn hello_without_delivery_config_emits_zero_delivery_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("hello-site");
    let env = build(&Build {
        app: root_dir().join("apps/hello"),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "hello build failed: {}", env.text);
    assert!(!out.join("delivery.json").exists());
    assert!(!out.join("delivery.js").exists());
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(!html.contains("delivery.js"));
    assert!(!html.contains("data-exact-delivery"));
}

fn delivery_vectors(dir: &Path) -> (std::path::PathBuf, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 120;
    let root_text = build_root(&keys, 1, base_now);

    // 1. Opt into web delivery on notes (which emits nested routes/0.html + index.html + 404.html).
    let app_dir = dir.join("app");
    fs::create_dir_all(&app_dir).unwrap();
    for entry in fs::read_dir(root_dir().join("apps/notes")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), app_dir.join(entry.file_name())).unwrap();
        }
    }

    let plain_out = dir.join("plain-site");
    let plain_env = build(&Build {
        app: app_dir.clone(),
        out: plain_out,
        development: false,
        fragment: None,
    });
    assert_eq!(
        plain_env.exit_code, 0,
        "plain build failed: {}",
        plain_env.text
    );
    let plain_hash = plain_env.receipt.input["inputs_sha256"]
        .as_str()
        .unwrap()
        .to_string();

    let bootstrap = serde_json::json!({
        "domain": DOMAIN,
        "channel": CHANNEL,
        "origin": "http://127.0.0.1:1/update.json",
        "root_version": 1,
        "root_text": root_text,
        "targets_seq_floor": 0,
        "time_floor": base_now,
        "target": TARGET,
        "runtime_abi": 1,
        "plan_format": 1,
        "schema_version": 1,
    });
    fs::write(
        app_dir.join("delivery.json"),
        serde_json::to_vec(&bootstrap).unwrap(),
    )
    .unwrap();

    // Fragment builds must skip delivery attachment completely.
    let frag_out = dir.join("frag-site");
    let frag_env = build(&Build {
        app: app_dir.clone(),
        out: frag_out.clone(),
        development: false,
        fragment: Some("mount".into()),
    });
    assert_eq!(
        frag_env.exit_code, 0,
        "fragment build failed: {}",
        frag_env.text
    );
    assert!(!frag_out.join("delivery.json").exists());
    assert!(!frag_out.join("delivery.js").exists());

    let out = dir.join("site");
    let env = build(&Build {
        app: app_dir.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env.exit_code, 0,
        "opt-in delivery build failed: {}",
        env.text
    );
    assert_ne!(
        env.receipt.input["inputs_sha256"].as_str().unwrap(),
        plain_hash,
        "delivery.json must contribute to inputs_sha256"
    );
    assert!(out.join("delivery.json").is_file());
    assert!(out.join("delivery.js").is_file());
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains(r#"src="./delivery.js" data-exact-delivery="./delivery.json""#));
    // Nested route HTML must use depth-appropriate relative paths (`../delivery.js`).
    let nested = fs::read_to_string(out.join("routes/1.html")).unwrap();
    assert!(
        nested.contains(r#"src="../delivery.js" data-exact-delivery="../delivery.json""#),
        "nested route missing ../delivery.js tag"
    );

    // 2. Forged root self-signature in delivery.json must fail BOTH `check()` AND `build()`!
    let bad_app = dir.join("bad-app");
    fs::create_dir_all(&bad_app).unwrap();
    for name in ["app.json", "app.contract"] {
        let src = root_dir().join("apps/hello").join(name);
        if src.is_file() {
            fs::copy(&src, bad_app.join(name)).unwrap();
        }
    }
    let mut forged_boot = bootstrap.clone();
    forged_boot["root_text"] = serde_json::json!(flip_signature_nibble(&root_text));
    fs::write(
        bad_app.join("delivery.json"),
        serde_json::to_vec(&forged_boot).unwrap(),
    )
    .unwrap();
    let check_diags = check(&Build {
        app: bad_app.clone(),
        out: dir.join("bad-check"),
        development: false,
        fragment: None,
    });
    assert!(
        !check_diags.is_empty(),
        "exact_static_web::check() must catch forged delivery.json root signature"
    );
    let bad_env = build(&Build {
        app: bad_app,
        out: dir.join("bad-site"),
        development: false,
        fragment: None,
    });
    assert_ne!(
        bad_env.exit_code, 0,
        "forged delivery.json root must refuse build"
    );

    // 3. Spin up a non-blocking loopback HTTP server and run web/tests/delivery.test.mjs in bun.
    let v2 = build_signed_bundle(&keys, 2, base_now + 20, b"<h1>web-v2</h1>");
    let v3 = build_signed_bundle(&keys, 3, base_now + 40, b"<h1>web-v3-stale</h1>");
    let v5 = build_signed_bundle(&keys, 5, base_now + 70, b"<h1>web-v5-bad</h1>");
    let downgrade = build_signed_bundle(&keys, 1, base_now + 50, b"<h1>old</h1>");

    // Genuine Ed25519 signature nibble flip (key_id intact, matching timestamp recomputed).
    let raw_forged = build_signed_bundle(&keys, 2, base_now + 15, b"<h1>forged</h1>");
    let forged_targets = flip_signature_nibble(raw_forged["targets"].as_str().unwrap());
    let mut forged = raw_forged.clone();
    forged["targets"] = serde_json::json!(forged_targets);
    forged["timestamp"] =
        serde_json::json!(build_timestamp(&keys, 2, base_now + 15, &forged_targets));

    // Sequence 4 authenticates trust floor 4 then fails blob verification -> sequence 3 must then be REFUSED!
    let mut bad_blob = build_signed_bundle(&keys, 4, base_now + 60, b"<h1>v4</h1>");
    if let Some(obj) = bad_blob["blobs"].as_object_mut() {
        for (_, v) in obj.iter_mut() {
            *v = serde_json::json!(b"<h1>tampered</h1>".to_vec());
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let v2_bytes = serde_json::to_vec(&v2).unwrap();
    let v5_bytes = serde_json::to_vec(&v5).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let server = thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut req = [0u8; 1024];
                    let n = stream.read(&mut req).unwrap_or(0);
                    let line = std::str::from_utf8(&req[..n]).unwrap_or("");
                    let body = if line.contains("GET /v5.json") {
                        &v5_bytes
                    } else {
                        &v2_bytes
                    };
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(body);
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let vectors_path = dir.join("vectors.json");
    let vectors = serde_json::json!({
        "modulePath": out.join("delivery.js"),
        "bootstrap": bootstrap,
        "nowSec": base_now + 100,
        "v2Url": format!("http://{addr}/v2.json"),
        "v5Url": format!("http://{addr}/v5.json"),
        "v3Stale": v3,
        "forged": forged,
        "downgrade": downgrade,
        "badBlob": bad_blob,
    });
    fs::write(&vectors_path, serde_json::to_vec(&vectors).unwrap()).unwrap();
    (vectors_path, stop, server)
}

#[test]
fn opt_in_web_delivery_integrates_into_prepare_and_passes_webcrypto_rollback_suite() {
    let tmp = tempfile::tempdir().unwrap();
    let (vectors, stop, server) = delivery_vectors(tmp.path());
    let result = Command::new("bun")
        .args(["test", "web/tests/delivery.test.mjs"])
        .current_dir(root_dir())
        .env("EXACT_WEB_DELIVERY_VECTORS", &vectors)
        .output();
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    let status = result.expect("bun test runs");
    assert!(
        status.status.success(),
        "bun web delivery suite failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&status.stdout),
        String::from_utf8_lossy(&status.stderr)
    );
}

/// Each seed mutates one behaviour of `delivery.js`; the bun test it names must fail.
const SEEDS: &[(&str, &[(&str, &str)], &str)] = &[
    (
        "ambiguous storage key",
        &[
            ("return `exact.delivery.v2:${JSON.stringify([domain, channel])}`;", "return `exact.delivery.v2:${domain}:${channel}`;"),
        ],
        "storage key encodes",
    ),
    (
        "equal-sequence unpinned floor accepted",
        &[
            ("if (initialized && seq === st.targetsSeqFloor && st.targetsSha256 !== targetsSha) {", "if (initialized && seq === st.targetsSeqFloor && st.targetsSha256 && st.targetsSha256 !== targetsSha) {"),
        ],
        "equal targets sequence",
    ),
    (
        "targets commit optional",
        &[
            ("    field(key) {\n      if (i >= lines.length)", "    field(key) {\n      if (key === 'commit' && !lines[i]?.startsWith('commit ')) return 'c';\n      if (i >= lines.length)"),
        ],
        "fixed order",
    ),
    (
        "old tab: no pending clear, no epoch check",
        &[
            ("  st.activationEpoch += 1;\n  st.pending = null;\n", "  st.activationEpoch += 1;\n"),
            ("    if (p.activationEpoch !== currentLaunch.activationEpoch) return null;\n    if (st.activationEpoch !== currentLaunch.activationEpoch) return null;\n", ""),
        ],
        "old tab",
    ),
    (
        "cached blob trusted by presence",
        &[
            ("if (await storedBlobIntact(st.blobs[digestHex], digestHex, bytesLen)) continue;", "if (st.blobs[digestHex] !== undefined) continue;"),
        ],
        "cached blob",
    ),
    (
        "no expiry re-check at activation",
        &[
            ("          checkClock(activateNow, current.timeFloor, root.issuedAt, root.expiresAt, 'root');\n          checkClock(activateNow, current.timeFloor, targets.issuedAt, targets.expiresAt, 'targets');\n          if (ts) checkClock(activateNow, current.timeFloor, ts.issuedAt, ts.expiresAt, 'timestamp');\n", ""),
        ],
        "re-checks every signed expiry",
    ),
    (
        "no root snapshot at activation",
        &[
            ("        checkTrustSnapshot(current, root, rootText);\n        if (ts && (", "        if (ts && ("),
        ],
        "rotated away",
    ),
    (
        "markCleanExit closes crashed attempt",
        &[
            ("        if (p.stage !== 'post_first_pixel' || p.crashed) return false;\n        p.stage = 'closed';", "        p.stage = 'closed';"),
        ],
        "page hidden",
    ),
    (
        "evicted cache trusted",
        &[
            ("        if (st.active && !(await cachedBlobsHeld(st, st.active)) && !(await demoteActive(st, null))) {", "        if (false) {"),
        ],
        "cached blobs are gone",
    ),
    (
        "blobs inline beside CacheStorage",
        &[
            ("  const openedBlobs = cacheBlobs(bootstrap.domain, bootstrap.channel);", "  const openedBlobs = Promise.resolve(null);"),
        ],
        "kept in CacheStorage",
    ),
    (
        "collection ignores live-tab pins",
        &[
            ("    keepReleases.add(pin.manifest_sha256);\n", ""),
        ],
        "blob collection",
    ),
    (
        "upgrade resets timestamp floor",
        &[
            ("      st.rootText = bootstrap.root_text;\n      st.timestampFloorKeys", "      st.rootText = bootstrap.root_text;\n      st.timestampSeqFloor = 0;\n      st.timestampSha256 = null;\n      st.timestampFloorKeys"),
        ],
        "timestamp floor resets",
    ),
    (
        "migration without recovery",
        &[
            ("    const current = st.persistedSchema;\n    checkCandidateSchema(bootstrap, schema, current);\n", "    if (st.active) return st.stable ? st.active : st.fallback;\n    const current = st.persistedSchema;\n    checkCandidateSchema(bootstrap, schema, current);\n"),
        ],
        "schema migration",
    ),
    (
        "short blob body accepted",
        &[
            ("  if (exact && total !== maxBytes) throw new Error('delivery response shorter than the signed length');\n", ""),
        ],
        "one buffer of its signed length",
    ),
    (
        "page boot arms staged attempt",
        &[
            ("    launched = await client.launch({ renders: false });\n  } catch (error) {", "    launched = await client.launch();\n  } catch (error) {"),
        ],
        "page boot runs its embedded build",
    ),
    (
        "one digest two lengths accepted",
        &[
            ("    if (lengths.has(digest) && lengths.get(digest) !== blob.bytes) {", "    if (false) {"),
        ],
        "two lengths",
    ),
    (
        "writers not serialized",
        &[
            ("const locked = (fn) => lock(stateLock, fn);", "const locked = (fn) => fn();"),
        ],
        "cannot overwrite the root",
    ),
    (
        "recovery trusted by presence",
        &[
            ("if (!(await storedBlobIntact(st.blobs[digest], digest, blob.bytes))) return false;", "if (st.blobs[digest] === undefined) return false;"),
        ],
        "verified by digest and length",
    ),
    (
        "wire length trusted under content encoding",
        &[
            ("const lenHeader = wireKnown ? resp.headers?.get('content-length') : null;", "const lenHeader = resp.headers?.get('content-length');"),
        ],
        "content-encoded body",
    ),
    (
        "cross-origin wire length trusted",
        &[
            ("(encoding === '' && resp.type !== 'cors')", "encoding === ''"),
        ],
        "cross-origin body",
    ),
    (
        "clock read before recovery verification",
        &[
            ("        const fresh = () => {\n          const activateNow = nowSec();\n", "        const fresh = () => {\n"),
            ("        const result = { sequence: seq, manifest_sha256: manifestSha };\n", "        const activateNow = nowSec();\n        const result = { sequence: seq, manifest_sha256: manifestSha };\n"),
        ],
        "expires while the recovery is verified",
    ),
    (
        "manifest read again after blob fetch",
        &[
            ("current.releases[manifestSha] = manifestText;", "current.releases[manifestSha] = bundle.manifest;"),
        ],
        "manifest text verified",
    ),
    (
        "binary upgrade unions disjoint timestamp keys",
        &[
            ("st.timestampFloorKeys = chainFloorKeys(st, timestampKeyIds(bootstrap.root_text));", "st.timestampFloorKeys = unionKeys(st.timestampFloorKeys ?? [], timestampKeyIds(bootstrap.root_text));"),
        ],
        "timestamp floor resets",
    ),
    (
        "back-forward cache page unpins",
        &[
            ("      if (event?.persisted) return;\n", ""),
        ],
        "back-forward cache",
    ),
    (
        "clock checked before the cache writes",
        &[
            ("      if (blobStore && cached.length) await blobStore.put(cached);\n      const serialized = JSON.stringify(st);\n      check();\n", "      check();\n      if (blobStore && cached.length) await blobStore.put(cached);\n      const serialized = JSON.stringify(st);\n"),
        ],
        "carries the clock past expiry",
    ),
    (
        "clock checked before JSON serialization",
        &[
            ("      const serialized = JSON.stringify(st);\n      check();\n", "      check();\n      const serialized = JSON.stringify(st);\n"),
        ],
        "rechecked after JSON serialization",
    ),
    (
        "a cache that refuses to open is used",
        &[
            ("  let cache;\n  try {\n    cache = await caches.open(name);\n  } catch {\n    return null;\n  }\n", "  const cache = await caches.open(name);\n"),
        ],
        "refuses to open",
    ),
    (
        "uncommitted blobs left in the cache",
        &[
            ("          await blobStore.sweep(cachedIn(raw ? JSON.parse(raw).blobs : {}));\n", ""),
        ],
        "fails before the commit",
    ),
    (
        "a failed sweep fails a committed activation",
        &[
            ("    await blobStore?.sweep(cachedIn(st.blobs)).catch(() => {});\n", "    await blobStore?.sweep(cachedIn(st.blobs));\n"),
        ],
        "fails after the commit",
    ),
    (
        "evicted migrated release not fetched again",
        &[
            ("    if (!error?.evicted || !bootstrap.origin) throw error;\n", "    throw error;\n"),
        ],
        "fetches it from the origin again",
    ),
    (
        "collection drops pins of open sessions",
        &[
            ("if (live && tab !== self && !live.has(tab)) {", "if (tab !== self) {"),
        ],
        "blob collection",
    ),
];

fn run_suite(module: &Path, filter: Option<&str>) -> (bool, String) {
    let mut cmd = Command::new("bun");
    cmd.args(["test", "web/tests/delivery.test.mjs"]);
    if let Some(filter) = filter {
        cmd.args(["-t", filter]);
    }
    let out = cmd
        .current_dir(root_dir())
        .env("EXACT_WEB_DELIVERY_MODULE", module)
        .env_remove("EXACT_WEB_DELIVERY_VECTORS")
        .output()
        .expect("bun test runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

#[test]
fn seeded_web_delivery_mutations_are_refused() {
    let source = fs::read_to_string(root_dir().join("web/src/delivery.js")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let control = tmp.path().join("control.js");
    fs::write(&control, &source).unwrap();
    let (passed, text) = run_suite(&control, None);
    assert!(passed, "the unmutated copy must pass the suite:\n{text}");
    let mut failures = Vec::new();
    for (index, (name, edits, filter)) in SEEDS.iter().enumerate() {
        let mut text = source.clone();
        for (from, to) in edits.iter() {
            assert_eq!(
                text.matches(from).count(),
                1,
                "seed {name:?}: its anchor must match delivery.js exactly once: {from:?}"
            );
            text = text.replacen(from, to, 1);
        }
        let path = tmp.path().join(format!("seed-{index}.js"));
        fs::write(&path, text).unwrap();
        let (passed, output) = run_suite(&path, Some(filter));
        // The named test itself must fail; a module that cannot load fails no named test.
        let refused = !passed
            && output
                .lines()
                .any(|line| line.starts_with("(fail)") && line.contains(filter));
        if !refused {
            failures.push(format!(
                "seed {name:?} was not refused by {filter:?}:\n{output}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Builds plain Hello into `dir/plain` and Hello with a `delivery.json` naming a loopback origin
/// on `port` into `dir/site`, and returns both directories.
fn plain_and_delivered(
    dir: &Path,
    keys: &Keys,
    base_now: u64,
    port: u16,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let app = dir.join("app");
    fs::create_dir_all(&app).unwrap();
    for name in ["app.json", "app.contract"] {
        fs::copy(root_dir().join("apps/hello").join(name), app.join(name)).unwrap();
    }
    let built = |out: &Path| {
        let env = build(&Build {
            app: app.clone(),
            out: out.to_path_buf(),
            development: false,
            fragment: None,
        });
        assert_eq!(env.exit_code, 0, "build failed: {}", env.text);
    };
    let plain = dir.join("plain");
    built(&plain);
    let bootstrap = serde_json::json!({
        "domain": DOMAIN, "channel": CHANNEL, "root_version": 1,
        "origin": format!("http://127.0.0.1:{port}/update/metadata.json"),
        "root_text": build_root(keys, 1, base_now), "time_floor": base_now,
        "target": TARGET, "runtime_abi": 1, "plan_format": 1, "schema_version": 1,
    });
    fs::write(app.join("delivery.json"), bootstrap.to_string()).unwrap();
    let site = dir.join("site");
    built(&site);
    (plain, site)
}

/// Builds Hello opted into delivery for a loopback origin on a free port, beside plain Hello,
/// and writes the browser suite's vectors: the site, the port, four signed releases and their
/// blobs. Plain Hello's files equal the delivered site's with the delivery files and the one
/// script tag removed (P9).
fn browser_vectors(dir: &Path) -> std::path::PathBuf {
    let keys = Keys::generate();
    let base_now = current_unix_secs() - 120;
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (plain, site) = plain_and_delivered(dir, &keys, base_now, port);
    p9_plain_equals_delivered_without_delivery(&plain, &site);

    let release = |bundle: serde_json::Value| {
        let mut metadata = bundle.clone();
        let blobs = metadata.as_object_mut().unwrap().remove("blobs").unwrap();
        let (digest, bytes) = blobs.as_object().unwrap().iter().next().unwrap();
        let bytes: Vec<u8> = serde_json::from_value(bytes.clone()).unwrap();
        let manifest = hex_bytes(&sha256(bundle["manifest"].as_str().unwrap().as_bytes()));
        let release =
            serde_json::json!({"metadata": metadata, "blob": digest, "manifest": manifest});
        (release, digest.clone(), bytes)
    };
    let v2 = build_signed_bundle(&keys, 2, base_now + 20, br#"{"text":"web sequence 2"}"#);
    let v1 = build_signed_bundle(&keys, 1, base_now + 30, br#"{"text":"web sequence 1"}"#);
    let v3 = build_signed_bundle(&keys, 3, base_now + 40, b"<h1>a plan that does not decode");
    let mut forged = build_signed_bundle(&keys, 4, base_now + 50, br#"{"text":"forged"}"#);
    let forged_targets = flip_signature_nibble(forged["targets"].as_str().unwrap());
    forged["timestamp"] =
        serde_json::json!(build_timestamp(&keys, 4, base_now + 50, &forged_targets));
    forged["targets"] = serde_json::json!(forged_targets);
    let mut releases = serde_json::Map::new();
    let mut blobs = serde_json::Map::new();
    for (name, bundle) in [("v1", v1), ("v2", v2), ("v3", v3), ("forged", forged)] {
        let (release, digest, bytes) = release(bundle);
        releases.insert(name.into(), release);
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        blobs.insert(digest, serde_json::json!(encoded));
    }
    let vectors = serde_json::json!({
        "site": fs::canonicalize(&site).unwrap(),
        "port": port,
        "releases": releases,
        "blobs": blobs,
    });
    let path = dir.join("browser-vectors.json");
    fs::write(&path, vectors.to_string()).unwrap();
    path
}

/// Every file of the plain build equals the delivered build's, whose HTML differs only by the
/// one delivery script tag, and the delivered build adds only `delivery.json` and `delivery.js`.
fn p9_plain_equals_delivered_without_delivery(plain: &Path, delivered: &Path) {
    let files = |root: &Path| {
        let mut out = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let name = path.strip_prefix(root).unwrap().display().to_string();
                    out.insert(name, fs::read(&path).unwrap());
                }
            }
        }
        out
    };
    let (plain, mut delivered) = (files(plain), files(delivered));
    for name in ["delivery.json", "delivery.js"] {
        assert!(
            delivered.remove(name).is_some(),
            "the delivered site lacks {name}"
        );
    }
    let tag = r#"<script type="module" src="./delivery.js" data-exact-delivery="./delivery.json"></script>"#;
    for (name, bytes) in delivered.iter_mut() {
        if name.ends_with(".html") {
            let html = String::from_utf8(bytes.clone()).unwrap();
            assert_eq!(
                html.matches(tag).count(),
                1,
                "{name} carries one delivery tag"
            );
            *bytes = html.replacen(tag, "", 1).into_bytes();
        }
    }
    assert_eq!(
        plain.keys().collect::<Vec<_>>(),
        delivered.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &plain {
        assert!(
            &delivered[name] == bytes,
            "{name} differs from the plain build"
        );
    }
}

/// The P9 comparison refuses a delivered site with one byte of a shared file changed, and one
/// with a file of its own beyond the delivery files.
#[test]
fn p9_comparison_refuses_a_changed_byte_and_an_extra_file() {
    let tmp = tempfile::tempdir().unwrap();
    let keys = Keys::generate();
    let (plain, site) = plain_and_delivered(tmp.path(), &keys, current_unix_secs() - 120, 9);
    p9_plain_equals_delivered_without_delivery(&plain, &site);
    let refused = |what: &str, expected: &str| {
        let failure =
            std::panic::catch_unwind(|| p9_plain_equals_delivered_without_delivery(&plain, &site))
                .expect_err(what);
        let message = failure
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(message.contains(expected), "{what}: {message}");
    };
    let shared = fs::read_dir(&site)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|e| e == "html"))
        .expect("the site has a page");
    let mut bytes = fs::read(&shared).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    fs::write(&shared, &bytes).unwrap();
    refused("a changed byte", "differs from the plain build");
    bytes[last] ^= 1;
    fs::write(&shared, &bytes).unwrap();
    p9_plain_equals_delivered_without_delivery(&plain, &site);
    fs::write(site.join("extra.js"), "").unwrap();
    refused("an extra file", "extra.js");
}

fn browser_result(result: std::io::Result<std::process::Output>) -> (bool, String) {
    let out = result.expect("bun test runs");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
#[ignore = "drives Chromium, Firefox and WebKit through a 30-second blessing each; the hourly row runs it"]
fn real_browsers_stage_refuse_and_roll_back_signed_releases() {
    let tmp = tempfile::tempdir().unwrap();
    let vectors = browser_vectors(tmp.path());
    let result = Command::new("bun")
        .args(["test", "web/tests/delivery-browser.test.mjs"])
        .current_dir(root_dir())
        .env("EXACT_WEB_DELIVERY_BROWSER", &vectors)
        .env("EXACT_WEB_DELIVERY_ENGINES", "chromium,firefox,webkit")
        .output();
    let (passed, text) = browser_result(result);
    println!("{text}");
    assert!(passed, "the browser delivery suite failed:\n{text}");
    assert_eq!(text.matches("delivery-browser ").count(), 3, "{text}");
    assert!(
        text.contains(" 3 pass") && text.contains(" 0 fail"),
        "every engine ran and passed:\n{text}"
    );
}

/// Each seed mutates one behaviour of the published `delivery.js`, which the browser suite must
/// refuse at the step that asserts it, in Chromium.
const BROWSER_SEEDS: &[(&str, &[(&str, &str)], &str)] = &[
    (
        "WebCrypto verdict ignored",
        &[(
            "return await crypto.subtle.verify('Ed25519', key, sig, payloadBytes);",
            "await crypto.subtle.verify('Ed25519', key, sig, payloadBytes);\n    return true;",
        )],
        "forged metadata is refused",
    ),
    (
        "rollback accepted",
        &[
            ("  if (tsSeq < floor) throw new Error('timestamp: rollback refused');\n", ""),
            ("  if (seq < st.targetsSeqFloor) throw new Error('targets: sequence rollback refused');\n", ""),
        ],
        "sequence 1 is refused",
    ),
    (
        "never blessed",
        &[("        setTimeout(guarded(() => client.markHealthy()), STABILITY_MS);\n", "")],
        "sequence 2 is blessed",
    ),
    (
        "a 29.75-second stability window",
        &[("const STABILITY_MS = 30_000;", "const STABILITY_MS = 29_750;")],
        "the stability window lasts at least 30 seconds",
    ),
    (
        "demoted after three faults",
        &[("if (ownsLease && st.active && st.abnormal >= 2 &&", "if (ownsLease && st.active && st.abnormal >= 3 &&")],
        "the third load rolls back to sequence 2",
    ),
];

#[test]
#[ignore = "runs the browser suite once per seed; the hourly row runs it"]
fn seeded_browser_delivery_mutations_are_refused() {
    let source = fs::read_to_string(root_dir().join("web/src/delivery.js")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let vectors = browser_vectors(tmp.path());
    let mut failures = Vec::new();
    for (index, (name, edits, step)) in BROWSER_SEEDS.iter().enumerate() {
        let mut text = source.clone();
        for (from, to) in edits.iter() {
            assert_eq!(
                text.matches(from).count(),
                1,
                "seed {name:?}: anchor once: {from:?}"
            );
            text = text.replacen(from, to, 1);
        }
        let path = tmp.path().join(format!("browser-seed-{index}.js"));
        fs::write(&path, text).unwrap();
        let result = Command::new("bun")
            .args(["test", "web/tests/delivery-browser.test.mjs"])
            .current_dir(root_dir())
            .env("EXACT_WEB_DELIVERY_BROWSER", &vectors)
            .env("EXACT_WEB_DELIVERY_ENGINES", "chromium")
            .env("EXACT_WEB_DELIVERY_BROWSER_MODULE", &path)
            .output();
        let (passed, output) = browser_result(result);
        // Bun prints the failing source beside the error; the error line itself must name the step.
        let error = |line: &&str| {
            ["AssertionError", "Error:", "error:"]
                .iter()
                .any(|head| line.trim_start().starts_with(head))
        };
        match output
            .lines()
            .find(|line| error(line) && line.contains(step))
        {
            Some(line) if !passed => println!("seed {name:?} refused: {}", line.trim()),
            _ => failures.push(format!(
                "seed {name:?} was not refused at {step:?}:\n{output}"
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
