//! A bearer request answered 401 waits on one refresh and is sent again once (LLP 1146 D2,
//! LLP 1172.009 E5, E15): concurrent refusals share one refresh, a second answer to one
//! request is refused, a request cancelled or retired while it waits is never sent, a token
//! another session refreshed first is used without a second, a refresh outlives the door that
//! asked for it and an answer the store did not take is committed by the next refresh, a
//! sign-out during a refresh never waits for it and is never undone by it, a refused refresh
//! token signs the account out and keeps its partition's files, an outage or any refusal but
//! the provider's `invalid_grant` hands the engine a retryable failure, a second 401 reaches
//! the engine, a door takes no completion but its own step's, a completion that lands while
//! the store's lease is held waits for the record, a failure reaches only the requests
//! parked under its own turn, a request its engine no longer admits is neither parked nor
//! sent again, and a request cancelled after it was handed out again is not sent.
mod support;

use exact_auth_door::{Phase, RefreshWork, Refreshing};
use exact_auth_oauth::{AccountState, AuthError, LoopbackHttpTransport, Prepared, Refreshed};
use exact_auth_test_idp::{FaultConfig, TestIdp};
use exact_engine_api::Verdict;
use exact_plan::Value;
use exact_secrets::LeasedBackend as _;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};
use support::*;

const BOUND: Duration = Duration::from_secs(10);

/// The Notebook with `n` bearer resources: `whoAmI` and `n - 1` more like it.
fn bearers(n: usize) -> impl Fn(String) -> String {
    move |source: String| {
        let at = source.find("source whoAmI()").unwrap();
        let block = &source[at..];
        let end = block.find("\n\n").unwrap();
        let (block, url) = (&block[..end], block.split('"').nth(1).unwrap());
        let mut source = source.clone();
        for anchor in ["source whoAmI()", "  resource profile =", "    column:\n"] {
            assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
        }
        for i in 1..n {
            let more = block
                .replace("whoAmI()", &format!("whoAmI{i}()"))
                .replace(url, &format!("{url}?n={i}"));
            source = source.replacen("source whoAmI()", &format!("{more}\n\nsource whoAmI()"), 1);
            let resource = format!(
                "  resource profile{i} = whoAmI{i}() when account.state == \"signed-in\" as shape Profile else empty(subject=\"\")\n"
            );
            source = source.replacen(
                "  resource profile =",
                &format!("{resource}  resource profile ="),
                1,
            );
            let shown = format!("    column:\n      text profile{i}.subject\n");
            source = source.replacen("    column:\n", &shown, 1);
        }
        source
    }
}

fn provider(world: &World) -> std::cell::Ref<'_, TestIdp> {
    std::cell::Ref::map(world.idp.borrow(), |idp| idp.as_ref().unwrap())
}

/// The subjects each bearer resource shows.
fn profiles(host: &mut Host<'_>, n: usize) -> Vec<String> {
    let engine = host.engine();
    let name = |i: usize| match i {
        0 => "profile".to_owned(),
        i => format!("profile{i}"),
    };
    (0..n)
        .map(|i| match engine.resource(&name(i)) {
            Some(Value::Record(fields)) => fields[0].as_str().unwrap_or_default().to_owned(),
            _ => String::new(),
        })
        .collect()
}

/// What the door tells the engine of a request that did not reach its server.
const UNREACHED: &str = "the request did not reach its server";

/// The resources the engine shows failed, and what each failure says.
fn failed(host: &mut Host<'_>) -> Vec<(String, String)> {
    host.engine().failed_resources()
}

/// Alice signed in, her bearer requests held unsent.
fn signed_in(world: &World) -> Host<'_> {
    let mut host = world.launch();
    host.settle();
    host.hold = true;
    host.press("sign-in");
    assert_eq!(host.phase(), Phase::Inside);
    host
}

/// The committed record's `turn` and `rev`, and whether it holds a login.
fn record(world: &World) -> (u64, u64, bool) {
    let raw = world.session_record().unwrap();
    let record: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let turn = record["turn"].as_u64().unwrap_or(0);
    (
        turn,
        record["rev"].as_u64().unwrap(),
        record.get("subject").is_some(),
    )
}

/// The bearers sent, in order.
fn bearers_sent(host: &Host<'_>) -> Vec<String> {
    let bearer = |sent: &Sent| {
        let (_, value) = sent.headers.iter().find(|(n, _)| n == "Authorization")?;
        value.strip_prefix("Bearer ").map(str::to_owned)
    };
    host.sent.iter().filter_map(bearer).collect()
}

/// Per `n` concurrent bearer requests refused 401: one refresh, `2n` sends, each request sent
/// again once with one new bearer, every one answered, and at most `n` visits of a parked
/// request, so a request parks without a scan of the others.
fn law(
    n: usize,
    refreshes: u64,
    bearers: &[String],
    shown: &[String],
    visits: u64,
) -> Result<(), String> {
    let (first, again) = bearers.split_at(bearers.len().min(n));
    let fresh = again.first().filter(|fresh| !first.contains(fresh));
    let resent_once = again.len() == n && again.iter().all(|b| Some(b) == fresh);
    let all = shown.iter().all(|s| s == "alice");
    match (refreshes, resent_once, all, visits <= n as u64) {
        (1, true, true, true) => Ok(()),
        seen => Err(format!(
            "{n} refused requests: {seen:?}, {} sends, {visits} visits",
            bearers.len()
        )),
    }
}

/// How often the door visited a parked request.
fn visits(host: &Host<'_>) -> u64 {
    #[cfg(debug_assertions)]
    return host.door.parked_visits();
    #[cfg(not(debug_assertions))]
    return 0;
}

