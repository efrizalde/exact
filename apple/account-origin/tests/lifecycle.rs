//! The Apple account origin over the Keychain store's Security double, the loopback provider
//! and the native store (LLP 1172.026.006 §8, LLP 1172.009 E5, E11, E15, LLP 1146 D2): a cold
//! launch signed out makes no directory; a sign-in through the sheet opens the account's
//! partition, and a bearer request answered 401 waits on one refresh and is sent again once; a
//! relaunch with the provider gone shows the kept note in the text of the first revision it
//! presents, with no request handed to the carrier, one whose profile cannot be fetched shows
//! it before and after the fetch fails, and one whose access token expired shows it while the
//! refresh is held; a cold launch, before first unlock too, and an unlock call the Keychain on
//! the origin's own threads, never on the pumping thread, as the door opens or reloads; a
//! sign-out through another handle while the origin starts sends nothing under the retired
//! login; an unlock heard while the door opens is read once it has; each account sees only its
//! own notes; a wake before first unlock reads `locked`, keeps the Keychain, and opens the
//! account once protected data is available; a prewarmed launch reads nothing until the app is
//! active; the door opens without waiting for a lease another handle holds, and follows the
//! login once it is let go; while a request is in flight with no deadline the host waits for
//! its wake; every change of login, a sign-out through another handle included, shows a new
//! mount, and a view or an answer of a retired one is refused; a retired mount's request in
//! flight, and a retired sign-in's token exchange, are cancelled at the carrier by their ids.
//! Each law has a seed it refuses.
mod support;
use exact_apple_account_origin::{wait_ns, AccountOrigin, Carrier, Request, Startup, Trying};
use exact_auth_door::Phase;
use exact_secrets::{
    CredentialLease, Flight, LeasedBackend, SecretError, TypedBackend, LEASE_WAIT,
};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use support::*;

/// Signed out, nothing under the support directory and no partition writer.
fn signed_out_cold(world: &World) -> Host {
    let mut host = world.launch(Startup::Active);
    assert_eq!(host.phase(), Some(Phase::Outside));
    assert_eq!(host.account().0, "signed-out");
    assert_eq!(entries(&world.support()), Vec::<std::path::PathBuf>::new());
    host
}

#[test]
fn a_sign_in_survives_a_401_with_one_refresh() {
    let world = World::new();
    let mut host = signed_out_cold(&world);
    // The account signs in; its first bearer request is held until its token has expired.
    host.carrier.hold.store(true, SeqCst);
    host.sign_in("acct-a");
    assert_eq!(host.phase(), Some(Phase::Inside));
    assert_eq!(host.account(), ("signed-in".into(), "acct-a".into()));
    assert_eq!(host.carrier.sheets(), 1);
    assert_eq!(host.carrier.held(), 1, "the profile request is held");
    world.provider().expire_access();
    host.carrier.release();
    host.settle();
    // The 401 waited on one refresh and was sent again once, with the rotated token.
    assert_eq!(world.provider().refreshes(), 1);
    let bearers = host.carrier.bearers();
    assert_eq!(bearers.len(), 2, "{bearers:?}");
    assert_ne!(bearers[0], bearers[1]);
    assert_eq!(host.profile().as_deref(), Some("acct-a"));
    host.add("first");
    assert_eq!(host.notes(), ["first"]);
}

/// A cold launch with a kept login and the provider gone, its host presenting each first
/// revision with no rows when `blank`: what its first presented revision showed, what it showed
/// once it settled and how many requests and sheets it handed to the carrier, held ones
/// included.
fn offline_relaunch(world: &World, blank: bool) -> (First, Vec<String>, usize, usize) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("first");
    drop(host);
    world.let_go();
    world.stop_idp();
    let mut relaunch = world.launch(Startup::Prewarming);
    relaunch.blank = blank;
    relaunch.carrier.hold.store(true, SeqCst);
    assert_eq!(relaunch.carrier.handed(), 0);
    relaunch.origin.activate();
    relaunch.settle();
    assert_eq!(relaunch.phase(), Some(Phase::Inside));
    let first = relaunch.first.remove(0);
    let carrier = &relaunch.carrier;
    let (handed, sheets) = (carrier.handed(), carrier.sheets());
    (first, relaunch.notes(), handed, sheets)
}

/// A relaunch of an app that asks for nothing at launch shows its kept note in the text of the
/// first revision it presents, and once settled, having handed nothing to the carrier.
fn local_law(
    frame: &[String],
    notes: &[String],
    handed: usize,
    sheets: usize,
) -> Result<(), String> {
    let shown = frame.iter().any(|text| text == "first");
    match (shown, notes, handed, sheets) {
        (true, [note], 0, 0) if note == "first" => Ok(()),
        seen => Err(format!(
            "a cold launch showed nothing first or reached the network: {frame:?}, {seen:?}"
        )),
    }
}

#[test]
fn an_offline_relaunch_opens_the_local_partition_with_nothing_handed_to_the_carrier() {
    let (first, notes, handed, sheets) = offline_relaunch(&World::local(), false);
    local_law(&first.frame, &notes, handed, sheets).unwrap();
}

#[test]
fn seeded_profile_request_at_launch_is_counted() {
    // The seed: an app that asks for its profile at launch; its request is held, and counted.
    let (first, notes, handed, sheets) = offline_relaunch(&World::new(), false);
    assert_eq!(handed, 1, "the held profile request was not counted");
    assert!(
        local_law(&first.frame, &notes, handed, sheets).is_err(),
        "the law passed a request"
    );
}

