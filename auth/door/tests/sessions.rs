//! Two sessions over one credential store and one data directory (LLP 1172.009 E7, E15;
//! LLP 1172.026 §1.2): another session's sign-out, or its sign-in again as the same subject,
//! retires this door's engine and refuses its held work, its replies and its writes; a
//! partition another session holds is refused once and shown, never retried in a loop, even
//! one this door closed itself before; a partition whose writer stays silent wakes the host at
//! its bound; a store locked while signed in retires the partition until it reads again; a
//! pump never waits for a credential lease another holder has, and while another holds it,
//! no reply reaches the engine and no request is sent, even when it is taken after the
//! door's first read; each queued reply is checked against the persisted login as it goes
//! in, and a reply that check discards, even for a record unreadable once, retires the
//! engine that lost it; and a sign-out whose write failed leaves the engine's requests live.
mod support;

use exact_auth_door::{DoorWork, Phase, SharedStore};
use exact_auth_oauth::AuthError;
use exact_engine_api::{Reply, Verdict};
use exact_origin_start::Why;
use exact_partition_writer::Refused;
use exact_secrets::LeasedBackend;
use exact_store_api::Refusal;
use std::fs::File;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use support::*;

fn check_quiet_turn(world: &World, host: &mut Host<'_>) {
    use std::sync::atomic::Ordering;

    let wakes = host.wakes();
    let leases = &world.store.backend().leases;
    let before = leases.load(Ordering::Relaxed);
    let outbound = host.door.take_outbound();
    assert!(outbound.sign_in.is_empty());
    assert!(outbound.refresh.is_empty());
    assert!(outbound.requests.is_empty());
    assert!(outbound.calls.is_empty());
    assert_eq!(leases.load(Ordering::Relaxed) - before, 1);
    assert_eq!(host.wakes(), wakes);
}

#[test]
fn seeded_an_edit_follows_the_store_once_for_all_outbound_queues() {
    let world = World::new();
    let mut host = world.launch();
    host.settle();
    host.press("sign-in");
    host.post("draft", Some("Birch"));

    check_quiet_turn(&world, &mut host);
}

#[test]
fn seeded_a_writer_answer_releases_a_request_without_another_input() {
    let world = World::with(|source| {
        source
            .replace("write notes.add", "write added = notes.add")
            .replace(
                "whoAmI() when ",
                "whoAmI() when stamp > 1 && !pending(added) && ",
            )
    });
    let mut host = world.launch();
    host.settle();
    host.press("sign-in");
    assert!(host.sent.is_empty());
    host.post("draft", Some("Birch"));
    host.post("add", None);
    let seen = host.wakes();
    assert!(host.door.take_outbound().requests.is_empty());
    host.wait_wake(seen);
    let [request]: [_; 1] = host.door.take_outbound().requests.try_into().unwrap();
    assert!(host.door.take_work().is_empty());
    assert!(other(&world).sign_out().unwrap().ok);
    assert_eq!(
        host.door
            .dispatch(&request, |_| panic!("sent after sign-out")),
        Err(Verdict::StaleGeneration)
    );
}

/// Alice signs in once.
fn alice_signed_in(world: &World) {
    let mut host = world.launch();
    host.settle();
    host.press("sign-in");
    assert_eq!(host.phase(), Phase::Inside);
}

/// Alice's door, inside her partition, her profile request held unsent.
fn alice_open(world: &World) -> (Host<'_>, exact_auth_door::DoorWork) {
    let mut host = world.launch();
    host.hold = true;
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    let [profile]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
    host.hold = false;
    (host, profile)
}

/// The retired engine's held request, reply and write all refused: nothing sent, nothing
/// shown, nothing committed.
fn stale_refused(host: &mut Host<'_>, profile: &exact_auth_door::DoorWork, generation: u64) {
    assert!(host.door.generation() > generation);
    let mut called = false;
    let dispatched = host.door.dispatch(profile, |_| called = true);
    assert_eq!(dispatched, Err(Verdict::StaleGeneration));
    assert!(!called && host.sent.is_empty());
    let stale = Reply::Response {
        status: 200,
        headers: vec![],
        body: br#"{"subject":"alice"}"#.to_vec(),
    };
    let verdict = host.door.deliver(profile.capability(), stale);
    assert_eq!(verdict, Verdict::StaleGeneration);
}