/// `n` bearer requests leave at once with an expired token: what the law counts.
fn coalesced(n: usize) -> (u64, Vec<String>, Vec<String>, u64) {
    let world = World::with(bearers(n));
    let mut host = signed_in(&world);
    let held = std::mem::take(&mut host.held);
    assert_eq!(held.len(), n);
    provider(&world).expire_access();
    let verdicts = host.dispatch_all(&held);
    assert!(
        verdicts.iter().all(|v| *v == Ok(Verdict::Queued)),
        "{verdicts:?}"
    );
    host.hold = false;
    host.settle();
    assert_eq!(host.refreshed, 1);
    let shown = profiles(&mut host, n);
    let refreshes = provider(&world).refreshes();
    (refreshes, bearers_sent(&host), shown, visits(&host))
}

#[test]
fn seeded_concurrent_refusals_each_refresh_the_token() {
    for n in [1, 3, 8] {
        let started = Instant::now();
        let (refreshes, sent, shown, visits) = coalesced(n);
        let elapsed = started.elapsed();
        println!(
            "{n} refused: {refreshes} refresh, {} sends, {visits} parked visits, {elapsed:?}",
            sent.len()
        );
        law(n, refreshes, &sent, &shown, visits).unwrap();
    }

    // The seed: three refusals each refresh the stored token, as a store with no flight
    // lets them, each answer committed as it lands. The provider spends the token once and
    // refuses it after, and a refusal that lands first signs the account out.
    let world = World::new();
    let mut host = signed_in(&world);
    world.beside.backend().flightless.store(true, SeqCst);
    let controller = other(&world);
    let requests: Vec<_> = (0..3)
        .map(|_| match controller.begin_refresh() {
            Ok(Prepared::Send(request)) => request,
            _ => panic!("a refresh to send"),
        })
        .collect();
    let completions: Vec<_> = requests
        .into_iter()
        .map(|request| request.send(&LoopbackHttpTransport))
        .collect();
    let outcomes: Vec<_> = completions
        .into_iter()
        .rev()
        .map(|completion| completion.commit(&world.beside).result())
        .collect();
    assert!(outcomes.contains(&Ok(Refreshed::SignedOut)), "{outcomes:?}");
    host.hold = false;
    host.settle();
    let (refreshes, shown) = (provider(&world).refreshes(), profiles(&mut host, 1));
    assert_eq!(refreshes, 3);
    assert!(law(1, refreshes, &bearers_sent(&host), &shown, 1).is_err());

    // The seed of the visits: a door that sorted every parked request again at each 401.
    let rescanned = |n: u64| n * (n + 1) / 2 + n;
    assert!(law(8, 1, &[], &[], rescanned(8)).is_err());
}

#[test]
fn a_token_another_session_refreshed_first_is_used_without_a_second_refresh() {
    let world = World::new();
    let mut host = signed_in(&world);
    let held = std::mem::take(&mut host.held);
    provider(&world).expire_access();
    let sent = &mut host.sent;
    let pending = host.door.dispatch(&held[0], |out| send(sent, out)).unwrap();
    let refused = pending.reply();
    // Another session refreshes while the refused answer is on its way.
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    let verdict = host.door.deliver(held[0].capability(), refused);
    assert_eq!(verdict, Verdict::Queued);
    host.hold = false;
    host.settle();
    assert_eq!(host.refreshed, 0);
    assert_eq!(provider(&world).refreshes(), 1);
    assert_eq!(profiles(&mut host, 1), ["alice"]);
    let sent = bearers_sent(&host);
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0], sent[1]);
    assert_eq!(record(&world).0, 1);
}

/// Alice's refused request parked and its refresh step taken, unrun.
fn refresh_step(world: &World) -> (Host<'_>, RefreshWork) {
    let mut host = signed_in(world);
    host.hold_refresh = true;
    let held = std::mem::take(&mut host.held);
    provider(world).expire_access();
    assert_eq!(host.dispatch_all(&held), [Ok(Verdict::Queued)]);
    host.run_refresh();
    let [step]: [_; 1] = std::mem::take(&mut host.refresh_held).try_into().unwrap();
    (host, step)
}

/// After a refresh whose door went away, a relaunch is signed in and its next refresh is
/// committed.
fn survives(signed_in: bool, next: Result<Refreshed, AuthError>) -> Result<(), String> {
    match (signed_in, next) {
        (true, Ok(Refreshed::Committed)) => Ok(()),
        seen => Err(format!("the rotated token was lost: {seen:?}")),
    }
}

/// Run `refresh` on another thread while `host`, whose request asked for it, goes away, the
/// provider's answer held until it has. Then relaunch and refresh again: whether the
/// relaunch is signed in, and that refresh.
fn door_gone<'w>(
    world: &'w World,
    host: Host<'w>,
    refresh: impl FnOnce() -> Result<Refreshed, AuthError> + Send,
) -> (bool, Result<Refreshed, AuthError>) {
    provider(world).hold_refresh();
    let done = std::thread::scope(|scope| {
        let running = scope.spawn(refresh);
        assert!(provider(world).wait_refresh_held(BOUND));
        drop(host);
        provider(world).release_refresh();
        running.join().unwrap()
    });
    println!("the refresh whose door went away: {done:?}");
    let mut next = world.launch();
    next.hold = true;
    next.settle();
    let signed_in = next.account().0 == "signed-in";
    (signed_in, other(world).refresh_access())
}

#[test]
fn seeded_a_refresh_dropped_with_its_door_spends_the_login() {
    let world = World::new();
    let (host, step) = refresh_step(&world);
    let run = || step.refresh_with(&LoopbackHttpTransport).result();
    let (signed_in, next) = door_gone(&world, host, run);
    survives(signed_in, next).unwrap();
    assert_eq!(provider(&world).refreshes(), 2);

    // The seed: the same refresh, sent, its answer dropped with the door that asked.
    let world = World::new();
    let (host, step) = refresh_step(&world);
    drop(step);
    let (store, auth) = (&world.beside, world.auth());
    let dropped = move || {
        let controller = other_over(store, auth);
        let Ok(Prepared::Send(request)) = controller.begin_refresh() else {
            panic!("a refresh to send");
        };
        drop(request.send(&LoopbackHttpTransport));
        Err(AuthError::TokenTransport)
    };
    let (signed_in, next) = door_gone(&world, host, dropped);
    assert_eq!(next, Ok(Refreshed::SignedOut));
    assert!(survives(signed_in, next).is_err());
}