#[test]
fn seeded_blank_first_revision_is_refused() {
    // The seed: a host that presents the first revision with no rows, while the engine's slot
    // already holds the kept note.
    let (first, notes, handed, sheets) = offline_relaunch(&World::local(), true);
    assert_eq!(first.slot, ["first"], "the slot was not populated");
    assert_eq!(first.frame, Vec::<String>::new());
    assert!(
        local_law(&first.frame, &notes, handed, sheets).is_err(),
        "the law passed a blank first revision beside a populated slot"
    );
}

/// Where a launch called the Keychain while the door opened or reloaded: how many calls the
/// pumping thread made, and how many the origin's own threads made.
fn off_main_law(pumping: usize, elsewhere: usize) -> Result<(), String> {
    match (pumping, elsewhere) {
        (0, 1..) => Ok(()),
        seen => Err(format!("the pumping thread called the Keychain: {seen:?}")),
    }
}

/// The Keychain calls made on the pumping thread and elsewhere since `before`.
fn calls_since(world: &World, before: (usize, usize)) -> (usize, usize) {
    let all = world.keychain.threads.lock().unwrap();
    let here = std::thread::current().id();
    let pumping = all.iter().filter(|(_, thread)| *thread == here).count();
    (pumping - before.0, all.len() - pumping - before.1)
}

fn calls_now(world: &World) -> (usize, usize) {
    calls_since(world, (0, 0))
}

/// A kept login with one note, then a cold launch as the production entry begins it, before
/// first unlock when `locked`: the host, and the Keychain calls made on the pumping thread and
/// elsewhere until the pump that opens the door returned.
fn cold_open(world: &World, locked: bool) -> (Host, (usize, usize)) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("first");
    drop(host);
    world.let_go();
    world.keychain.locked.store(locked, SeqCst);
    let before = calls_now(world);
    let mut host = world.begin();
    host.wait_after(0);
    host.origin.pump();
    let calls = calls_since(world, before);
    (host, calls)
}

#[test]
fn a_cold_launch_calls_the_keychain_on_the_start_thread_only() {
    let world = World::local();
    let (mut host, (pumping, elsewhere)) = cold_open(&world, false);
    assert!(host.origin.active() && host.origin.partition().is_some());
    off_main_law(pumping, elsewhere).unwrap();
    host.settle();
    assert_eq!(host.account(), ("signed-in".into(), "acct-a".into()));
    assert_eq!(host.notes(), ["first"]);
}

#[test]
fn a_cold_launch_before_first_unlock_calls_the_keychain_on_the_start_thread_only() {
    let world = World::local();
    let (mut host, (pumping, elsewhere)) = cold_open(&world, true);
    assert!(host.origin.active());
    off_main_law(pumping, elsewhere).unwrap();
    host.settle();
    assert_eq!(host.account().0, "locked");
}

#[test]
fn seeded_open_reading_on_the_pumping_thread_is_refused() {
    // The seed: an origin that opens the store and loads the kept login on the pumping thread,
    // before first unlock and after it.
    for locked in [false, true] {
        let world = World::local();
        let mut host = world.launch(Startup::Active);
        host.sign_in("acct-a");
        drop(host);
        world.let_go();
        world.keychain.locked.store(locked, SeqCst);
        let before = calls_now(&world);
        let host = world.launch(Startup::Active);
        let (pumping, elsewhere) = calls_since(&world, before);
        assert!(pumping > 0, "the seed called nothing");
        assert!(
            off_main_law(pumping, elsewhere).is_err(),
            "the law passed a call on the pumping thread"
        );
        drop(host);
    }
}

/// A kept login whose app asks for its profile at launch; another handle signs it out after
/// the origin's start thread read the store and before the pump that lands that read. With
/// `stale`, a seed, every pump is answered from that read, as an origin that kept it past the
/// door's open would. The bearers sent, and the account the door shows.
fn signed_out_while_starting(world: &World, stale: bool) -> (Vec<String>, String) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    drop(host);
    world.let_go();
    let read = exact_apple_account_origin::prime(&Arc::new(world.backend()), world.auth());
    let mut host = world.begin();
    host.wait_after(0);
    world.sign_out_elsewhere();
    if !stale {
        host.settle();
        return (host.carrier.bearers(), host.account().0);
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while host.carrier.bearers().is_empty() && Instant::now() < deadline {
        let seen = host.signal.count();
        let store: *const Trying<Backend> = host
            .origin
            .store()
            .map_or(std::ptr::null(), |s| s.backend());
        if store.is_null() {
            host.origin.pump();
        } else {
            // SAFETY: the store is boxed, set once and lives as long as the origin.
            let store = unsafe { &*store };
            store.prime(read.clone());
            store.trying(|| host.origin.pump());
        }
        host.present();
        host.signal
            .after(seen, Instant::now() + Duration::from_millis(50));
    }
    (host.carrier.bearers(), host.account().0)
}

/// After another handle signed the account out, no request left under its login, and the door
/// shows it signed out.
fn retired_login_law(bearers: &[String], state: &str) -> Result<(), String> {
    match (bearers, state) {
        ([], "signed-out") => Ok(()),
        seen => Err(format!("a request left under a retired login: {seen:?}")),
    }
}

#[test]
fn a_sign_out_while_the_origin_starts_sends_nothing_under_the_retired_login() {
    let (bearers, state) = signed_out_while_starting(&World::new(), false);
    retired_login_law(&bearers, &state).unwrap();
}

#[test]
fn seeded_start_read_kept_past_the_open_is_refused() {
    let (bearers, state) = signed_out_while_starting(&World::new(), true);
    assert!(!bearers.is_empty(), "the seed sent nothing");
    assert!(
        retired_login_law(&bearers, &state).is_err(),
        "the law passed a request under the retired login"
    );
}