#[test]
fn another_session_signing_out_retires_this_door_and_refuses_its_stale_work() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut host, profile) = alice_open(&world);
    let generation = host.door.generation();

    // Another session signs out; this one has admitted a write it has not yet posted.
    let outcome = other(&world).sign_out().unwrap();
    assert!(outcome.ok);
    host.post("draft", Some("stale write"));
    host.post("add", None);
    host.settle();
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(host.account(), ("signed-out".into(), "".into(), "".into()));
    let ended = host.door.ended().expect("the partition closed");
    assert_eq!(ended.refused + ended.unstored_replies, 1, "{ended:?}");
    stale_refused(&mut host, &profile, generation);

    // Signed in again, Alice's partition holds no trace of the write.
    host.press("sign-in");
    assert_eq!(host.phase(), Phase::Inside);
    assert!(host.notes().is_empty(), "{:?}", host.notes());
}

#[test]
fn another_session_signing_in_again_as_the_same_subject_retires_this_door() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut host, profile) = alice_open(&world);
    let (generation, login) = (host.door.generation(), host.door.snapshot().generation);
    let key = host.door.partition().unwrap().to_owned();

    // Another session signs out and in again as Alice: the same account, a new login.
    let mut session = other(&world);
    session.sign_out().unwrap();
    let request = session.begin_sign_in().unwrap();
    let callback = authorize(&request.authorize_url, "alice").unwrap();
    let outcome = session
        .complete_callback(request.nonce_generation, &callback)
        .unwrap();
    assert!(outcome.ok);

    host.post("draft", Some("stale write"));
    host.post("add", None);
    host.hold = true;
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.door.partition(), Some(key.as_str()));
    assert!(host.door.snapshot().generation > login);
    assert_eq!(host.account().1, "alice");
    stale_refused(&mut host, &profile, generation);
    assert!(host.notes().is_empty(), "{:?}", host.notes());
    // The fresh engine's own request is live under the new login.
    let [fresh]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
    assert!(host.dispatch(&fresh).is_ok());
    assert_eq!(host.profile().as_deref(), Some("alice"));
}

/// A start refused for good is shown in the account record and leaves nothing to wait on.
fn refusal_shown(host: &mut Host<'_>, says: &str) -> Result<(), String> {
    let (state, _, error) = host.account();
    let waiting = !host.door.settled() || host.door.deadline().is_some();
    match (state.as_str(), error.contains(says), waiting) {
        ("signed-in", true, false) => Ok(()),
        shown => Err(format!("{shown:?}: {error}")),
    }
}

#[test]
fn seeded_a_partition_another_session_holds_is_refused_once_and_shown() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut first, _) = alice_open(&world);

    // The link: a second session finds Alice's partition held, goes outside and says so.
    let mut second = world.launch_with(vec![SECRET.into()], Duration::from_secs(60));
    second.settle();
    assert_eq!(second.phase(), Phase::Outside);
    let refused = second
        .door
        .refusal()
        .expect("the start was refused")
        .clone();
    assert!(matches!(refused.why, Why::Store(_)), "{refused:?}");
    refusal_shown(&mut second, "cannot open").unwrap();
    // Writes there are refused, as outside any partition.
    second.add("written in the second session");
    assert!(second.notes().is_empty());
    first.add("written in the first session");
    assert_eq!(first.notes(), ["written in the first session"]);

    // Asked again once the first session has closed, the second opens.
    let generation = second.door.generation();
    drop(first);
    second.door.retry_start(generation.wrapping_add(1));
    assert_eq!(second.door.generation(), generation);
    assert!(second.door.refused_start().is_some());
    second.door.retry_start(generation);
    second.wait_for_lease();
    second.settle();
    assert_eq!(second.phase(), Phase::Inside);
    assert_eq!(second.notes(), ["written in the first session"]);

    // The seed: a refusal the account record does not say is caught.
    let world = World::new();
    let mut signed_out = world.launch();
    signed_out.settle();
    assert!(refusal_shown(&mut signed_out, "cannot open").is_err());
}