#[test]
fn a_sign_out_during_a_refresh_never_waits_and_is_never_undone() {
    let world = World::new();
    let (mut host, step) = refresh_step(&world);
    let (_, revision, _) = record(&world);
    provider(&world).hold_refresh();
    let done = std::thread::scope(|scope| {
        let running = scope.spawn(|| step.refresh_with(&LoopbackHttpTransport));
        assert!(provider(&world).wait_refresh_held(BOUND));
        // Another session signs out while the provider holds the refresh's answer.
        assert!(other(&world).sign_out().unwrap().ok);
        assert!(!running.is_finished());
        provider(&world).release_refresh();
        running.join().unwrap()
    });
    assert_eq!(done.result(), Ok(Refreshed::Revoked));
    assert_eq!(host.door.refreshed(step.ticket(), done), Verdict::Accepted);
    host.hold = false;
    host.settle();
    assert_eq!(host.account().0, "signed-out");
    assert_eq!(host.phase(), Phase::Outside);
    let (_, after, login) = record(&world);
    assert!(!login && after > revision);
    assert_eq!(provider(&world).refreshes(), 1);
}

#[test]
fn a_refused_refresh_token_signs_out_and_keeps_the_partition() {
    let world = World::new();
    let mut host = world.launch();
    host.settle();
    host.press("sign-in");
    host.add("kept");
    assert_eq!(host.notes(), ["kept"]);
    let (_, revision, _) = record(&world);
    drop(host);

    // A relaunch's bearer request, after the provider revoked the login's tokens.
    let mut host = world.launch();
    host.hold = true;
    host.settle();
    let held = std::mem::take(&mut host.held);
    provider(&world).expire_access();
    provider(&world).revoke_refresh();
    assert_eq!(host.dispatch_all(&held), [Ok(Verdict::Queued)]);
    host.hold = false;
    host.settle();
    assert_eq!(host.refreshed, 1);
    assert_eq!(host.account().0, "signed-out");
    assert_eq!(host.door.snapshot().state, AccountState::SignedOut);
    let (_, after, login) = record(&world);
    assert!(!login && after == revision + 1);
    // The partition closed with its files kept: signing in again finds the note.
    assert!(!files(&world.base()).is_empty());
    host.press("sign-in");
    assert_eq!(host.notes(), ["kept"]);
}

/// A request refused again after its refresh is answered: one refresh, two sends.
fn bounded(refreshes: u64, sends: usize) -> Result<(), String> {
    match (refreshes, sends) {
        (1, 2) => Ok(()),
        seen => Err(format!(
            "a refused request was sent again past its refresh: {seen:?}"
        )),
    }
}

#[test]
fn seeded_a_request_refused_after_its_refresh_is_sent_again_and_again() {
    let world = World::new();
    let mut host = signed_in(&world);
    let held = std::mem::take(&mut host.held);
    provider(&world).set_faults(FaultConfig {
        reject_bearer: true,
        ..FaultConfig::default()
    });
    assert_eq!(host.dispatch_all(&held), [Ok(Verdict::Queued)]);
    host.hold = false;
    host.settle();
    bounded(provider(&world).refreshes(), host.sent.len()).unwrap();
    assert_eq!(profiles(&mut host, 1), [""]);
    assert!(host.door.settled());
    // The engine heard the second 401 itself, not a failure in the door's words.
    let failures = failed(&mut host);
    println!("the engine's failures after a second 401: {failures:?}");
    assert!(matches!(&failures[..], [(name, why)] if name == "profile" && why != UNREACHED));

    // The seed: a carrier that refreshes and sends again at every 401, stopped only by a cap
    // the test sets.
    let mut controller = other(&world);
    let _ = controller.load_initial();
    let me = format!("{}/api/me", world.issuer());
    let (before, mut sends) = (provider(&world).refreshes(), 0);
    loop {
        let token = controller.read_secret_for_header(SECRET).unwrap().unwrap();
        let bearer = format!("Bearer {token}");
        let response = agent().get(&me).header("Authorization", &bearer).call();
        sends += 1;
        if response.unwrap().status() != 401 || sends == 5 {
            break;
        }
        assert_eq!(controller.refresh_access(), Ok(Refreshed::Committed));
    }
    let refreshes = provider(&world).refreshes() - before;
    assert_eq!((refreshes, sends), (4, 5));
    assert!(bounded(refreshes, sends).is_err());
}

/// A door signed in as `account` whose request was refused, its refresh step, the step's
/// completion after a failure a retry may mend, and its completion once refreshed.
fn completed<'w>(
    world: &'w World,
    account: &str,
) -> (Host<'w>, RefreshWork, Refreshing, Refreshing) {
    let mut host = world.launch();
    host.settle();
    host.hold = true;
    host.pick(account);
    host.press("sign-in");
    host.hold_refresh = true;
    let held = std::mem::take(&mut host.held);
    assert_eq!(host.dispatch_all(&held), [Ok(Verdict::Queued)]);
    host.run_refresh();
    let [step]: [_; 1] = std::mem::take(&mut host.refresh_held).try_into().unwrap();
    let failed = step.refresh_with(&Refusing(503));
    assert_eq!(failed.result(), Err(AuthError::TokenHttp(503)));
    let done = step.refresh_with(&LoopbackHttpTransport);
    assert_eq!(done.result(), Ok(Refreshed::Committed));
    (host, step, failed, done)
}