/// A cold launch whose kept access token has expired, the refresh its profile request waits on
/// held at the carrier, its host presenting only when `presents` says so: the ids of the token
/// requests held once it settled, and what the first presented revision showed.
fn expired_relaunch(world: &World, presents: fn(&Origin) -> bool) -> (Vec<u64>, Option<First>) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("first");
    drop(host);
    world.let_go();
    world.until_expired();
    let mut relaunch = world.begin();
    relaunch.presents = presents;
    relaunch.carrier.hold_tokens.store(true, SeqCst);
    relaunch.settle();
    let held = relaunch.carrier.held_tokens();
    let first = (!relaunch.first.is_empty()).then(|| relaunch.first.remove(0));
    if presents(&relaunch.origin) {
        relaunch.carrier.release();
        relaunch.settle();
        assert_eq!(relaunch.profile().as_deref(), Some("acct-a"));
    }
    (held, first)
}

/// The kept note shows in the first presented revision while the refresh is still held.
fn refresh_law(held: &[u64], first: Option<&First>) -> Result<(), String> {
    let frame = first.map(|first| &first.frame[..]).unwrap_or_default();
    match (held, frame.iter().any(|text| text == "first")) {
        ([_], true) => Ok(()),
        seen => Err(format!(
            "a held refresh kept the notes off screen: {seen:?}, {frame:?}"
        )),
    }
}

#[test]
fn an_expired_bearer_waiting_on_its_refresh_shows_the_kept_notes_first() {
    let (held, first) = expired_relaunch(&World::expiring(), |_| true);
    refresh_law(&held, first.as_ref()).unwrap();
}

#[test]
fn seeded_mount_waiting_on_the_refresh_is_refused() {
    // The seed: a host that shows the account's engine only once the origin has settled.
    let (held, first) = expired_relaunch(&World::expiring(), Origin::settled);
    assert_eq!(held.len(), 1, "the seed held no refresh");
    assert!(
        refresh_law(&held, first.as_ref()).is_err(),
        "the law passed a blank screen behind a refresh"
    );
}

#[test]
fn a_relaunch_whose_profile_cannot_be_fetched_shows_its_notes_before_and_after() {
    let world = World::new();
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("first");
    drop(host);
    world.let_go();
    world.stop_idp();
    let mut relaunch = world.launch(Startup::Prewarming);
    relaunch.carrier.hold.store(true, SeqCst);
    relaunch.origin.activate();
    relaunch.settle();
    // The notes show while the profile request has not run.
    assert_eq!(
        (relaunch.carrier.handed(), relaunch.carrier.sends()),
        (1, 0)
    );
    assert_eq!(relaunch.notes(), ["first"]);
    // It runs and fails, offline: the notes still show, and no refresh was asked for.
    relaunch.carrier.release();
    relaunch.settle();
    assert_eq!(relaunch.carrier.sends(), 1);
    assert_eq!(relaunch.carrier.tokens.load(SeqCst), 0);
    assert_ne!(relaunch.profile().as_deref(), Some("acct-a"));
    assert_eq!(relaunch.notes(), ["first"]);
}

#[test]
fn each_account_sees_only_its_own_notes() {
    let world = World::new();
    let mut host = signed_out_cold(&world);
    host.sign_in("acct-a");
    host.add("note of a");
    host.press("sign-out");
    assert_eq!(host.account().0, "signed-out");
    assert_eq!(host.notes(), Vec::<String>::new());
    host.sign_in("acct-b");
    assert_eq!(host.account(), ("signed-in".into(), "acct-b".into()));
    assert_eq!(host.notes(), Vec::<String>::new(), "b sees none of a's");
    host.add("note of b");
    host.press("sign-out");
    host.sign_in("acct-a");
    assert_eq!(host.notes(), ["note of a"]);
}

/// A wake before first unlock: the account reads `locked` and the Keychain keeps every item;
/// once unlocked, the account is signed in again and its notes show.
fn locked_law(
    locked: (&str, usize),
    kept: usize,
    unlocked: (&str, Vec<String>),
) -> Result<(), String> {
    match (locked, unlocked) {
        (("locked", items), ("signed-in", notes)) if items == kept && notes == ["kept"] => Ok(()),
        seen => Err(format!(
            "a locked wake lost its login: {seen:?}, {kept} items kept"
        )),
    }
}

/// An account signed in with one note, then a wake before first unlock.
fn locked_wake(world: &World) -> (Host, usize) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("kept");
    drop(host);
    world.let_go();
    let kept = world.items();
    world.keychain.locked.store(true, SeqCst);
    let host = world.launch(Startup::Active);
    (host, kept)
}

/// Protected data becomes available: the store is read on the origin's own thread, and the
/// pump after its wake reloads the door, reading nothing on the pumping thread.
fn unlock(world: &World, host: &mut Host) -> (String, Vec<String>) {
    world.keychain.locked.store(false, SeqCst);
    let (seen, before) = (host.signal.count(), calls_now(world));
    host.origin.protected_data_available();
    host.wait_after(seen);
    host.origin.pump();
    let (pumping, elsewhere) = calls_since(world, before);
    off_main_law(pumping, elsewhere).unwrap();
    host.settle();
    (host.account().0, host.notes())
}

#[test]
fn a_wake_before_first_unlock_reads_locked_and_opens_the_account_once_protected_data_is_available()
{
    let world = World::new();
    let (mut host, kept) = locked_wake(&world);
    assert_eq!(host.phase(), Some(Phase::Outside));
    let locked = (host.account().0, world.items());
    let unlocked = unlock(&world, &mut host);
    assert_eq!(host.phase(), Some(Phase::Inside));
    locked_law((&locked.0, locked.1), kept, (&unlocked.0, unlocked.1)).unwrap();
}

