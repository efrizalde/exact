use super::*;
use exact_delivery::encode_hex;
use serde_json::json;

#[allow(dead_code)]
#[path = "../../../../delivery/tests/common/mod.rs"]
pub(super) mod common;
use common::{blob, Fixture, NOW};

fn bytes(id: &str, text: &str, dev: bool) -> Vec<u8> {
    bytes_from_source(
        id,
        text,
        dev,
        &format!("component App:\n  view:\n    text \"{text}\"\n"),
    )
}

fn bytes_from_source(id: &str, text: &str, dev: bool, source: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(
        path.join("app.json"),
        json!({"app":{"id":id,"name":text}}).to_string(),
    )
    .unwrap();
    let entry = path.join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let app = api::describe(path, &plan, dev).unwrap();
    api::encode(&app, &plan).unwrap()
}

pub(super) fn bootstrap(f: &Fixture) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "domain":f.root.domain, "channel":f.root.channel,
        "origin":"https://example.invalid", "root_version":1,
        "root_text":String::from_utf8(f.bootstrap().root_bytes).unwrap(),
        "target":f.envelope.target,"runtime_abi":1,
        "plan_format":exact_plan::FORMAT_VERSION,"schema_version":1,
        "embedded_bundle_id":f.envelope.embedded_bundle_id,
    }))
    .unwrap()
}