#[test]
fn a_swapped_refresh_completion_is_refused() {
    let alice_world = World::new();
    let bob_world = World::sharing(&alice_world);
    provider(&alice_world).set_faults(FaultConfig {
        reject_bearer: true,
        ..FaultConfig::default()
    });
    let (mut alice, alice_step, alice_failed, alice_done) = completed(&alice_world, "alice");
    let (mut bob, bob_step, bob_failed, bob_done) = completed(&bob_world, "bob");
    provider(&alice_world).set_faults(FaultConfig::default());
    assert_ne!(alice_step.ticket(), bob_step.ticket());

    // Each door is handed the other's completions, a failure and a success, under its own
    // ticket and under the other's: each refused. Had a failure been taken, its request
    // would have heard its 401 instead of being sent again.
    let alice_ticket = alice_step.ticket();
    let bob_ticket = bob_step.ticket();
    assert_eq!(
        alice.door.refreshed(alice_ticket, bob_failed),
        Verdict::StaleGeneration
    );
    assert_eq!(
        bob.door.refreshed(bob_ticket, alice_failed),
        Verdict::StaleGeneration
    );
    assert_eq!(
        bob.door.refreshed(alice_ticket, alice_done),
        Verdict::StaleGeneration
    );
    assert_eq!(
        alice.door.refreshed(bob_ticket, bob_done),
        Verdict::StaleGeneration
    );

    // Each store holds its own login, refreshed once by its own step, and each request is
    // sent again with it.
    let subject = |world: &World| {
        world
            .session_record()
            .unwrap()
            .contains("\"subject\":\"alice\"")
    };
    assert!(subject(&alice_world) && !subject(&bob_world));
    assert_eq!((record(&alice_world).0, record(&bob_world).0), (1, 1));
    let sent = (alice.sent.len(), bob.sent.len());
    for host in [&mut alice, &mut bob] {
        host.hold = false;
        host.hold_refresh = false;
        host.settle();
    }
    assert_eq!((alice.sent.len(), bob.sent.len()), (sent.0 + 1, sent.1 + 1));
    assert_eq!(profiles(&mut alice, 1), ["alice"]);
    assert_eq!(profiles(&mut bob, 1), ["bob"]);
}

/// A request whose bearer read found the login refreshed by another session since the door
/// read it is kept and sent with the newer token: never refused, never refreshed again.
fn kept_for_the_newer_token(
    first: Result<(), Verdict>,
    refusal: Option<AuthError>,
    sent: &[String],
) -> Result<(), String> {
    match (first, refusal, sent) {
        (Err(Verdict::Delayed), None, [_]) => Ok(()),
        seen => Err(format!("a refreshed login's request was refused: {seen:?}")),
    }
}

#[test]
fn seeded_a_bearer_read_after_another_sessions_refresh_refuses_the_request() {
    let world = World::new();
    let mut host = signed_in(&world);
    let held = std::mem::take(&mut host.held);
    let (dir, auth) = (world.credentials.path().to_owned(), world.auth());
    // Another session refreshes before the dispatch's bearer read, after its record read.
    world.store.backend().before_lease(1, move || {
        let store = exact_auth_door::SharedStore::new(Hooked::over(&dir));
        assert_eq!(
            other_over(&store, auth).refresh_access(),
            Ok(Refreshed::Committed)
        );
    });
    let first = host.door.dispatch(&held[0], |_| ()).map(|_| ());
    host.hold = false;
    host.settle();
    let sent = bearers_sent(&host);
    kept_for_the_newer_token(first, None, &sent).unwrap();
    assert_eq!((host.refreshed, provider(&world).refreshes()), (0, 1));
    assert_eq!(profiles(&mut host, 1), ["alice"]);

    // The seed: the same read by a handle that does not follow the store before it, as the
    // door read it before it kept such work: refused.
    let mut stale = other(&world);
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    let refusal = stale.try_read_secret_for_header(SECRET).err();
    assert_eq!(refusal, Some(AuthError::StaleGeneration));
    assert!(kept_for_the_newer_token(Err(Verdict::Delayed), refusal, &sent).is_err());
    stale.try_follow_store().unwrap();
}

/// Alice's bearer request sent with a token the provider no longer honours, and its 401,
/// not yet delivered.
fn refused_once(world: &World) -> (Host<'_>, exact_auth_door::DoorWork, exact_engine_api::Reply) {
    let mut host = signed_in(world);
    let [work]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
    provider(world).expire_access();
    let sent = &mut host.sent;
    let pending = host.door.dispatch(&work, |out| send(sent, out)).unwrap();
    let reply = pending.reply();
    (host, work, reply)
}

#[test]
fn a_second_answer_to_one_request_is_refused_and_it_is_sent_again_once() {
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    assert_eq!(
        host.door.deliver(work.capability(), reply.clone()),
        Verdict::Queued
    );
    // The same 401 again, and through a copy of the capability: neither parks it twice.
    let copy = work.clone();
    assert_eq!(
        host.door.deliver(copy.capability(), reply.clone()),
        Verdict::StaleGeneration
    );
    // Another answer to the waiting request never reaches the engine ahead of its resend.
    let other_answer = exact_engine_api::Reply::Failed {
        kind: exact_engine_api::FailureKind::Network,
        message: "late".into(),
    };
    assert_eq!(
        host.door.deliver(work.capability(), other_answer),
        Verdict::StaleGeneration
    );
    host.hold = false;
    host.settle();
    assert_eq!((host.refreshed, provider(&world).refreshes()), (1, 1));
    let sent = bearers_sent(&host);
    assert_eq!(sent.len(), 2, "one first send and one second chance");
    assert_ne!(sent[0], sent[1]);
    assert_eq!(profiles(&mut host, 1), ["alice"]);
    // After its second chance, the first answer is refused once more.
    assert_eq!(
        host.door.deliver(work.capability(), reply),
        Verdict::StaleGeneration
    );
    assert_eq!(host.sent.len(), 2);
}

