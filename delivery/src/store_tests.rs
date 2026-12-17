use super::*;
use crate::{BootId, Generation};
use exact_trust::TrustError;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

#[allow(dead_code)]
#[path = "../tests/common/mod.rs"]
mod common;
use common::*;

#[derive(Default)]
pub(super) struct Hooks {
    pub(super) after_recovery_blobs: Option<Box<dyn Fn() + Send + Sync>>,
    pub(super) before_recovery_blobs: Option<Box<dyn Fn() + Send + Sync>>,
    pub(super) after_release_listing: Option<Box<dyn Fn() + Send + Sync>>,
    pub(super) after_release_open: Option<Box<dyn Fn() + Send + Sync>>,
    pub(super) during_signature: Option<Box<dyn Fn() + Send + Sync>>,
    pub(super) before_boot_write: Option<Box<dyn Fn() + Send + Sync>>,
}

pub(super) struct ObservedVerifier<'a>(pub(super) Option<&'a (dyn Fn() + Send + Sync)>);

impl exact_trust::Ed25519Verifier for ObservedVerifier<'_> {
    fn verify(&self, key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
        if let Some(hook) = self.0 {
            hook();
        }
        RingEd25519Verifier.verify(key, message, signature)
    }
}

fn healthy(store: &mut Delivery, id: ReleaseId) {
    let attempt = boot(store, id);
    store.mark_first_pixel(attempt, 0).unwrap();
    store.mark_healthy(attempt, 30_000).unwrap();
}

fn asset(generation: &Generation) -> Vec<u8> {
    let mut bytes = Vec::new();
    generation
        .open_asset("plan")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn collection_aborts_when_a_new_pinned_activation_leaves_and_returns() {
    let fixture = Arc::new(Fixture::new());
    let mut collector = fixture.open();
    let a = fixture.install(&mut collector, 1, &[("plan", b"A")]);
    healthy(&mut collector, a);

    let generation = Arc::new(Mutex::new(None));
    let writer_fixture = fixture.clone();
    let pin = generation.clone();
    collector.hooks.after_release_listing = Some(Box::new(move || {
        let mut writer = writer_fixture.open();
        let b = writer_fixture.install(&mut writer, 2, &[("plan", b"B")]);
        *pin.lock().unwrap() = Some(writer.open_generation(ActiveRelease::Staged(b)).unwrap());
        let id = boot(&mut writer, b);
        writer.mark_first_pixel(id, 0).unwrap();
        assert_eq!(
            writer.report_unhealthy(id, "demote", SCHEMA, 1).unwrap(),
            ActiveRelease::Staged(a)
        );
    }));
    assert!(
        matches!(collector.prune_unreferenced(), Err(Error::StaleRelease)),
        "collection must abort after an intervening activation with the same roots"
    );
    let generation = generation.lock().unwrap();
    assert_eq!(asset(generation.as_ref().unwrap()), b"B");
    assert_eq!(collector.select_launch().unwrap(), ActiveRelease::Staged(a));
    collector.hooks.after_release_listing = None;
    collector.prune_unreferenced().unwrap();
    assert_eq!(asset(generation.as_ref().unwrap()), b"B");
}

#[test]
fn first_install_during_collection_keeps_the_pinned_generation() {
    let fixture = Arc::new(Fixture::new());
    let mut collector = fixture.open();
    assert!(!fixture.dir.path().join("releases").exists());
    let generation = Arc::new(Mutex::new(None));
    let writer_fixture = fixture.clone();
    let pin = generation.clone();
    collector.hooks.after_release_open = Some(Box::new(move || {
        let mut writer = writer_fixture.open();
        let b = writer_fixture.install(&mut writer, 1, &[("plan", b"B")]);
        *pin.lock().unwrap() = Some(writer.open_generation(ActiveRelease::Staged(b)).unwrap());
        let id = boot(&mut writer, b);
        writer.mark_first_pixel(id, 0).unwrap();
        assert_eq!(
            writer.report_unhealthy(id, "demote", SCHEMA, 1).unwrap(),
            ActiveRelease::Embedded
        );
    }));
    assert!(
        matches!(collector.prune_unreferenced(), Err(Error::StaleRelease)),
        "collection must abort if the first installation ran after opening releases"
    );
    let generation = generation.lock().unwrap();
    assert_eq!(asset(generation.as_ref().unwrap()), b"B");
    collector.hooks.after_release_open = None;
    collector.prune_unreferenced().unwrap();
    assert_eq!(asset(generation.as_ref().unwrap()), b"B");
}

#[test]
fn foreground_launch_succeeds_during_staging_signature_verification() {
    let fixture = Arc::new(Fixture::new());
    let mut store = fixture.open();
    let a = fixture.install(&mut store, 1, &[("plan", b"active")]);
    let calls = Arc::new(AtomicU64::new(0));
    let verifications = calls.clone();
    let foreground = fixture.clone();
    store.hooks.during_signature = Some(Box::new(move || {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let (mut store, launch) = Delivery::open_and_begin_launch(
                        foreground.dir.path(),
                        foreground.envelope.clone(),
                        foreground.embedded.clone(),
                        foreground.bootstrap(),
                        SCHEMA,
                    )
                    .expect("foreground launch must succeed during a staging signature");
                    assert_eq!(launch.active, ActiveRelease::Staged(a));
                    store.mark_clean_exit(launch.boot_id.unwrap()).unwrap();
                })
                .join()
                .unwrap();
        });
        verifications.fetch_add(1, Ordering::Relaxed);
    }));
    let mut next = fixture.root.clone();
    next.version += 1;
    let root = fixture.sign(&exact_trust::serialize_root(&next));
    let signed = fixture.signed(2, &fixture.manifest(&[]));
    let chain = [root.as_slice()];
    let mut update = signed.input();
    update.root_chain = &chain;
    let b = store.stage_update(update, SCHEMA).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 4);
    assert!(store.missing_blobs(b).unwrap().is_empty());
    assert_eq!(store.select_launch().unwrap(), ActiveRelease::Staged(a));
}