pub(super) fn app(provider: api::Provider, contents: Vec<u8>) -> (Fixture, Installation) {
    let mut f = Fixture::new();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(f.dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    f.envelope.target = provider.protocol();
    f.envelope.runtime_abi = 1;
    f.envelope.plan_format = exact_plan::FORMAT_VERSION;
    f.envelope.grants.clear();
    f.envelope.linked_capabilities.clear();
    f.envelope.embedded_bundle_id = encode_hex(blob(&contents).sha256);
    std::fs::write(f.embedded.directory.join("app.exact"), &contents).unwrap();
    #[cfg(feature = "signed-live")]
    if provider == api::Provider::Live {
        std::fs::write(f.embedded.directory.join("evolution.json"), EVOLUTION).unwrap();
    }
    let instance = Installation::open(
        &bootstrap(&f),
        blob(&contents),
        &f.embedded.directory,
        f.dir.path(),
    )
    .unwrap();
    (f, instance)
}

fn plain() -> (Fixture, Installation) {
    app(api::Provider::Plain, bytes("test.app", "First", false))
}

fn signed(f: &Fixture, seq: u64, data: &[u8]) -> Vec<u8> {
    metadata(f, seq, &[("app.exact", data)])
}

fn metadata(f: &Fixture, seq: u64, assets: &[(&str, &[u8])]) -> Vec<u8> {
    let signed = f.signed(seq, &f.manifest(assets));
    serde_json::to_vec(&SignedUpdateMetadata {
        root_chain: Vec::new(),
        timestamp: Some(String::from_utf8(signed.timestamp).unwrap()),
        targets: String::from_utf8(signed.targets).unwrap(),
        manifest: String::from_utf8(signed.manifest).unwrap(),
    })
    .unwrap()
}

#[test]
fn seeded_signed_gtk_only_compatible_content_reaches_the_next_opening() {
    let (f, install) = plain();
    let old = install.launch().unwrap();
    let data = bytes("test.app", "Second", false);
    let update = signed(&f, 1, &data);
    let release = install.install_at(&update, &data, || Some(NOW)).unwrap();
    assert_eq!(old.active_release(), ActiveRelease::Embedded);
    assert_ne!(old.open_asset("app.exact").unwrap(), data);
    let mut current = install.launch().unwrap();
    assert_eq!(current.active_release(), ActiveRelease::Staged(release));
    assert_eq!(current.open_asset("app.exact").unwrap(), data);
    assert!(install.launch().is_err());
    current.mark_first_pixel(0).unwrap();
    current.mark_healthy(30_000).unwrap();
    current.mark_clean_exit().unwrap();
    drop(current);
    for (i, bad) in [
        bytes("wrong.app", "Third", false),
        bytes("test.app", "Dev", true),
        vec![0; 42],
    ]
    .iter()
    .enumerate()
    {
        let metadata = signed(&f, 2 + i as u64, bad);
        assert!(install.install_at(&metadata, bad, || Some(NOW)).is_err());
        let mut h = install.launch().unwrap();
        assert_eq!(h.active_release(), ActiveRelease::Staged(release));
        h.mark_clean_exit().unwrap();
    }
}

fn select(f: &Fixture, install: &Installation, seq: u64, data: &[u8]) -> ActiveRelease {
    let meta = signed(f, seq, data);
    ActiveRelease::Staged(install.install_at(&meta, data, || Some(NOW)).unwrap())
}

fn finish(mut session: HostSession, paint: bool, stable: bool, clean: bool) {
    use health::Event;
    use std::time::Duration;
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let deadline = start + Duration::from_millis(exact_delivery::host::STABILITY_MS);
    if paint {
        tx.send(Event::First(start, futures_channel::mpsc::unbounded().0))
            .unwrap();
    }
    let end = if stable {
        tx.send(Event::Stable(deadline)).unwrap();
        deadline
    } else {
        deadline - Duration::from_millis(1)
    };
    tx.send(Event::End(end, clean)).unwrap();
    drop(tx);
    health::observe(
        &mut session,
        rx,
        #[cfg(feature = "signed-network")]
        None,
    )
    .unwrap();
}

#[test]
fn seeded_signed_gtk_remembers_the_healthy_release_and_ignores_retired_paint() {
    let (f, install) = plain();
    let a = select(&f, &install, 1, &bytes("test.app", "A", false));
    finish(install.launch().unwrap(), true, true, true);
    let old = install.launch().unwrap();
    let b = select(&f, &install, 2, &bytes("test.app", "B", false));
    let first = install.launch().unwrap();
    assert_eq!(first.active_release(), b);
    finish(old, true, true, true);
    finish(first, true, false, false);
    let recovered = install.launch().unwrap();
    assert_eq!(recovered.active_release(), a);
    finish(recovered, true, false, true);
}

#[test]
fn seeded_signed_gtk_two_failed_starts_recover_but_clean_close_resets_the_count() {
    let (f, install) = plain();
    let a = select(&f, &install, 1, &bytes("test.app", "A", false));
    drop(install.launch().unwrap());
    finish(install.launch().unwrap(), false, false, true);
    finish(install.launch().unwrap(), false, false, false);
    let retry = install.launch().unwrap();
    assert_eq!(retry.active_release(), a);
    drop(retry);
    let recovered = install.launch().unwrap();
    assert_eq!(recovered.active_release(), ActiveRelease::Embedded);
}

fn facts_package(version: &str, build: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"test.app","name":"Status"}}"#,
    )
    .unwrap();
    let entry = root.join("app.contract");
    std::fs::write(
        &entry,
        r#"type Release = { version: string, buildNumber: string, seq: number, stream: string }
component App:
  resource status = exactDelivery() as shape Release
  view:
    text status.version
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let release = api::delivery::Release {
        version,
        build_number: Some(build),
    };
    let app = api::delivery::product(root, &plan, false, Some(release)).unwrap();
    api::encode(&app, &plan).unwrap()
}