/// A 401 to one door's request, answered or cancelled through another device's door at the
/// same generation and login, is refused there and leaves the request's one second chance,
/// and its refresh, to its own door.
#[test]
fn a_capability_is_admitted_only_by_the_door_that_handed_it_out() {
    let world = World::new();
    let device = World::sharing(&world);
    let mut beside = signed_in(&device);
    let (mut host, work, reply) = refused_once(&world);
    let capability = work.capability();
    assert_ne!(capability.door_id(), beside.door.id());
    let shown = (beside.door.generation(), beside.door.snapshot().generation);
    assert_eq!((capability.generation(), capability.login()), shown);
    let verdict = beside.door.deliver(capability, reply.clone());
    assert_eq!(verdict, Verdict::StaleGeneration);
    beside.door.cancel(capability);
    let own = host.door.deliver(capability, reply);
    assert_eq!(own, Verdict::Queued, "another door spent its second chance");
    host.hold = false;
    host.settle();
    assert_eq!((host.refreshed, provider(&world).refreshes()), (1, 1));
    assert_eq!(
        bearers_sent(&host).len(),
        2,
        "one first send and one second chance"
    );
    assert_eq!(profiles(&mut host, 1), ["alice"]);
}

#[test]
fn a_request_cancelled_or_retired_while_it_waits_is_never_sent() {
    // Cancelled by the host's carrier while it waits on the refresh.
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    assert_eq!(
        host.door.deliver(work.capability(), reply.clone()),
        Verdict::Queued
    );
    host.door.cancel(work.capability());
    host.hold = false;
    host.settle();
    assert_eq!(provider(&world).refreshes(), 1);
    assert_eq!(host.sent.len(), 1, "a cancelled request was sent again");
    assert_eq!(
        host.door.deliver(work.capability(), reply),
        Verdict::StaleGeneration
    );

    // Retired with its engine, the record unreadable for a moment, while its refresh is out:
    // the refresh commits by itself, its completion is no longer the door's, and the fresh
    // engine's own request is the only one sent.
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    host.hold_refresh = true;
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.run_refresh();
    let [step]: [_; 1] = std::mem::take(&mut host.refresh_held).try_into().unwrap();
    let generation = host.door.generation();
    world.store.backend().fail_lease(0);
    host.door.pump();
    assert!(host.door.generation() > generation);
    let done = step.refresh_with(&LoopbackHttpTransport);
    assert_eq!(done.result(), Ok(Refreshed::Committed));
    assert_eq!(
        host.door.refreshed(step.ticket(), done),
        Verdict::StaleGeneration
    );
    host.hold = false;
    host.hold_refresh = false;
    host.settle();
    let sent = bearers_sent(&host);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!((host.refreshed, provider(&world).refreshes()), (0, 1));
    assert_eq!(profiles(&mut host, 1), ["alice"]);
}

#[test]
fn seeded_a_held_reply_releases_one_refresh_then_one_retry() {
    let world = World::new();
    let (mut host, request, reply) = refused_once(&world);
    let held = world.store.lease().unwrap();
    assert_eq!(
        host.door.deliver(request.capability(), reply),
        Verdict::Queued
    );
    let waiting = host.door.take_outbound();
    assert!(waiting.refresh.is_empty() && waiting.requests.is_empty());
    assert!(host.door.deadline().is_some());
    drop(held);

    let ready = host.door.take_outbound();
    assert!(ready.requests.is_empty());
    let [step]: [_; 1] = ready.refresh.try_into().unwrap();
    assert!(host.door.take_refresh().is_empty());
    let done = step.refresh_with(&LoopbackHttpTransport);
    assert_eq!(host.door.refreshed(step.ticket(), done), Verdict::Accepted);
    let [retry]: [_; 1] = host.door.take_outbound().requests.try_into().unwrap();
    assert_eq!(host.dispatch(&retry), Ok(Verdict::Accepted));
    assert_eq!(profiles(&mut host, 1), ["alice"]);
    assert!(host.door.take_work().is_empty());
}

#[test]
fn a_credential_expired_before_it_leaves_waits_on_a_refresh() {
    let world = World::lasting(Duration::from_secs(1));
    let mut host = signed_in(&world);
    let held = std::mem::take(&mut host.held);
    std::thread::sleep(Duration::from_millis(1100));
    // The door reads the token expired and sends nothing: the request waits on a refresh.
    assert_eq!(host.dispatch_all(&held), [Err(Verdict::Queued)]);
    assert!(host.sent.is_empty());
    host.hold = false;
    host.settle();
    assert_eq!((host.refreshed, provider(&world).refreshes()), (1, 1));
    assert_eq!(bearers_sent(&host).len(), 1);
    assert_eq!(profiles(&mut host, 1), ["alice"]);
}

#[test]
fn a_door_that_joined_another_flight_sends_once_it_lands() {
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    // Another session's refresh is out, its answer not yet committed: it holds the flight.
    let beside = other(&world);
    let Ok(Prepared::Send(request)) = beside.begin_refresh() else {
        panic!("a refresh to send");
    };
    let completion = request.send(&LoopbackHttpTransport);
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.hold = false;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(300));
            let committed = completion.commit(&world.beside).result();
            assert_eq!(committed, Ok(Refreshed::Committed));
        });
        host.settle();
    });
    assert_eq!(host.results.first(), Some(&Ok(Refreshed::Joined)));
    assert_eq!(provider(&world).refreshes(), 1);
    let sent = bearers_sent(&host);
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0], sent[1]);
    assert_eq!(profiles(&mut host, 1), ["alice"]);
}

