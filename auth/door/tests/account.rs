//! The signed-in Notebook end to end, hostless, against the loopback provider (LLP 1172.026
//! §1.2, LLP 1172.009 E5, E11, E15): sign-in, an offline relaunch, a sign-out that fences a
//! write, isolated accounts, and a locked store that is never taken for signed out.
mod support;

use exact_auth_door::Phase;
use exact_engine_api::{Reply, Verdict};
use exact_origin_start::{account_directory, Ended};
use std::sync::atomic::Ordering;
use support::*;

fn key(world: &World, subject: &str) -> String {
    exact_auth_oauth::account_key(&world.issuer(), subject)
}

/// Sign in `account` from the shown engine and settle.
fn sign_in(host: &mut Host<'_>, account: &str) {
    host.pick(account);
    host.press("sign-in");
    assert_eq!(host.phase(), Phase::Inside, "{:?}", host.door.refusal());
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.account().1, account);
}

/// The writes a partition's close refused: an origin's edits, or a served collection's
/// replaces.
fn refused_writes(ended: &Ended) -> usize {
    ended.refused + ended.unstored_replies
}

fn sign_out(host: &mut Host<'_>) {
    host.press("sign-out");
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(host.account(), ("signed-out".into(), "".into(), "".into()));
}

/// A cold signed-out boot opens no partition and creates no account directory.
fn cold_signed_out(world: &World) -> Host<'_> {
    let mut host = world.launch();
    host.settle();
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(host.account(), ("signed-out".into(), "".into(), "".into()));
    assert!(host.notes().is_empty());
    host
}

#[test]
fn seeded_account_close_drains_the_last_edit_without_signing_out() {
    let world = World::new();
    assert!(cold_signed_out(&world).close().is_none());
    let mut host = world.launch();
    sign_in(&mut host, "alice");
    host.post("draft", Some("before close"));
    host.post("add", None);
    let ended = host.close().unwrap();
    assert_eq!((ended.unsaved, ended.unconfirmed), (0, 0));
    assert!(ended.store_close.is_none());

    world.stop_idp();
    let mut next = world.launch();
    assert_eq!(next.phase(), Phase::Inside);
    assert_eq!(next.listed(), ["before close"]);
    assert_eq!(next.account().1, "alice");
}

#[test]
fn notebook_signs_in_relaunches_offline_signs_out_and_isolates_accounts() {
    let world = World::new();
    // 1. A cold boot, signed out: no partition, nothing on disk.
    let mut host = cold_signed_out(&world);
    assert!(!world.base().join("Accounts").exists());

    // 2. Alice signs in; `whoAmI` carries her bearer and answers her profile; two notes
    //    commit, listed in Notebook's own order, the latest first.
    sign_in(&mut host, "alice");
    assert_eq!(host.profile().as_deref(), Some("alice"));
    let token = host.last_bearer().expect("whoAmI carried a bearer");
    assert!(exposures(&mut host, &token).is_empty());
    host.add("alice note");
    host.add("alice later");
    assert_eq!(host.listed(), ["alice later", "alice note"]);
    assert_eq!(host.door.partition(), Some(key(&world, "alice").as_str()));
    drop(host);

    // 3. The provider is gone. A cold relaunch opens Alice's partition from the kept login
    //    and recovers her notes with nothing dispatched; then the ordinary carrier sends what
    //    the door hands out, and the only request it attempts is the app's own `whoAmI`: no
    //    token exchange and no request to the provider's sign-in.
    world.stop_idp();
    let exchanges = world.exchanges.load(Ordering::SeqCst);
    let mut host = world.launch();
    host.settle_local();
    assert_eq!(
        host.phase(),
        Phase::Inside,
        "{:?} {:?}",
        host.door.refusal(),
        host.door.snapshot()
    );
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.listed(), ["alice later", "alice note"]);
    assert!(host.sent.is_empty() && host.steps == 0);
    assert_eq!(world.exchanges.load(Ordering::SeqCst), exchanges);
    let [alice_profile]: [_; 1] = host.door.take_work().try_into().unwrap();
    assert!(
        host.dispatch(&alice_profile).is_ok(),
        "the profile request is attempted"
    );
    host.settle();
    let urls: Vec<_> = host.sent.iter().map(|sent| sent.url.as_str()).collect();
    assert_eq!(urls, [format!("{}/api/me", world.issuer())], "{urls:?}");
    assert_eq!(world.exchanges.load(Ordering::SeqCst), exchanges);
    assert_eq!(host.steps, 0);
    host.sent.clear();

    // 4. A write admitted but not yet posted, then sign-out in the same pump: the generation
    //    rises, the writer refuses the write, credentials are gone, Alice's files stay.
    let generation = host.door.generation();
    host.post("draft", Some("stale write"));
    host.post("add", None);
    host.post("sign-out", None);
    host.settle();
    assert_eq!(host.phase(), Phase::Outside);
    assert!(host.door.generation() > generation);
    let ended = host.door.ended().expect("the partition closed");
    assert_eq!(refused_writes(ended), 1, "{ended:?}");
    assert_eq!(ended.store_close, None, "{ended:?}");
    let tombstone = world
        .session_record()
        .expect("sign-out keeps its generation");
    assert!(tombstone.contains("\"state\":\"signed_out\"") && tombstone.contains("\"cleanup\":[]"));
    assert!(!tombstone.contains(&token));
    assert_eq!(host.account(), ("signed-out".into(), "".into(), "".into()));
    let alice_dir = account_directory(&world.base(), &key(&world, "alice")).unwrap();
    let kept = files(&alice_dir);
    assert!(
        !kept.is_empty(),
        "keep-sealed leaves Alice's partition on disk"
    );

    // 5. Bob signs in: his own directory, no notes from Alice, his own profile. A reply to
    //    Alice's profile request, from her generation, is refused.
    world.restart_idp();
    sign_in(&mut host, "bob");
    let stale = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"subject":"alice"}"#.to_vec(),
    };
    let verdict = host.door.deliver(alice_profile.capability(), stale);
    assert_eq!(verdict, Verdict::StaleGeneration);
    assert_eq!(host.profile().as_deref(), Some("bob"));
    assert!(host.notes().is_empty(), "Bob sees none of Alice's notes");
    host.add("bob note");
    assert_eq!(host.notes(), ["bob note"]);
    assert_eq!(host.door.partition(), Some(key(&world, "bob").as_str()));
    assert_eq!(
        files(&alice_dir),
        kept,
        "Bob's session never touched Alice's files"
    );

    // 6. Bob signs out, Alice signs back in: only her own note, none of Bob's, not the
    //    fenced write.
    sign_out(&mut host);
    sign_in(&mut host, "alice");
    assert_eq!(host.listed(), ["alice later", "alice note"]);
    assert_eq!(host.profile().as_deref(), Some("alice"));
}