#[test]
fn seeded_signed_gtk_rejects_changed_identity_expiry_and_damaged_assets() {
    let data = facts_package("2.1", "009");
    let (f, install) = app(api::Provider::Facts, data.clone());
    let original = install.launch().unwrap();
    let meta = signed(&f, 1, &data);
    assert!(install.install_at(&meta, &data, || Some(NOW + 11)).is_err());
    let mut damaged = data.clone();
    damaged[1] ^= 1;
    assert!(install.install_at(&meta, &damaged, || Some(NOW)).is_err());
    assert_eq!(
        install.launch().unwrap().active_release(),
        ActiveRelease::Embedded
    );
    let release = select(&f, &install, 2, &data);
    for (seq, bad) in [
        (3, facts_package("3.0", "009")),
        (4, facts_package("2.1", "010")),
    ] {
        assert!(install
            .install_at(&signed(&f, seq, &bad), &bad, || Some(NOW))
            .is_err());
    }
    let next = install.launch().unwrap();
    assert_eq!(next.active_release(), release);
    let old = install.load(&original).unwrap().facts;
    assert_eq!(old.seq, 0);
    let current = install.load(&next).unwrap().facts;
    assert_eq!(current.seq, 2);
    assert_eq!(current.version, "2.1");
    assert_eq!(current.build_number, "009");
    assert_eq!(current.stream, format!("stable/{}", f.envelope.target));
    std::fs::write(f.embedded.directory.join("app.exact"), damaged).unwrap();
    assert!(Installation::open(
        &bootstrap(&f),
        blob(&data),
        &f.embedded.directory,
        f.dir.path()
    )
    .is_err());
}

#[test]
fn seeded_signed_gtk_reserves_zero_for_embedded_and_requires_the_installed_signer() {
    let (f, install) = plain();
    let data = bytes("test.app", "Data", false);
    let zero = signed(&f, 0, &data);
    assert!(install.install_at(&zero, &data, || Some(NOW)).is_err());
    let mut other = Fixture::new();
    other.envelope = f.envelope.clone();
    other.key = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
    assert!(install
        .install_at(&signed(&other, 1, &data), &data, || Some(NOW))
        .is_err());
    assert_eq!(
        install.launch().unwrap().active_release(),
        ActiveRelease::Embedded
    );
}

#[cfg(feature = "signed-live")]
#[path = "handoff.rs"]
pub(super) mod handoff;

#[cfg(feature = "signed-network")]
mod discovery;

#[test]
fn seeded_entry_rejection_preserves_the_selected_attempt_and_its_recovery() {
    let (f, mut install) = plain();
    let entry = LaunchUrl::split(&["--url".into(), "/board".into()])
        .unwrap()
        .0;
    let routed = bytes_from_source(
        "test.app",
        "Board",
        false,
        r#"routes nav:
  home "/":
    details "/board"
component App:
  view:
    column:
      text (top(nav).name == "home" ? "Home" : "Board")
"#,
    );
    let a = select(&f, &install, 1, &routed);
    install.entry = entry.clone();
    let first = install.launch().unwrap();
    assert_eq!(first.active_release(), a);
    finish(first, true, true, true);
    let b = select(&f, &install, 2, &bytes("test.app", "Next", false));
    let file = install.config.store_root.join("record.json");
    let record = || std::fs::read(&file).unwrap();
    for _ in 0..2 {
        let before = record();
        assert!(install.launch().is_err());
        assert_eq!(record(), before);
        install.entry = LaunchUrl::default();
        let attempt = install.launch().unwrap();
        assert_eq!(attempt.active_release(), b);
        drop(attempt);
        install.entry = entry.clone();
    }
    let fallback = install.launch().unwrap();
    assert_eq!(fallback.active_release(), a);
    assert_eq!(fallback.open_asset(ASSET).unwrap(), routed);
    finish(fallback, true, true, true);
}

#[test]
fn seeded_entry_rechecks_selection_after_the_host_reads_the_pinned_plan() {
    let (f, install) = plain();
    let initial = bytes("test.app", "First update", false);
    select(&f, &install, 1, &initial);
    let mut successor = None;
    let result = HostSession::launch_admitting(
        install.config.clone(),
        PriorTermination::Unknown,
        |generation| {
            let mut opened = Vec::new();
            generation
                .open_asset(ASSET)
                .unwrap()
                .read_to_end(&mut opened)
                .unwrap();
            assert_eq!(opened, initial);
            successor = Some(select(
                &f,
                &install,
                2,
                &bytes("test.app", "Second update", false),
            ));
            true
        },
    );
    assert!(matches!(result, Err(exact_delivery::Error::StaleRelease)));
    let replacement = install.launch().unwrap();
    assert_eq!(replacement.active_release(), successor.unwrap());
    finish(replacement, true, true, true);
}