#[test]
fn seeded_retry_rechecks_the_record_before_reopening_a_partition() {
    let world = World::new();
    alice_signed_in(&world);
    let (owner, _) = alice_open(&world);
    let mut other = world.launch_with(vec![SECRET.into()], Duration::from_secs(60));
    other.settle();
    assert!(other.door.refused_start().is_some());
    let generation = other.door.generation();
    world.lock(true);
    other.door.retry_start(generation);
    other.settle();
    assert_eq!(other.phase(), Phase::Outside);
    assert!(other.door.refusal().is_some());
    assert!(other.door.refused_start().is_none());
    world.lock(false);
    drop(owner);
}

#[test]
fn seeded_a_silent_partition_start_wakes_the_host_at_its_bound() {
    let world = World::new();
    alice_signed_in(&world);
    let silent = Duration::from_millis(300);

    // The wait starts inside launch_with, after the door reads the login and starts the writer.
    world.gate.arm(Hold::Open);
    let before = Instant::now();
    let mut host = world.launch_with(vec![SECRET.into()], silent);
    let after = Instant::now();
    assert_eq!(host.phase(), Phase::Starting);
    let expected = before + silent..=after + silent;
    let woken_at_bound = |deadline| match deadline {
        Some(at) if expected.contains(&at) => Ok(at),
        other => Err(format!("expected a wake in {expected:?}, got {other:?}")),
    };
    let deadline = woken_at_bound(host.door.deadline()).unwrap();

    world.gate.wait_held();
    host.settle();
    let settled = Instant::now();
    let generation = host.door.generation();
    host.door.retry_start(generation);
    let after_retry = host.door.generation();
    world.gate.release();
    assert_eq!(
        after_retry, generation,
        "the first writer still owns the attempt"
    );
    assert!(
        settled >= deadline,
        "settled at {settled:?} before the deadline {deadline:?}"
    );
    assert_eq!(host.phase(), Phase::Outside);
    let refused = host.door.refusal().expect("the start was refused");
    assert_eq!(refused.why, Why::Silent);
    refusal_shown(&mut host, "did not answer in time").unwrap();

    // The seed: a door whose deadline is only its retry timer leaves the host waiting.
    assert!(woken_at_bound(None).is_err());
}

#[test]
fn a_store_locked_while_signed_in_retires_the_partition_until_it_reads_again() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut host, profile) = alice_open(&world);
    host.add("before the lock");
    let generation = host.door.generation();

    // Locked with a write admitted: the next pump retires the engine; the write and the held
    // profile request are refused, and the account says locked, not signed out.
    world.lock(true);
    host.post("draft", Some("written while locked"));
    host.post("add", None);
    host.settle();
    assert_eq!(host.phase(), Phase::Outside);
    assert_eq!(
        host.account(),
        ("locked".into(), "".into(), "locked".into())
    );
    let ended = host.door.ended().expect("the partition closed");
    assert_eq!(ended.refused + ended.unstored_replies, 1, "{ended:?}");
    stale_refused(&mut host, &profile, generation);
    host.add("outside while locked");
    assert!(host.notes().is_empty());

    // Unlocked, the record reads again and Alice's partition reopens as it was.
    world.lock(false);
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.notes(), ["before the lock"]);
}

/// A pump that returned well before the store's lease wait of two seconds.
fn returned_at_once(waited: Duration) -> Result<(), String> {
    match waited < Duration::from_millis(500) {
        true => Ok(()),
        false => Err(format!("the pump waited {waited:?} for the lease")),
    }
}