#[test]
fn seeded_locked_wake_clearing_session_is_caught() {
    // The seed: a host that takes `locked` for signed out and clears the Keychain.
    let world = World::new();
    let (mut host, kept) = locked_wake(&world);
    let state = host.account().0;
    world.keychain.items.lock().unwrap().clear();
    let locked = (state, world.items());
    let unlocked = unlock(&world, &mut host);
    let refused = locked_law((&locked.0, locked.1), kept, (&unlocked.0, unlocked.1));
    assert!(refused.is_err(), "the law passed a cleared login");
}

/// A kept login with one note, then a cold launch before first unlock whose start thread read
/// the store `locked`; protected data becomes available before the pump that lands that read,
/// and the origin hears it when `heard`. The Keychain calls the pumping thread made from that
/// pump to the one after its wake, then the account the door shows once settled, and its notes.
fn unlocked_while_starting(world: &World, heard: bool) -> (usize, String, Vec<String>) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("kept");
    drop(host);
    world.let_go();
    world.keychain.locked.store(true, SeqCst);
    let mut host = world.begin();
    host.wait_after(0);
    world.keychain.locked.store(false, SeqCst);
    if heard {
        host.origin.protected_data_available();
    }
    let (seen, before) = (host.signal.count(), calls_now(world));
    host.origin.pump();
    host.wait_after(seen);
    host.origin.pump();
    let (pumping, _) = calls_since(world, before);
    host.settle();
    let state = host.account().0;
    let notes = match state.as_str() {
        "signed-in" => host.notes(),
        _ => Vec::new(),
    };
    (pumping, state, notes)
}

/// An unlock heard while the door was opening is read off the pumping thread once it has, and
/// the account opens with its notes.
fn retained_law(pumping: usize, state: &str, notes: &[String]) -> Result<(), String> {
    match (pumping, state, notes) {
        (0, "signed-in", [note]) if note == "kept" => Ok(()),
        seen => Err(format!("an unlock heard while opening was lost: {seen:?}")),
    }
}

#[test]
fn an_unlock_heard_while_the_door_opens_opens_the_account() {
    let (pumping, state, notes) = unlocked_while_starting(&World::new(), true);
    retained_law(pumping, &state, &notes).unwrap();
}

#[test]
fn seeded_unlock_lost_while_opening_is_refused() {
    // The seed: an origin that drops a notice heard before its door opened, which leaves the
    // reload to the pumping thread's own read of the store.
    let (pumping, state, notes) = unlocked_while_starting(&World::new(), false);
    assert!(pumping > 0, "the seed's pump called nothing");
    assert!(
        retained_law(pumping, &state, &notes).is_err(),
        "the law passed a lost unlock"
    );
}

/// While the system prewarms the app nothing reads the Keychain and nothing is made under the
/// support directory.
fn prewarm_law(calls: &[&str], made: &[std::path::PathBuf]) -> Result<(), String> {
    match (calls, made) {
        ([], []) => Ok(()),
        seen => Err(format!("a prewarmed launch read or wrote: {seen:?}")),
    }
}

/// An account signed in on an earlier launch; the Keychain's calls counted from now.
fn kept_login(world: &World) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    drop(host);
    world.let_go();
    world.keychain.calls.lock().unwrap().clear();
    std::fs::remove_dir_all(world.support()).unwrap();
    std::fs::create_dir(world.support.path()).unwrap();
}

#[test]
fn a_prewarmed_launch_reads_nothing_until_the_app_is_active() {
    let world = World::new();
    kept_login(&world);
    let mut host = world.launch(Startup::Prewarming);
    host.settle();
    let calls = world.keychain.calls.lock().unwrap().clone();
    prewarm_law(&calls, &entries(&world.support())).unwrap();
    assert!(!host.origin.active() && host.origin.mount() == 0);
    host.origin.activate();
    host.settle();
    assert!(!world.keychain.calls.lock().unwrap().is_empty());
    assert_eq!(host.phase(), Some(Phase::Inside));
    assert_eq!(host.account(), ("signed-in".into(), "acct-a".into()));
}

#[test]
fn seeded_prewarm_reading_keychain_is_caught() {
    // The seed: a host that ignores `ActivePrewarm` and launches as though active.
    let world = World::new();
    kept_login(&world);
    let host = world.launch(Startup::Active);
    let calls = world.keychain.calls.lock().unwrap().clone();
    let refused = prewarm_law(&calls, &entries(&world.support()));
    assert!(refused.is_err(), "the law passed a prewarmed read");
    drop(host);
}

#[test]
fn every_change_of_login_shows_a_new_mount_and_a_retired_one_is_refused() {
    let world = World::new();
    let mut host = world.launch(Startup::Active);
    let mut mounts = vec![host.origin.mount()];
    let mut seen = |host: &mut Host| {
        let mount = host.origin.mount();
        assert!(mount > *mounts.last().unwrap(), "{mounts:?} then {mount}");
        mounts.push(mount);
    };
    host.sign_in("acct-a");
    seen(&mut host);
    host.press("sign-out");
    seen(&mut host);
    host.sign_in("acct-b");
    seen(&mut host);
    // The account signs out in another process, through its own handle on the Keychain.
    world.sign_out_elsewhere();
    host.settle();
    seen(&mut host);
    assert_eq!(host.account().0, "signed-out");

    // A view of a retired mount is refused, and so is an answer to its request.
    host.carrier.hold.store(true, SeqCst);
    host.sign_in("acct-a");
    let retired = host.origin.mount();
    // SAFETY: the origin outlives the view, which is freed below.
    let view = unsafe { AccountOrigin::view((&mut host.origin).into()) };
    assert!(host.origin.engine_for(retired).is_ok());
    let (held, stale) = (host.carrier.held_ids(), host.origin.stale());
    host.press("sign-out");
    assert_ne!(host.origin.mount(), retired);
    assert!(host.origin.engine_for(retired).is_err());
    // SAFETY: the view was made from this origin, which outlives it.
    unsafe {
        assert!(!exact_apple_account_origin::exact_account_view_run(view));
        let mut len = 0;
        let error = exact_apple_account_origin::exact_account_view_error(view, &mut len);
        let error = std::str::from_utf8(std::slice::from_raw_parts(error, len)).unwrap();
        assert!(error.starts_with("StaleGeneration"), "{error}");
        exact_apple_account_origin::exact_account_view_free(view);
    }
    // The retired mount's request was cancelled at the carrier, and its answer refused.
    assert!(!held.is_empty(), "nothing was held");
    assert_eq!(host.carrier.cancels(), held);
    assert!(
        host.origin.stale() > stale,
        "the cancelled answer reached the door"
    );
}