#[test]
fn staging_cannot_publish_over_trust_accepted_during_verification() {
    let fixture = Arc::new(Fixture::new());
    let mut store = fixture.open();
    let writer = fixture.clone();
    let stage = Arc::new(Mutex::new(None));
    let published = stage.clone();
    store.hooks.during_signature = Some(Box::new(move || {
        let mut published = published.lock().unwrap();
        if published.is_none() {
            let mut store = writer.open();
            let signed = writer.signed(3, &writer.manifest(&[]));
            let id = store.stage_update(signed.input(), SCHEMA).unwrap();
            *published = Some((id, writer.trust(), writer.record()));
        }
    }));
    let late = fixture.signed(2, &fixture.manifest(&[]));
    assert!(
        matches!(
            store.stage_update(late.input(), SCHEMA),
            Err(Error::StaleTrust)
        ),
        "verified staging must refuse to overwrite superseding trust"
    );
    let (id, trust, record) = stage.lock().unwrap().take().unwrap();
    assert!(
        fixture.trust() == trust,
        "superseded verification must preserve published trust"
    );
    assert_eq!(fixture.record(), record);
    assert!(store.missing_blobs(id).unwrap().is_empty());
}

#[test]
fn activation_samples_the_clock_after_recovery_verification() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let a = fixture.install(&mut store, 1, &[("plan", b"recovery")]);
    healthy(&mut store, a);
    let signed = fixture.signed_with(
        2,
        &fixture.manifest(&[]),
        |_| {},
        |t| {
            t.expires_at = NOW + 1;
        },
    );
    let b = store.stage_update(signed.input(), SCHEMA).unwrap();
    let now = Arc::new(AtomicU64::new(NOW));
    let clock = now.clone();
    store.hooks.after_recovery_blobs =
        Some(Box::new(move || clock.store(NOW + 1, Ordering::Relaxed)));
    let before = fixture.record();
    let trust = fixture.trust();
    assert!(
        matches!(
            store.activate_at(b, SCHEMA, || Some(now.load(Ordering::Relaxed))),
            Err(Error::Trust(TrustError::TimestampExpired { .. }))
        ),
        "activation must refuse a timestamp that expired during recovery verification"
    );
    assert_eq!(now.load(Ordering::Relaxed), NOW + 1);
    assert_eq!(fixture.record(), before);
    assert_eq!(fixture.trust(), trust);
    assert_eq!(store.select_launch().unwrap(), ActiveRelease::Staged(a));
    store.hooks.after_recovery_blobs = None;
    store.activate_at(b, SCHEMA, || Some(NOW)).unwrap();
}