#[test]
fn seeded_a_pump_that_waits_for_a_held_credential_lease_stalls_the_host() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut host, profile) = alice_open(&world);
    let mut session = other(&world);

    // The link: the profile's answer is in hand when another holder takes the lease. The
    // pump returns at once, posts nothing, and asks to be pumped again soon; the answer is
    // held, not delivered. Once the lease is free the write goes on and the answer arrives.
    let mut sent = Vec::new();
    let pending = host.door.dispatch(&profile, |out| send(&mut sent, out));
    let reply = pending.ok().unwrap().reply();
    let held = world.store.lease().unwrap();
    host.post("draft", Some("after the lease"));
    host.post("add", None);
    let began = Instant::now();
    check_quiet_turn(&world, &mut host);
    returned_at_once(began.elapsed()).unwrap();
    assert!(!host.door.settled() && host.door.deadline().is_some());
    assert_eq!(
        host.door.deliver(profile.capability(), reply),
        Verdict::Queued
    );
    host.door.pump();
    assert_ne!(host.profile().as_deref(), Some("alice"));
    drop(held);
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.notes(), ["after the lease"]);
    assert_eq!(host.profile().as_deref(), Some("alice"));
    drop(host);

    // A request with a literal credential header, held while another holder has the lease:
    // its dispatch sends nothing and the door keeps it, hands out no work while the lease is
    // held, and sends it once the lease is free.
    let literal = "literal-0123456789abcdef";
    let sealed = "\"Bearer {secret:auth.access_token}\"";
    let bearing = World::with(|source| source.replace(sealed, &format!("\"Bearer {literal}\"")));
    alice_signed_in(&bearing);
    let (mut host, who) = alice_open(&bearing);
    let held = bearing.store.lease().unwrap();
    let mut called = false;
    let delayed = host.door.dispatch(&who, |_| called = true);
    assert_eq!(delayed.err(), Some(Verdict::Delayed));
    assert!(!called && host.door.take_outbound().requests.is_empty());
    drop(held);
    let [again]: [_; 1] = host.door.take_outbound().requests.try_into().unwrap();
    assert!(host.dispatch(&again).is_ok());
    let carried = host.last_bearer();
    assert_eq!(carried.as_deref(), Some(literal));

    // The seed: a pump that reads the record through the waiting lease.
    let held = world.store.lease().unwrap();
    let began = Instant::now();
    let _ = session.load_initial();
    drop(held);
    assert!(returned_at_once(began.elapsed()).is_err());
}

#[test]
fn a_partition_this_door_closed_and_another_session_took_is_refused_at_once() {
    let world = World::new();
    alice_signed_in(&world);
    let (mut first, _) = alice_open(&world);

    // The first door closes its own partition, cleanly.
    first.press("sign-out");
    assert_eq!(first.phase(), Phase::Outside);
    assert!(first.door.ended().is_some());

    // A second session signs Alice in and holds her partition.
    let mut second = world.launch();
    second.settle();
    second.press("sign-in");
    assert_eq!(second.phase(), Phase::Inside);

    // The first door sees her login and finds the partition held by another: it says so at
    // once, with no retry of a lease it no longer owns.
    let began = Instant::now();
    first.settle_local();
    let waited = began.elapsed();
    assert_eq!(first.phase(), Phase::Outside);
    let refused = first.door.refusal().expect("the start was refused");
    let busy = Why::Store(Refused::Store(Refusal::Busy));
    assert_eq!(refused.why, busy, "{refused:?}");
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    refusal_shown(&mut first, "cannot open").unwrap();
}

/// The Notebook with a source any login asks for, signed out too: the provider's status.
fn with_status(source: String) -> String {
    let url = source.split("url ").nth(1).unwrap().lines().next().unwrap();
    let status = format!("source status() as shape Profile\n  url {url}\n\n");
    let resource = "  resource status = status() as shape Profile\n  resource profile =";
    source
        .replacen("source whoAmI()", &format!("{status}source whoAmI()"), 1)
        .replacen("  resource profile =", resource, 1)
}

#[test]
fn a_login_write_that_failed_leaves_the_engines_requests_live() {
    let world = World::with(with_status);
    let mut host = world.launch();
    host.hold = true;
    host.settle();
    let [mut status]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();

    // Signed out, a write of the login fails: a sign-out's write of the record refused before
    // it wrote, or written with its durability unknown; a sign-in's credential refused after
    // its record was staged. The next pump reads the record again, and an engine whose
    // record was written, whatever its login, opens again under it. Each time, the signed-out
    // engine's request is dispatched and its answer delivered.
    let failures = [
        ("sign-out", "auth.session", Fail::Refused),
        ("sign-out", "auth.session", Fail::Unconfirmed),
        ("sign-in", "auth.slot.", Fail::Refused),
    ];
    for (press, name, fail) in failures {
        world.store.backend().fail_write(name, fail);
        host.press(press);
        let written = world.session_record().is_some();
        assert_eq!(written, (name, fail) != ("auth.session", Fail::Refused));
        assert_eq!(host.account().0, "signed-out", "{press} {fail:?}");
        if let Some(fresh) = host.held.pop() {
            status = fresh;
        }
        let delivered = host.dispatch(&status);
        assert_eq!(delivered, Ok(Verdict::Accepted), "{press} {fail:?}");
    }
    assert_eq!(host.sent.len(), 3);
}