/// A retired mount's requests in flight: the ids held as it retired, the ids the origin
/// cancelled, and how many the carrier still holds.
fn retired_in_flight(world: &World) -> (Vec<u64>, Vec<u64>, usize) {
    let mut host = world.launch(Startup::Active);
    host.carrier.hold.store(true, SeqCst);
    host.sign_in("acct-a");
    let held = host.carrier.held_ids();
    host.press("sign-out");
    (held, host.carrier.cancels(), host.carrier.held())
}

/// Every request the retired mount had in flight was cancelled, once, and none is left.
fn cancel_law(held: &[u64], cancelled: &[u64], left: usize) -> Result<(), String> {
    match (!held.is_empty() && held == cancelled, left) {
        (true, 0) => Ok(()),
        _ => Err(format!(
            "a retired request kept transferring: held {held:?}, cancelled {cancelled:?}, {left} left"
        )),
    }
}

/// A sign-in whose token exchange is held, then a sign-out: the ids of the token requests held
/// as it began, and the ids the origin cancelled.
fn retired_exchange(world: &World) -> (Vec<u64>, Vec<u64>) {
    let mut host = signed_out_cold(world);
    host.carrier.hold_tokens.store(true, SeqCst);
    host.sign_in("acct-a");
    let held = host.carrier.held_tokens();
    host.press("cancel-sign-in");
    assert_eq!(host.carrier.held(), 0, "the exchange was left held");
    (held, host.carrier.cancels())
}

/// The exchange carried an id of its own, and the origin cancelled it by that id.
fn exchange_law(held: &[u64], cancelled: &[u64]) -> Result<(), String> {
    match held {
        [id] if *id != 0 && cancelled.contains(id) => Ok(()),
        _ => Err(format!(
            "a retired exchange kept transferring: held {held:?}, cancelled {cancelled:?}"
        )),
    }
}

#[test]
fn a_retired_sign_in_cancels_its_token_exchange_by_its_own_id() {
    let (held, cancelled) = retired_exchange(&World::new());
    exchange_law(&held, &cancelled).unwrap();
}

#[test]
fn seeded_exchange_left_in_flight_is_refused() {
    // The seeds: an origin that tells the carrier nothing when an attempt retires, and token
    // requests all numbered 0.
    let (held, _) = retired_exchange(&World::new());
    assert!(
        exchange_law(&held, &[]).is_err(),
        "the law passed no cancel"
    );
    assert!(exchange_law(&[0], &[0]).is_err(), "the law passed id 0");
}

/// A one-shot pause that stops the exchange worker right after `SignInWork::exchange_with`
/// validates the attempt and drops its Keychain lease, before `HostTransport::exchange` calls
/// `carrier.send`.
struct Pause {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

impl Pause {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((false, false)),
            changed: Condvar::new(),
        })
    }

    fn hit(&self) {
        let mut state = self.state.lock().unwrap();
        if state.0 {
            return;
        }
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }

    fn wait_entered(&self) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut state = self.state.lock().unwrap();
        while !state.0 {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "the exchange worker never reached the boundary"
            );
            let (next, _) = self.changed.wait_timeout(state, left).unwrap();
            state = next;
        }
    }

    fn release(&self) {
        let mut state = self.state.lock().unwrap();
        state.1 = true;
        self.changed.notify_all();
    }
}

struct PauseLease<L> {
    inner: Option<L>,
    pause: Option<Arc<Pause>>,
}

impl<L: CredentialLease> CredentialLease for PauseLease<L> {
    fn read_credential(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.inner.as_ref().unwrap().read_credential(name)
    }

    fn write_credential(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.inner.as_ref().unwrap().write_credential(name, value)
    }

    fn write_credential_if(
        &self,
        name: &str,
        value: Option<&str>,
        permit: &mut dyn FnMut() -> bool,
    ) -> Result<bool, SecretError> {
        self.inner
            .as_ref()
            .unwrap()
            .write_credential_if(name, value, permit)
    }

    fn confirm_durability(&self) -> Result<(), SecretError> {
        self.inner.as_ref().unwrap().confirm_durability()
    }
}

impl<L> Drop for PauseLease<L> {
    fn drop(&mut self) {
        // Release the Keychain lease first so the main thread's sign-out does not block on it.
        drop(self.inner.take());
        if let Some(pause) = self.pause.take() {
            pause.hit();
        }
    }
}

struct PauseBackend {
    inner: Backend,
    pause: Arc<Pause>,
}

impl TypedBackend for PauseBackend {
    fn read_typed(&self, name: &str) -> Result<Option<String>, SecretError> {
        self.inner.read_typed(name)
    }

    fn write_typed(&self, name: &str, value: Option<&str>) -> Result<(), SecretError> {
        self.inner.write_typed(name, value)
    }
}