#[test]
fn foreground_launch_succeeds_while_staging_verifies_pinned_recovery() {
    let fixture = Arc::new(Fixture::new());
    let mut store = fixture.open();
    let a = fixture.install(&mut store, 1, &[("plan", b"recovery")]);
    healthy(&mut store, a);
    store = fixture.restart(store);
    let opened = Arc::new(Mutex::new(None::<BootId>));
    let foreground = fixture.clone();
    let attempt = opened.clone();
    store.hooks.before_recovery_blobs = Some(Box::new(move || {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let (_, launch) = Delivery::open_and_begin_launch(
                        foreground.dir.path(),
                        foreground.envelope.clone(),
                        foreground.embedded.clone(),
                        foreground.bootstrap(),
                        SCHEMA,
                    )
                    .expect("foreground launch must succeed while staging verifies recovery");
                    assert_eq!(launch.active, ActiveRelease::Staged(a));
                    *attempt.lock().unwrap() = launch.boot_id;
                })
                .join()
                .unwrap();
        });
    }));
    let signed = fixture.signed(2, &fixture.manifest(&[]));
    let staged = store.stage_update(signed.input(), SCHEMA).unwrap();
    assert!(
        opened.lock().unwrap().is_some(),
        "foreground must own a boot before staging publishes"
    );
    assert!(store.missing_blobs(staged).unwrap().is_empty());
    assert_eq!(store.select_launch().unwrap(), ActiveRelease::Staged(a));
}

#[test]
fn staging_aborts_when_the_verified_recovery_selection_changes() {
    let fixture = Arc::new(Fixture::new());
    let mut store = fixture.open();
    let a = fixture.install(&mut store, 1, &[("plan", b"recovery")]);
    healthy(&mut store, a);
    let signed = fixture.signed(2, &fixture.manifest(&[]));
    let b = store.stage_update(signed.input(), SCHEMA).unwrap();
    let stage_path = fixture.dir.path().join("stage.json");
    let stage = fs::read(&stage_path).unwrap();
    let writer = fixture.clone();
    store.hooks.before_recovery_blobs = Some(Box::new(move || {
        writer.open().activate_at(b, SCHEMA, || Some(NOW)).unwrap();
    }));
    assert!(
        matches!(
            store.stage_update(signed.input(), SCHEMA),
            Err(Error::StaleRelease)
        ),
        "staging must abort if activation changes during recovery verification"
    );
    assert_eq!(fs::read(stage_path).unwrap(), stage);
    assert_eq!(store.select_launch().unwrap(), ActiveRelease::Staged(b));
}

#[test]
fn failed_boot_write_leaves_the_suspension_retryable() {
    let fixture = Fixture::new();
    let mut store = fixture.open();
    let id = fixture.install(&mut store, 1, &[("plan", b"active")]);
    let launch = store.begin_launch(SCHEMA).unwrap();
    let generation = store.open_generation(launch.active).unwrap();
    let record = fixture.dir.path().join("record.json");
    let saved = fixture.dir.path().join("saved");
    let before = fixture.record();
    let original = record.clone();
    let backup = saved.clone();
    store.hooks.before_boot_write = Some(Box::new(move || {
        fs::rename(&original, &backup).unwrap();
        fs::create_dir(&original).unwrap();
    }));
    let refused = store
        .suspend(&launch, generation)
        .err()
        .expect("failed boot write must return the generation");
    assert!(matches!(refused.error, Error::Io(_)));
    assert!(record.is_dir());
    fs::remove_dir(&record).unwrap();
    fs::rename(saved, record).unwrap();
    store.hooks.before_boot_write = None;

    assert_eq!(fixture.record(), before);
    let release = store.release_directory(id.manifest_sha256).unwrap();
    let lease = fixture.dir.path().join("launch-1.lock");
    let exclusive = |path| {
        record::try_lock(record::lock_file(path).unwrap(), false)
            .unwrap()
            .is_some()
    };
    let unpinned = || {
        record::try_lock(release.open_file("pin", true).unwrap().unwrap(), false)
            .unwrap()
            .is_some()
    };
    assert!(
        !exclusive(&lease),
        "failed boot write must leave the lease owned"
    );
    assert!(
        !unpinned(),
        "failed boot write must leave the generation pinned"
    );
    assert_eq!(asset(&refused.generation), b"active");
    let suspended = store.suspend(&launch, refused.generation).unwrap();
    assert!(exclusive(&lease) && unpinned());
    assert_ne!(fixture.record(), before);
    assert_eq!(asset(&store.resume(&suspended, SCHEMA).unwrap()), b"active");
}