#[cfg(unix)]
#[test]
fn a_childs_copy_of_the_lock_file_does_not_extend_a_credential_lease() {
    let dir = tempfile::tempdir().unwrap();
    let store = FileStore::open(dir.path());
    let lease = store.lease_within(Duration::ZERO).unwrap();
    let _inherited = lease.lock.try_clone().unwrap();
    assert!(matches!(
        store.try_lease(),
        Err(exact_secrets::SecretError::Busy)
    ));
    drop(lease);
    store.try_lease().unwrap();
}

/// The lease, once a hook took it as another process would; dropping it lets it go.
type Holder = Arc<Mutex<Option<File>>>;

/// A dispatch that came back at once, kept its work, and asks to be pumped again.
fn delayed_unsent(waited: Duration, verdict: Option<Verdict>, called: bool) -> Result<(), String> {
    match (returned_at_once(waited), verdict, called) {
        (Ok(()), Some(Verdict::Delayed), false) => Ok(()),
        seen => Err(format!("the dispatch under a held lease: {seen:?}")),
    }
}

#[test]
fn seeded_a_dispatch_that_waits_for_a_lease_taken_after_its_first_read_stalls_the_host() {
    let world = World::new();
    alice_signed_in(&world);

    // The link: another holder takes the lease after the dispatch's first read of the record,
    // before the bearer is read or, once it is, before the hand-off. Each time the dispatch
    // returns at once, sends nothing and is `Delayed`; the door keeps the work, hands none
    // out and asks to be pumped again soon; once the lease is free the work goes out again
    // and its answer arrives.
    for (skip, when) in [(1, "before the bearer"), (2, "before the hand-off")] {
        let (mut host, who) = alice_open(&world);
        let holder = Holder::default();
        let (slot, beside) = (holder.clone(), FileStore::open(world.credentials.path()));
        let take = move || *slot.lock().unwrap() = Some(beside.hold());
        world.store.backend().before_lease(skip, take);
        let mut called = false;
        let began = Instant::now();
        let delayed = host.door.dispatch(&who, |_| called = true);
        delayed_unsent(began.elapsed(), delayed.err(), called).unwrap();
        assert!(holder.lock().unwrap().is_some(), "{when}");
        assert!(!host.door.settled(), "{when}");
        assert!(host.door.deadline().is_some(), "{when}");
        assert!(host.door.take_work().is_empty(), "{when}");
        holder.lock().unwrap().take();
        let [again]: [_; 1] = host.door.take_work().try_into().unwrap();
        assert_eq!(host.dispatch(&again), Ok(Verdict::Accepted), "{when}");
        assert_eq!(host.profile().as_deref(), Some("alice"), "{when}");
    }

    // The seed: the bearer read through the waiting lease while another holds it.
    let session = other(&world);
    let held = FileStore::open(world.credentials.path()).hold();
    let began = Instant::now();
    let read = session.read_secret_for_header(SECRET);
    let waited = began.elapsed();
    drop(held);
    assert_eq!(read.err(), Some(AuthError::StorageBusy));
    assert!(delayed_unsent(waited, Some(Verdict::Delayed), false).is_err());
}

/// Alice's door with its status and profile requests answered, the answers queued while
/// another holder had the lease: the two works and the lease's holder, let go.
fn two_queued(world: &World) -> (Host<'_>, [DoorWork; 2]) {
    alice_signed_in(world);
    let mut host = world.launch();
    host.hold = true;
    host.settle();
    host.hold = false;
    let mut works = std::mem::take(&mut host.held);
    works.sort_by_key(|work| work.target() == "profile");
    let [status, profile]: [_; 2] = works.try_into().unwrap();
    let mut sent = Vec::new();
    let replies = [&status, &profile].map(|work| {
        let pending = host.door.dispatch(work, |out| send(&mut sent, out));
        (work.capability().clone(), pending.ok().unwrap().reply())
    });
    let held = FileStore::open(world.credentials.path()).hold();
    for (capability, reply) in replies {
        assert_eq!(host.door.deliver(&capability, reply), Verdict::Queued);
    }
    drop(held);
    (host, [status, profile])
}

/// The second queued reply, the profile's, did not reach the engine that asked for it.
fn second_unseen(shown: Option<&str>) -> Result<(), String> {
    match shown {
        Some("alice") => Err("a reply after another session's sign-out was shown".into()),
        _ => Ok(()),
    }
}