impl LeasedBackend for PauseBackend {
    fn lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        let on_token = std::thread::current().name() == Some("exact-account-token");
        Ok(PauseLease {
            inner: Some(self.inner.lease()?),
            pause: on_token.then(|| self.pause.clone()),
        })
    }

    fn try_lease(&self) -> Result<impl CredentialLease + '_, SecretError> {
        let on_token = std::thread::current().name() == Some("exact-account-token");
        Ok(PauseLease {
            inner: Some(self.inner.try_lease()?),
            pause: on_token.then(|| self.pause.clone()),
        })
    }

    fn try_flight(&self, name: &str) -> Result<Flight, SecretError> {
        self.inner.try_flight(name)
    }
}

/// An exchange cancelled before the carrier registers it must never be handed to or sent by the
/// carrier.
fn early_exchange_law(handed: usize, sends: usize, cancelled: u64) -> Result<(), String> {
    match (handed, sends, cancelled >= 1) {
        (0, 0, true) => Ok(()),
        _ => Err(format!(
            "an exchange cancelled before registration still reached the carrier: handed {handed}, sends {sends}, cancelled {cancelled}"
        )),
    }
}

#[test]
fn a_retired_sign_in_stops_its_exchange_before_the_carrier_takes_it() {
    let world = World::new();
    let pause = Pause::new();
    let signal = Arc::new(Signal::default());
    let carrier = Arc::new(Loopback::default());
    let wake_sig = signal.clone();
    let wake = Arc::new(move || wake_sig.ring());
    let backend = PauseBackend {
        inner: world.backend(),
        pause: pause.clone(),
    };
    let mut origin = AccountOrigin::new(
        backend,
        world.launching(),
        carrier.clone(),
        wake,
        Startup::Active,
    );
    let pump_until = |origin: &mut AccountOrigin<PauseBackend>,
                      signal: &Signal,
                      done: &dyn Fn(&AccountOrigin<PauseBackend>) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let seen = signal.count();
            origin.pump();
            if let Some(engine) = origin.engine() {
                acknowledge(engine);
            }
            if done(origin) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "origin did not reach expected state"
            );
            let soon = Instant::now() + Duration::from_millis(5);
            signal.after(seen, soon);
        }
    };
    pump_until(&mut origin, &signal, &|o| {
        o.outstanding() == 0 && o.settled() && o.mount() != 0
    });
    assert_eq!(origin.phase(), Some(Phase::Outside));

    // Begin sign-in; after the sheet finishes, the worker validates the attempt and pauses
    // right before HostTransport::exchange calls carrier.send.
    carrier.pick("acct-a");
    post(origin.engine().unwrap(), "sign-in", None);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let seen = signal.count();
        origin.pump();
        if let Some(engine) = origin.engine() {
            acknowledge(engine);
        }
        if pause.state.lock().unwrap().0 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "exchange worker never reached boundary"
        );
        signal.after(seen, Instant::now() + Duration::from_millis(5));
    }
    pause.wait_entered();
    assert_eq!(
        carrier.handed(),
        0,
        "carrier saw the POST before the boundary pause"
    );

    // Retire the sign-in attempt before the worker calls carrier.send.
    post(origin.engine().unwrap(), "cancel-sign-in", None);
    origin.pump();
    pause.release();

    pump_until(&mut origin, &signal, &|o| {
        o.outstanding() == 0 && o.settled()
    });
    early_exchange_law(carrier.handed(), carrier.sends(), origin.cancelled()).unwrap();
    assert_eq!(origin.phase(), Some(Phase::Outside));
}