#[test]
fn a_locked_store_boots_locked_keeps_everything_and_recovers_on_unlock() {
    let world = World::new();
    let mut host = cold_signed_out(&world);
    sign_in(&mut host, "alice");
    host.add("kept through the lock");
    drop(host);
    let alice_dir = account_directory(&world.base(), &key(&world, "alice")).unwrap();
    let kept = files(&alice_dir);
    let session = world.session_record().expect("a committed login");

    world.lock(true);
    let mut host = world.launch();
    host.settle();
    // Locked is not signed out (E11): no partition opens and nothing is cleared.
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(
        host.account(),
        ("locked".into(), "".into(), "locked".into())
    );
    assert!(host.notes().is_empty());
    host.post("draft", Some("written while locked"));
    host.press("add");
    assert!(host.notes().is_empty());
    assert_eq!(files(&alice_dir), kept);

    world.lock(false);
    assert_eq!(world.session_record().as_deref(), Some(session.as_str()));
    host.door.retry_unlock();
    host.wait_for_lease();
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.notes(), ["kept through the lock"]);
}

/// Account-keyed `keep` for a secret-bearing source (`whoAmI`) through `AccountDoor`
/// (`LLP 1172.009` step 3): persists under `<base>/Accounts/<account_key>/kept.exkp`,
/// hydrates offline before `whoAmI` answers on relaunch, disappears on sign-out, and never
/// leaks across accounts.
#[test]
fn account_door_persists_and_isolates_kept_secret_answers_1172_009() {
    let world = World::with(|src| {
        assert!(
            src.contains("resource profile = whoAmI() when account.state == \"signed-in\" as shape Profile else empty(subject=\"\")"),
            "fixture must declare profile resource:\n{src}"
        );
        src.replace(
            "resource profile = whoAmI() when account.state == \"signed-in\" as shape Profile else empty(subject=\"\")",
            "resource profile = whoAmI() when account.state == \"signed-in\" as shape Profile else empty(subject=\"\") keep",
        )
    });

    // 1. Alice signs in and receives her live profile from whoAmI().
    let mut host = cold_signed_out(&world);
    sign_in(&mut host, "alice");
    assert_eq!(host.profile().as_deref(), Some("alice"));
    let alice_kept = account_directory(&world.base(), &key(&world, "alice"))
        .unwrap()
        .parent()
        .unwrap()
        .join("kept.exkp");
    assert!(
        alice_kept.is_file(),
        "Alice's kept.exkp must be persisted under her account directory: {}",
        alice_kept.display()
    );
    drop(host);

    // 2. Stop the IdP: offline cold relaunch opens Alice's partition and hydrates her kept
    //    profile BEFORE any network request is dispatched!
    world.stop_idp();
    let mut host = world.launch();
    host.settle_local();
    assert_eq!(host.phase(), Phase::Inside);
    assert!(host.sent.is_empty(), "zero network traffic before dispatch");
    assert_eq!(
        host.profile().as_deref(),
        Some("alice"),
        "Alice's kept secret profile must hydrate offline on relaunch"
    );

    // 3. Sign out: outside any partition, Alice's kept profile is gone while kept.exkp stays sealed.
    sign_out(&mut host);
    assert_eq!(host.phase(), Phase::Outside);
    assert_ne!(
        host.profile().as_deref(),
        Some("alice"),
        "signed-out session must never display Alice's kept profile"
    );
    assert!(
        alice_kept.is_file(),
        "keep-sealed preserves Alice's kept.exkp"
    );

    // 4. Bob signs in: even if Alice's kept.exkp bytes were copied into Bob's directory (W1 seed),
    //    EXKP v2 account-key verification fails closed and Bob never sees Alice's profile offline.
    world.restart_idp();
    sign_in(&mut host, "bob");
    assert_eq!(host.profile().as_deref(), Some("bob"));
    let bob_kept = account_directory(&world.base(), &key(&world, "bob"))
        .unwrap()
        .parent()
        .unwrap()
        .join("kept.exkp");
    assert!(bob_kept.is_file());
    drop(host);

    // W1 cross-account file swap seed: overwrite Bob's kept.exkp with Alice's kept.exkp,
    // stop the IdP, and relaunch as Bob. Bob must NOT see "alice".
    let alice_bytes = std::fs::read(&alice_kept).unwrap();
    std::fs::write(&bob_kept, &alice_bytes).unwrap();
    world.stop_idp();
    let mut host = world.launch();
    host.settle_local();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.account().1, "bob");
    assert_eq!(
        host.profile().as_deref(),
        Some(""),
        "Bob must reject Alice's swapped kept.exkp and fall back to empty placeholder"
    );
}