#[test]
fn an_answer_the_store_refused_outlives_its_door_and_is_committed_next() {
    let world = World::new();
    let (host, step) = refresh_step(&world);
    let spent = world.session_record();
    provider(&world).hold_refresh();
    let done = std::thread::scope(|scope| {
        let running = scope.spawn(|| step.refresh_with(&LoopbackHttpTransport));
        assert!(provider(&world).wait_refresh_held(BOUND));
        // Every commit the step makes finds the lease held past the store's wait.
        world.store.backend().refuse_leases(3);
        provider(&world).release_refresh();
        running.join().unwrap()
    });
    assert_eq!(done.result(), Err(AuthError::StorageBusy));
    assert_eq!(world.session_record(), spent);
    drop((host, done));

    // While the answer waits, another session's refresh sends nothing.
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Joined));
    // A relaunch's request, refused under the spent pair's access token, runs the next
    // refresh over the store: it commits the kept answer, sending nothing, and the request
    // is sent again with the rotated token. The refresh after sends the rotated token.
    let mut host = world.launch();
    host.settle();
    assert_eq!(host.results, [Ok(Refreshed::Committed)]);
    assert_eq!((provider(&world).refreshes(), record(&world).0), (1, 1));
    assert_eq!(profiles(&mut host, 1), ["alice"]);
    drop(host);
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    assert_eq!((provider(&world).refreshes(), record(&world).0), (2, 2));
}

/// The engine heard a retryable failure in the door's words, not the 401, and the login and
/// its stored token were kept.
fn heard_retryable(failures: &[(String, String)], kept: bool) -> Result<(), String> {
    match (failures, kept) {
        ([(name, why)], true) if name == "profile" && why == UNREACHED => Ok(()),
        seen => Err(format!("a refresh that may be retried was not: {seen:?}")),
    }
}

/// A request refused 401, its refresh answered as `faults` say: the refresh's result, the
/// sends, the engine's failures, and whether the login and its stored token were kept.
fn refreshed_under(
    faults: FaultConfig,
) -> (
    Result<Refreshed, AuthError>,
    usize,
    Vec<(String, String)>,
    bool,
) {
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    let before = world.session_record();
    provider(&world).set_faults(faults);
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.hold = false;
    host.settle();
    let kept = world.session_record() == before && host.account().0 == "signed-in";
    provider(&world).set_faults(FaultConfig::default());
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    let result = host.results.first().copied().unwrap();
    (result, host.sent.len(), failed(&mut host), kept)
}