#[test]
fn seeded_early_cancel_without_gate_lets_retired_exchange_send() {
    // The seed: cancel(id) reaches the carrier before send(id) registers the POST, with no
    // ExchangeGate guarding HostTransport::exchange. The carrier ignores the unknown cancel
    // and dispatches the retired POST, which early_exchange_law refuses.
    let world = World::new();
    let carrier = Loopback::default();
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    carrier.cancel(1);
    carrier.send(
        Request {
            id: 1,
            method: "POST".into(),
            url: world.auth().token_endpoint,
            headers: vec![(
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            body: b"grant_type=authorization_code&code=retired".to_vec(),
        },
        Box::new(move |answer| {
            let _ = done_tx.send(answer);
        }),
    );
    let _ = done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(
        early_exchange_law(carrier.handed(), carrier.sends(), 1).is_err(),
        "the law passed an ungated early-cancelled POST that still reached the carrier"
    );
}

#[test]
fn a_retired_mount_cancels_its_requests_in_flight() {
    let (held, cancelled, left) = retired_in_flight(&World::new());
    cancel_law(&held, &cancelled, left).unwrap();
}

#[test]
fn seeded_retirement_without_cancel_is_refused() {
    // The seed: an origin that tells the carrier nothing when a mount retires.
    let (held, _, _) = retired_in_flight(&World::new());
    let refused = cancel_law(&held, &[], held.len());
    assert!(refused.is_err(), "the law passed a request left in flight");
}

/// After the first account signs out and the second signs in, the second's view is a new
/// mount whose engine holds no draft and no note of the first's.
fn isolation_law(first: u64, second: u64, draft: &str, notes: &[String]) -> Result<(), String> {
    match (second > first, draft, notes) {
        (true, "", []) => Ok(()),
        seen => Err(format!(
            "the first account's session reached the second: {seen:?}"
        )),
    }
}

/// The first account adds a note and leaves a draft typed, then signs out, and the second
/// signs in.
fn switch(world: &World) -> (Host, u64) {
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    host.add("note of a");
    host.type_draft("draft of a");
    let first = host.origin.mount();
    host.press("sign-out");
    host.sign_in("acct-b");
    (host, first)
}

#[test]
fn a_sign_out_swaps_the_engine_so_nothing_of_the_previous_account_carries_over() {
    let world = World::new();
    let (mut host, first) = switch(&world);
    let (second, draft, notes) = (host.origin.mount(), host.draft(), host.notes());
    isolation_law(first, second, &draft, &notes).unwrap();
}

#[test]
fn seeded_sign_out_without_engine_swap_leaks_previous_account() {
    // The seed: a host that skips the swap, keeping the first account's text field and
    // posting what was typed in it again to whatever engine the origin shows now.
    let world = World::new();
    let (mut host, first) = switch(&world);
    let second = host.origin.mount();
    post(host.engine(), "draft", Some("draft of a"));
    let (draft, notes) = (host.draft(), host.notes());
    let refused = isolation_law(first, second, &draft, &notes).unwrap_err();
    assert!(refused.contains("draft of a"), "{refused}");
}

#[test]
fn a_pump_that_changes_nothing_wakes_no_one() {
    let world = World::new();
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    let wakes = host.signal.count();
    for _ in 0..3 {
        assert!(!host.origin.pump());
    }
    assert_eq!(host.signal.count(), wakes);
}

/// Another handle holds the store's lease on a thread of its own until `let_go` fires; the
/// flag is raised just before it lets go.
fn held_elsewhere(
    world: &World,
) -> (
    mpsc::Sender<()>,
    Arc<AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let (let_go, wait) = mpsc::channel::<()>();
    let (held, holding) = mpsc::channel();
    let released = Arc::new(AtomicBool::new(false));
    let backend = world.backend();
    let raised = released.clone();
    let holder = std::thread::spawn(move || {
        let lease = backend.lease().unwrap();
        held.send(()).unwrap();
        let _ = wait.recv_timeout(Duration::from_secs(30));
        raised.store(true, SeqCst);
        drop(lease);
    });
    holding.recv().unwrap();
    (let_go, released, holder)
}

/// The door opened before the lease another handle held was let go, and sooner than a lease
/// waited for gives up on it.
fn unwaited_law(released: bool, took: Duration) -> Result<(), String> {
    match released || took >= LEASE_WAIT {
        false => Ok(()),
        true => Err("the pumping thread waited for another handle's lease".into()),
    }
}

#[test]
fn the_door_opens_without_waiting_for_a_lease_another_handle_holds() {
    let world = World::new();
    kept_login(&world);
    let mut host = world.launch(Startup::Prewarming);
    let (let_go, released, holder) = held_elsewhere(&world);
    // The holder lets go only once the open, and the pump its wake asks for, returned.
    let began = Instant::now();
    host.origin.activate();
    host.origin.pump();
    unwaited_law(released.load(SeqCst), began.elapsed()).unwrap();
    assert!(
        host.origin.wait_ns(Instant::now()) < u64::MAX,
        "a held lease is read again"
    );
    let_go.send(()).unwrap();
    holder.join().unwrap();
    // Once it is let go the door follows the kept login and opens its partition.
    host.settle();
    assert_eq!(host.phase(), Some(Phase::Inside));
    assert_eq!(host.account(), ("signed-in".into(), "acct-a".into()));
}

#[test]
fn seeded_load_waiting_for_the_lease_is_refused() {
    // The seed: an open that loads the kept login with the waiting lease.
    let world = World::new();
    kept_login(&world);
    let (let_go, released, holder) = held_elsewhere(&world);
    let timer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        let _ = let_go.send(());
    });
    let backend = world.backend();
    let began = Instant::now();
    drop(backend.lease().unwrap());
    let refused = unwaited_law(released.load(SeqCst), began.elapsed());
    timer.join().unwrap();
    holder.join().unwrap();
    assert!(refused.is_err(), "the law passed a waiting load");
    // A lease waited for until it gives up, with nothing let go.
    assert!(
        unwaited_law(false, LEASE_WAIT).is_err(),
        "the law passed a load that waited out the lease"
    );
}

/// Whether `wait` asks for no pump of its own while a request is in flight with no deadline.
fn idle_law(wait: fn(bool, Option<Instant>, Instant) -> u64) -> Result<(), String> {
    match wait(false, None, Instant::now()) {
        u64::MAX => Ok(()),
        due => Err(format!("a request in flight schedules a pump in {due} ns")),
    }
}

#[test]
fn a_request_in_flight_with_no_deadline_waits_for_its_wake() {
    let world = World::new();
    let mut host = world.launch(Startup::Active);
    host.carrier.hold.store(true, SeqCst);
    host.sign_in("acct-a");
    assert_eq!(host.carrier.held(), 1);
    assert!(!host.origin.settled() && host.origin.deadline().is_none());
    assert_eq!(host.origin.wait_ns(Instant::now()), u64::MAX);
    idle_law(wait_ns).unwrap();
    let soon = Instant::now() + Duration::from_millis(5);
    assert!(wait_ns(false, Some(soon), Instant::now()) <= 5_000_000);
}

#[test]
fn seeded_pump_at_once_while_in_flight_is_refused() {
    // The seed: a pump scheduled at once whenever anything is unsettled.
    fn at_once(settled: bool, deadline: Option<Instant>, now: Instant) -> u64 {
        match (settled, deadline) {
            (false, Some(at)) => at.saturating_duration_since(now).as_nanos() as u64,
            (false, None) => 0,
            (true, _) => u64::MAX,
        }
    }
    assert!(idle_law(at_once).is_err(), "the law passed a busy pump");
}