/// Sign out through another handle before the third lease the door asks for: after its
/// first read and the first reply's delivery. With `hold`, the lease is then held.
fn sign_out_before_second(world: &World, hold: bool) -> Holder {
    let holder = Holder::default();
    let (slot, dir, auth) = (
        holder.clone(),
        world.credentials.path().to_owned(),
        world.auth(),
    );
    world.store.backend().before_lease(2, move || {
        let store = SharedStore::new(Hooked::over(&dir));
        assert!(other_over(&store, auth).sign_out().unwrap().ok);
        if hold {
            *slot.lock().unwrap() = Some(FileStore::open(&dir).hold());
        }
    });
    holder
}

#[test]
fn seeded_queued_replies_checked_once_deliver_one_after_another_sessions_sign_out() {
    let world = World::with(with_status);

    // The link: two replies are queued. Another session signs out through its own handle
    // between the first's delivery and the second's, and takes the lease. The second reply is
    // checked under the lease as it goes in: it stays queued, the engine never sees it, and
    // the door asks to be pumped again; once the lease is free the door retires the engine
    // and the reply is discarded.
    let (mut host, _) = two_queued(&world);
    let holder = sign_out_before_second(&world, true);
    host.door.pump();
    assert_eq!(host.phase(), Phase::Inside);
    second_unseen(host.profile().as_deref()).unwrap();
    assert!(!host.door.settled() && host.door.deadline().is_some());
    holder.lock().unwrap().take();
    host.settle();
    assert_eq!(host.account().0, "signed-out");
    drop(host);

    // Without the lease held, the second reply finds the persisted login moved, is
    // discarded, and the same pump retires the engine.
    let (mut host, _) = two_queued(&world);
    sign_out_before_second(&world, false);
    host.door.pump();
    assert_ne!(host.phase(), Phase::Inside);
    host.settle();
    assert_eq!(host.account().0, "signed-out");
    drop(host);

    // The seed: the revision a controller last read, which a check that does not read the
    // record again compares, still says Alice after another handle signs her out.
    alice_signed_in(&world);
    let session = other_over(&world.store, world.auth());
    let cached = session.committed();
    assert!(other(&world).sign_out().unwrap().ok);
    let shown = (session.committed() == cached).then_some("alice");
    assert!(second_unseen(shown).is_err());
}

/// After a reply was lost to an unreadable record: the door's generation rose by `rose`, and
/// the engine that lost it, when still shown, shows `profile`.
fn lost_reply_retires(rose: u64, profile: Option<&str>) -> Result<(), String> {
    match (rose, profile) {
        (1, None) => Ok(()),
        seen => Err(format!("an engine that lost a reply: {seen:?}")),
    }
}

#[test]
fn seeded_a_reply_lost_to_an_unreadable_record_retires_its_engine() {
    let world = World::with(with_status);

    // The link: of two queued replies, the first's check under the lease finds the record
    // unreadable, once, and the read after it finds the login unmoved. The first reply is
    // discarded and its engine retires at once: the second reply is refused, never reaching
    // it, and a fresh engine opens under the same login and asks for both again.
    let (mut host, _) = two_queued(&world);
    let (before, asked) = (host.door.generation(), host.sent.len());
    world.store.backend().fail_lease(1);
    host.door.pump();
    let rose = host.door.generation() - before;
    let shown = (host.phase() == Phase::Inside)
        .then(|| host.profile())
        .flatten();
    lost_reply_retires(rose, shown.as_deref()).unwrap();
    host.settle();
    assert_eq!(host.phase(), Phase::Inside);
    assert_eq!(host.door.generation(), before + 1);
    assert_eq!(host.account().0, "signed-in");
    assert_eq!(host.profile().as_deref(), Some("alice"));
    assert_eq!(host.sent.len(), asked + 2, "the fresh engine asks for both");
    drop(host);

    // The seed: a door that retires its engine only when the record moved. The read after
    // the unreadable one finds the revision the engine opened under.
    alice_signed_in(&world);
    let mut session = other_over(&world.store, world.auth());
    let opened = session.committed();
    world.store.backend().fail_lease(0);
    assert!(session.try_follow_store().is_err());
    assert!(session.try_follow_store().is_ok());
    let rose = u64::from(session.committed() != opened);
    assert!(lost_reply_retires(rose, None).is_err());
}