/// The store's locks are `flock(2)` locks on Unix hosts with `flock(2)`, Android included, where
/// `std`'s file locks report Unsupported: an exclusive lock excludes other descriptors' locks,
/// raw ones included, shared locks coexist, and a dropped lock is explicitly unlocked even while
/// a cloned descriptor for the same open file description stays alive.
#[cfg(all(unix, not(target_os = "solaris")))]
#[test]
fn store_locks_exclude_other_descriptors_and_release_on_drop() {
    use rustix::fs::FlockOperation::NonBlockingLockShared;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let open = || record::lock_file(&path).unwrap();
    let lock = |shared| record::try_lock(open(), shared).unwrap();
    let file = open();
    let dup = file.try_clone().unwrap();
    let held = record::try_lock(file, false)
        .unwrap()
        .expect("an unheld file takes an exclusive lock");
    assert!(lock(false).is_none() && lock(true).is_none());
    assert_eq!(
        rustix::fs::flock(&open(), NonBlockingLockShared),
        Err(rustix::io::Errno::WOULDBLOCK),
        "another descriptor's flock sees the store's lock"
    );
    drop(held);
    let shared = [lock(true), lock(true)];
    assert!(
        shared.iter().all(Option::is_some),
        "shared locks coexist once the exclusive one is dropped, even with a cloned descriptor"
    );
    drop(dup);
    assert!(lock(false).is_none());
    drop(shared);
    let transaction = record::transaction(dir.path()).unwrap();
    let refused = record::transaction(dir.path()).err().unwrap();
    assert!(matches!(refused, Error::Io(ref error) if error.kind() == io::ErrorKind::WouldBlock));
    drop(transaction);
    record::transaction(dir.path()).expect("a dropped transaction is released");
}

#[test]
fn seeded_discovery_cannot_overwrite_a_concurrent_selection() {
    let f = Fixture::new();
    let mut client = f.open();
    let before = client.selection().unwrap();
    let mut other = f.open();
    let first = f.install(&mut other, 1, &[("plan", b"first")]);
    healthy(&mut other, first);
    let current = client.selection().unwrap();
    assert_eq!(current.release, ActiveRelease::Staged(first));

    let manifest = f.manifest(&[("plan", b"second")]);
    let id = client
        .stage_update(f.signed(2, &manifest).input(), SCHEMA)
        .unwrap();
    client
        .stage_blob(id, blob(b"second").sha256, &b"second"[..])
        .unwrap();
    let mut bytes = Vec::new();
    client
        .staged_asset(id, "plan")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, b"second");
    for stale in [
        before,
        Selection {
            release: current.release,
            ..before
        },
    ] {
        assert!(matches!(
            client.activate_if_current_at(id, SCHEMA, stale, || Some(NOW)),
            Err(Error::StaleRelease)
        ));
        assert_eq!(client.selection().unwrap(), current);
    }
    client
        .activate_if_current_at(id, SCHEMA, current, || Some(NOW))
        .unwrap();
    assert_eq!(other.select_launch().unwrap(), ActiveRelease::Staged(id));
}

#[test]
fn seeded_discovery_resumes_only_a_verified_published_prefix() {
    let f = Fixture::new();
    let mut root = f.root.clone();
    let mut successor = || {
        root.version += 1;
        f.sign(&exact_trust::serialize_root(&root))
    };
    let second = successor();
    let third = successor();
    let fourth = successor();
    let chain = [second.as_slice(), third.as_slice(), fourth.as_slice()];
    let signed = f.signed(1, &f.manifest(&[("plan", b"next")]));
    let mut store = f.open();
    let mut original = signed.input();
    original.root_chain = &chain[..2];
    let staged = store.stage_published_update(original, SCHEMA).unwrap();
    let damaged = [&b"wrong"[..], third.as_slice(), fourth.as_slice()];
    let mut wrong = signed.input();
    wrong.root_chain = &damaged;
    assert!(matches!(
        store.stage_published_update(wrong, SCHEMA),
        Err(Error::Trust(_))
    ));
    let mut retry = signed.input();
    retry.root_chain = &chain;
    assert_eq!(store.stage_published_update(retry, SCHEMA).unwrap(), staged);
    let mut strict = signed.input();
    strict.root_chain = &chain[2..];
    assert!(matches!(
        store.stage_update(strict, SCHEMA),
        Err(Error::Trust(TrustError::VersionJump { .. }))
    ));
}