#[test]
fn sign_out_and_drop_cancel_stalled_token_refresh_immediately() {
    let world = World::expiring();
    let mut host = world.launch(Startup::Active);
    host.sign_in("acct-a");
    drop(host);
    world.let_go();
    world.until_expired();

    // Hold token requests so the refresh POST stalls until explicitly cancelled.
    let mut host = world.begin();
    host.carrier.hold_tokens.store(true, SeqCst);
    host.settle();
    let refresh_ids = host.carrier.held_tokens();
    assert!(
        !refresh_ids.is_empty(),
        "expected stalled refresh request on expired relaunch"
    );

    // Sign out while refresh is stalled: generation retirement must cancel the refresh request
    // immediately instead of waiting 60 s for TOKEN_WAIT.
    host.press("sign-out");
    let settle_deadline = Instant::now() + Duration::from_secs(5);
    while !host.origin.settled() {
        assert!(
            Instant::now() < settle_deadline,
            "origin must settle promptly after sign-out cancels stalled refresh"
        );
        host.origin.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancelled = host.carrier.cancels();
    for id in &refresh_ids {
        assert!(
            cancelled.contains(id),
            "refresh flight {id} must be cancelled on sign-out (cancelled={cancelled:?})"
        );
    }

    // Also verify Drop cancels an in-flight refresh immediately.
    host.carrier.hold_tokens.store(false, SeqCst);
    host.sign_in("acct-a");
    drop(host);
    world.let_go();
    world.until_expired();

    let mut host2 = world.begin();
    host2.carrier.hold_tokens.store(true, SeqCst);
    host2.settle();
    let refresh_ids2 = host2.carrier.held_tokens();
    assert!(!refresh_ids2.is_empty(), "expected second stalled refresh");
    let carrier2 = host2.carrier.clone();
    drop(host2);
    let cancelled2 = carrier2.cancels();
    for id in &refresh_ids2 {
        assert!(
            cancelled2.contains(id),
            "refresh flight {id} must be cancelled on Drop (cancelled={cancelled2:?})"
        );
    }
}

#[test]
fn notes_release_edits_survive_relaunch_in_the_right_account() {
    use exact_engine_api::{Answered, Engine as _, Question};
    use exact_plan::Value;
    fn wait_for(host: &mut Host, ready: impl Fn(&mut Host) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let seen = host.signal.count();
            host.origin.pump();
            host.present();
            if ready(host) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the requested state never appeared"
            );
            host.signal.after(seen, deadline);
        }
    }
    let world = World::new();
    let mut host = signed_out_cold(&world);
    host.carrier.hold.store(true, SeqCst);
    host.sign_in("acct-a");
    host.add("original");
    wait_for(&mut host, |host| host.notes() == ["original"]);
    let Some(Value::List(rows)) = host.engine().slot("notes") else {
        panic!("no notes after add");
    };
    let Value::Record(fields) = &rows[0] else {
        panic!("a note must be a record");
    };
    let open = format!("open-{}", fields[0].as_str().unwrap());
    host.press(&open);
    post(host.engine(), "title", Some("edited"));
    host.settle();
    host.press(&open);
    assert_eq!(
        host.engine().slot("title").unwrap().as_str(),
        Some("edited")
    );
    // Observe the editor before the origin delivers the write result.
    post(host.engine(), "save", None);
    {
        let mut visible = |id: &str| {
            matches!(
                host.engine().sync(Question::Find { test_id: id.into() }),
                Ok(Answered::Node(Some(_)))
            )
        };
        assert!(visible("saving"));
        assert!(!visible("done"));
        assert!(!visible("title"));
        assert!(visible("sign-out"));
    }
    post(host.engine(), &open, None);
    assert_eq!(
        host.engine().slot("title").unwrap().as_str(),
        Some("edited")
    );
    wait_for(&mut host, |host| {
        matches!(
            host.engine().sync(Question::Find {
                test_id: "done".into()
            }),
            Ok(Answered::Node(Some(_)))
        )
    });
    host.press("done");
    assert_eq!(host.notes(), ["edited"]);
    host.press(&open);
    post(host.engine(), "title", Some("private draft"));
    host.settle();
    // The transport has already completed the first account's request when sign-out cancels it.
    let (request, reply) = host.carrier.held.lock().unwrap().pop().unwrap();
    assert!(request.url.ends_with("/api/me"));
    host.carrier.hold.store(false, SeqCst);
    post(host.engine(), "sign-out", None);
    wait_for(&mut host, |host| host.phase() == Some(Phase::Outside));
    host.carrier.pick("acct-b");
    post(host.engine(), "sign-in", None);
    wait_for(&mut host, |host| {
        host.phase() == Some(Phase::Inside)
            && host.origin.mount() != 0
            && host.profile().as_deref() == Some("acct-b")
    });
    assert!(host.notes().is_empty());
    assert!(host.draft().is_empty());
    let stale = host.origin.stale();
    reply(exact_apple_account_origin::Answer::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body: br#"{"subject":"acct-a"}"#.to_vec(),
    });
    host.settle();
    assert!(host.origin.stale() > stale);
    assert_eq!(host.profile().as_deref(), Some("acct-b"));
    host.add("different");
    drop(host);
    world.let_go();
    let mut host = world.launch(Startup::Active);
    assert_eq!(host.notes(), ["different"]);
    host.press("sign-out");
    host.sign_in("acct-a");
    assert_eq!(host.notes(), ["edited"]);
    drop(host);
    world.let_go();
    world.stop_idp();
    let mut offline = world.launch(Startup::Active);
    assert_eq!(offline.notes(), ["edited"]);
    offline.press(&open);
    post(offline.engine(), "title", Some("offline edit"));
    offline.settle();
    offline.press("save");
    assert_eq!(offline.notes(), ["offline edit"]);
}