#[test]
fn seeded_a_refresh_refused_by_its_endpoint_hands_the_engine_its_401() {
    let refusals = [
        ("503 Service Unavailable", 503, None),
        ("408 Request Timeout", 408, None),
        ("400 Bad Request", 400, Some(r#"["invalid_grant"]"#)),
        ("400 Bad Request", 400, Some("not-json")),
    ];
    for (line, status, body) in refusals {
        let faults = FaultConfig {
            token_status: Some(line),
            token_body: body,
            ..FaultConfig::default()
        };
        let (result, sends, failures, kept) = refreshed_under(faults);
        assert_eq!((result, sends), (Err(AuthError::TokenHttp(status)), 1));
        heard_retryable(&failures, kept).unwrap();
    }

    // The seed: an answer no retry mends, a token reply that cannot be read: the engine
    // hears the 401 itself.
    let faults = FaultConfig {
        malformed_token_json: true,
        ..FaultConfig::default()
    };
    let (result, _, failures, kept) = refreshed_under(faults);
    assert_eq!(result, Err(AuthError::InvalidTokenResponse));
    assert!(heard_retryable(&failures, kept).is_err());
}

#[test]
fn an_answer_with_an_expired_access_token_keeps_its_rotated_refresh_token() {
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    provider(&world).set_faults(FaultConfig {
        expired_token: true,
        ..FaultConfig::default()
    });
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.hold = false;
    host.settle();
    // The rotated pair is committed; its access token is expired, so the request's second
    // chance never leaves, and it is not parked again.
    assert_eq!(host.results, [Ok(Refreshed::Committed)]);
    assert_eq!((record(&world).0, host.sent.len()), (1, 1));
    assert_eq!(host.account().0, "signed-in");
    provider(&world).set_faults(FaultConfig::default());
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    assert_eq!(provider(&world).refreshes(), 2);
}

#[test]
fn a_failed_refresh_after_another_sessions_resends_instead_of_failing() {
    let world = World::new();
    let (mut host, step) = refresh_step(&world);
    // The step's refresh fails in a way a retry may mend; meanwhile another session commits
    // a newer token.
    let outage = step.refresh_with(&Refusing(503));
    assert_eq!(outage.result(), Err(AuthError::TokenHttp(503)));
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    assert_eq!(
        host.door.refreshed(step.ticket(), outage),
        Verdict::Accepted
    );
    host.hold = false;
    host.hold_refresh = false;
    host.settle();
    assert_eq!((host.refreshed, provider(&world).refreshes()), (0, 1));
    assert_eq!(bearers_sent(&host).len(), 2);
    assert_eq!(profiles(&mut host, 1), ["alice"]);
    assert!(failed(&mut host).is_empty());
}

/// A request parked behind a refresh that failed, sent again with the token another session
/// committed meanwhile: two sends, one refresh, the profile shown and no failure.
fn resent_after_failure(
    sent: usize,
    refreshes: u64,
    shown: &[String],
    failures: usize,
) -> Result<(), String> {
    match (sent, refreshes, shown, failures) {
        (2, 1, [alice], 0) if alice == "alice" => Ok(()),
        seen => Err(format!("a newer token's request failed instead: {seen:?}")),
    }
}

#[test]
fn seeded_a_failure_landing_while_the_lease_is_held_fails_a_refreshed_request() {
    let world = World::new();
    let (mut host, step) = refresh_step(&world);
    let outage = step.refresh_with(&Refusing(503));
    assert_eq!(outage.result(), Err(AuthError::TokenHttp(503)));
    // Another session commits a newer token, then holds the lease as the outage lands.
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    let held = world.store.lease().unwrap();
    assert_eq!(host.door.refreshed(step.ticket(), outage), Verdict::Delayed);
    assert!(!host.door.settled());
    drop(held);
    host.hold = false;
    host.hold_refresh = false;
    host.settle();
    let (sent, refreshes) = (bearers_sent(&host), provider(&world).refreshes());
    let (shown, failures) = (profiles(&mut host, 1), failed(&mut host));
    resent_after_failure(sent.len(), refreshes, &shown, failures.len()).unwrap();
    assert_ne!(sent[0], sent[1]);
    assert_eq!(host.refreshed, 0);

    // The seed: the outage applied before the door can see the newer token, as a door that
    // took it while the lease was held did: the request heard the failure.
    let world = World::new();
    let (mut host, step) = refresh_step(&world);
    let outage = step.refresh_with(&Refusing(503));
    assert_eq!(
        host.door.refreshed(step.ticket(), outage),
        Verdict::Accepted
    );
    assert_eq!(other(&world).refresh_access(), Ok(Refreshed::Committed));
    host.hold = false;
    host.hold_refresh = false;
    host.settle();
    let (sent, refreshes) = (bearers_sent(&host).len(), provider(&world).refreshes());
    let (shown, failures) = (profiles(&mut host, 1), failed(&mut host));
    assert!(resent_after_failure(sent, refreshes, &shown, failures.len()).is_err());
}

/// Both bearer resources shown and no failure heard.
fn both_shown(shown: &[String], failures: &[(String, String)]) -> Result<(), String> {
    match (shown, failures) {
        ([a, b], []) if a == "alice" && b == "alice" => Ok(()),
        seen => Err(format!(
            "a request parked under a later turn failed: {seen:?}"
        )),
    }
}

/// Two bearer requests: the first parked under turn 0 and its refresh step taken; another
/// session commits turn 1 and the first is sent again with it; the second, sent under turn 1,
/// is refused and parks. Then the turn-0 step's outage lands. The door and the step it asks
/// for next.
fn parked_under_a_later_turn(world: &World) -> (Host<'_>, Vec<RefreshWork>) {
    let mut host = signed_in(world);
    host.hold_refresh = true;
    let [first, second]: [_; 2] = std::mem::take(&mut host.held).try_into().unwrap();
    provider(world).expire_access();
    assert_eq!(host.dispatch_all(&[first]), [Ok(Verdict::Queued)]);
    host.run_refresh();
    let [step]: [_; 1] = std::mem::take(&mut host.refresh_held).try_into().unwrap();
    let outage = step.refresh_with(&Refusing(503));
    assert_eq!(other(world).refresh_access(), Ok(Refreshed::Committed));
    host.door.pump();
    let [again]: [_; 1] = host.door.take_work().try_into().unwrap();
    assert_eq!(host.dispatch(&again), Ok(Verdict::Accepted));
    provider(world).expire_access();
    assert_eq!(host.dispatch_all(&[second]), [Ok(Verdict::Queued)]);
    assert_eq!(
        host.door.refreshed(step.ticket(), outage),
        Verdict::Accepted
    );
    host.run_refresh();
    let next = std::mem::take(&mut host.refresh_held);
    (host, next)
}

#[test]
fn seeded_a_failure_drains_requests_parked_under_a_later_turn() {
    let world = World::with(bearers(2));
    let (mut host, next) = parked_under_a_later_turn(&world);
    assert_eq!(
        next.len(),
        1,
        "the later turn's request asks for its own refresh"
    );
    for step in next {
        let done = step.refresh_with(&LoopbackHttpTransport);
        assert_eq!(host.door.refreshed(step.ticket(), done), Verdict::Accepted);
    }
    host.hold = false;
    host.hold_refresh = false;
    host.settle();
    let (shown, failures) = (profiles(&mut host, 2), failed(&mut host));
    both_shown(&shown, &failures).unwrap();
    assert_eq!(provider(&world).refreshes(), 2);

    // The seed: the later turn's own refresh fails too: the request parked under it hears it.
    let world = World::with(bearers(2));
    let (mut host, next) = parked_under_a_later_turn(&world);
    for step in next {
        let outage = step.refresh_with(&Refusing(503));
        assert_eq!(
            host.door.refreshed(step.ticket(), outage),
            Verdict::Accepted
        );
    }
    host.hold = false;
    host.hold_refresh = false;
    host.settle_local();
    let (shown, failures) = (profiles(&mut host, 2), failed(&mut host));
    assert!(both_shown(&shown, &failures).is_err());
}

#[test]
fn seeded_a_request_cancelled_after_it_was_handed_out_again_is_sent() {
    for by_retry in [false, true] {
        let world = World::new();
        let (mut host, work, reply) = refused_once(&world);
        assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
        host.settle();
        assert_eq!(provider(&world).refreshes(), 1);
        let [retry]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
        // The host's carrier stops carrying the request between its hand-out and dispatch,
        // through the capability it first had or the one it was handed out again under.
        let cancelled = if by_retry {
            retry.capability()
        } else {
            work.capability()
        };
        host.door.cancel(cancelled);
        let sent = &mut host.sent;
        let refused = host.door.dispatch(&retry, |out| send(sent, out));
        assert_eq!(refused.err(), Some(Verdict::StaleGeneration));
        assert_eq!(host.sent.len(), 1, "a cancelled request was sent again");
    }

    // The seed: the same retry, not cancelled: it is sent, which the check above refuses.
    let world = World::new();
    let (mut host, work, reply) = refused_once(&world);
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.settle();
    let [retry]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
    assert_eq!(host.dispatch(&retry), Ok(Verdict::Accepted));
    assert_eq!(host.sent.len(), 2);
}

/// The Notebook whose bearer resource asks for `whoAmI(who)`, and a button that moves `who`
/// from "a" to "b", which supersedes the request for "a" under the same login.
fn switchable(source: String) -> String {
    let edits = [
        ("source whoAmI()", "source whoAmI(q: string)"),
        ("/api/me\"", "/api/me?q={q}\""),
        ("whoAmI() when", "whoAmI(who) when"),
        (
            "component Notebook:\n",
            "component Notebook:\n  state who = \"a\"\n",
        ),
        (
            "  action signIn:\n",
            "  action other:\n    who = \"b\"\n  action signIn:\n",
        ),
        (
            "      button \"Sign in\"",
            "      button \"Other\" press=other testId=\"other\"\n      button \"Sign in\"",
        ),
    ];
    let mut source = source;
    for (anchor, edit) in edits {
        assert_eq!(source.matches(anchor).count(), 1, "{anchor}");
        source = source.replacen(anchor, edit, 1);
    }
    source
}

/// The URLs each request was sent to, as `a` or `b`.
fn asked(host: &Host<'_>) -> Vec<String> {
    let query = |sent: &Sent| sent.url.rsplit_once("q=").map(|(_, q)| q.to_owned());
    host.sent.iter().filter_map(query).collect()
}

/// Send the held work, and settle with nothing held.
fn release(host: &mut Host<'_>) {
    host.hold = false;
    let held = std::mem::take(&mut host.held);
    host.dispatch_all(&held);
    host.settle();
}

/// A late 401 to a request its engine superseded: not parked, no refresh asked for.
fn left_to_the_engine(verdict: Verdict, steps: usize) -> Result<(), String> {
    match (verdict, steps) {
        (Verdict::Queued, _) | (_, 1..) => Err(format!(
            "a superseded request's 401 waited on a refresh: {verdict:?}, {steps} steps"
        )),
        _ => Ok(()),
    }
}

#[test]
fn seeded_a_request_its_engine_superseded_waits_on_a_refresh() {
    // The request for "a" is refused 401 after the engine superseded it with "b".
    let world = World::with(switchable);
    let (mut host, work, reply) = refused_once(&world);
    assert_eq!(asked(&host), ["a"]);
    host.press("other");
    let verdict = host.door.deliver(work.capability(), reply);
    let steps = host.door.take_refresh().len();
    println!("a superseded request's late 401: {verdict:?}");
    left_to_the_engine(verdict, steps).unwrap();
    assert_eq!(provider(&world).refreshes(), 0);
    release(&mut host);
    assert_eq!(asked(&host), ["a", "b", "b"]);
    assert_eq!(profiles(&mut host, 1), ["alice"]);

    // Parked before the engine superseded it, and handed out again by the refresh: the
    // engine's own request is sent, and the superseded one never again.
    let world = World::with(switchable);
    let (mut host, work, reply) = refused_once(&world);
    assert_eq!(host.door.deliver(work.capability(), reply), Verdict::Queued);
    host.settle();
    let [retry]: [_; 1] = std::mem::take(&mut host.held).try_into().unwrap();
    host.press("other");
    assert_eq!(host.dispatch(&retry), Err(Verdict::StaleGeneration));
    release(&mut host);
    assert_eq!(asked(&host), ["a", "b"]);
    assert_eq!(provider(&world).refreshes(), 1);
    assert_eq!(profiles(&mut host, 1), ["alice"]);

    // Parked, then superseded while its refresh is out: dropped when the refresh lands.
    let world = World::with(switchable);
    let (mut host, step) = refresh_step(&world);
    host.post("other", None);
    host.door.pump();
    let done = step.refresh_with(&LoopbackHttpTransport);
    assert_eq!(host.door.refreshed(step.ticket(), done), Verdict::Accepted);
    let handed = host.door.take_work();
    assert!(
        handed.iter().all(|work| work.url().ends_with("q=b")),
        "{handed:?}"
    );
    host.held.extend(handed);
    host.hold_refresh = false;
    release(&mut host);
    assert_eq!(asked(&host), ["a", "b"]);
    assert_eq!(profiles(&mut host, 1), ["alice"]);

    // The seed: the 401 that reaches the door before the engine moves on, as a door that
    // does not ask the engine treats a late one: it parks and asks for a refresh.
    let world = World::with(switchable);
    let (mut host, work, reply) = refused_once(&world);
    let verdict = host.door.deliver(work.capability(), reply);
    let steps = host.door.take_refresh().len();
    assert!(left_to_the_engine(verdict, steps).is_err());
}

#[test]
fn seeded_in_flight_401_after_account_switch_never_retries_with_new_accounts_bearer() {
    let world = World::new();
    let (mut host, alice_work, alice_401) = refused_once(&world);
    let alice_sent_count = host.sent.len();
    assert_eq!(alice_sent_count, 1);

    // Account A (Alice) signs out and Account B (Bob) signs in while Alice's 401 is in flight.
    host.hold = false;
    host.press("sign-out");
    assert_eq!(host.account().0, "signed-out");
    host.pick("bob");
    host.press("sign-in");
    assert_eq!(host.account().1, "bob");
    assert_eq!(profiles(&mut host, 1), ["bob"]);
    let sent_before_stale_401 = host.sent.len();
    let refreshes_before = provider(&world).refreshes();

    // Deliver Alice's stale 401 after Bob is signed in: MUST be refused with StaleGeneration,
    // trigger zero refreshes, and NEVER retry Alice's request with Bob's bearer token.
    let verdict = host
        .door
        .deliver(alice_work.capability(), alice_401.clone());
    assert_eq!(verdict, Verdict::StaleGeneration);
    host.settle();
    assert_eq!(provider(&world).refreshes(), refreshes_before);
    assert_eq!(
        host.sent.len(),
        sent_before_stale_401,
        "Alice's 401 after switching to Bob must not resend any request"
    );
    assert_eq!(profiles(&mut host, 1), ["bob"]);

    // W1 negative control (seed): delivering Alice's 401 before switching accounts WOULD park
    // and trigger a refresh + retry.
    let world_same = World::new();
    let (mut host_same, same_work, same_401) = refused_once(&world_same);
    let verdict_same = host_same.door.deliver(same_work.capability(), same_401);
    assert_eq!(verdict_same, Verdict::Queued);
}
