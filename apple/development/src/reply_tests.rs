use super::*;
use exact_core_engine::Compiled;
use exact_engine_api::{CapabilityInfo, Platform, Reply, DEFAULT_VIEWPORT};
use exact_scene::Metrics;
use std::path::Path;

const SESSION: u64 = 7;

struct Measure;

impl Platform for Measure {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: text.len() as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}

fn boot() -> Session {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("replies.contract");
    let plan = Compiled::new(&fixture).unwrap().plan().encode();
    let engine = exact_apple_session::core_engine(
        &plan,
        SESSION,
        Box::new(Measure),
        exact_engine_api::Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        },
    )
    .unwrap();
    Session::prepared::<false>(engine).unwrap()
}

#[derive(Default)]
struct Resident {
    listener: Listener,
}

impl Resident {
    fn start(&mut self, session: &mut Session, record: Record) {
        let record = serde_json::to_vec(&record).unwrap();
        let mut count = 0;
        unsafe {
            let bytes = exact_host_begin(
                (&mut self.listener as *mut Listener).cast(),
                (session as *mut Session).cast(),
                record.as_ptr(),
                record.len(),
                &mut count,
            );
            assert_eq!(
                serde_json::from_slice::<Value>(slice::from_raw_parts(bytes, count)).unwrap(),
                json!({})
            );
        }
    }

    fn request(&mut self, session: &mut Session, record: Record) -> Answered {
        self.start(session, record);
        self.end(session).unwrap()
    }

    fn end(&mut self, session: &mut Session) -> Result<Answered, String> {
        let mut count = 0;
        unsafe {
            let bytes = exact_host_end(
                (&mut self.listener as *mut Listener).cast(),
                (session as *mut Session).cast(),
                b"null".as_ptr(),
                4,
                true,
                &mut count,
            );
            let wire =
                serde_json::from_slice::<Value>(slice::from_raw_parts(bytes, count)).unwrap();
            serde_json::from_value(wire["result"].clone()).unwrap_or_else(|e| panic!("{e}: {wire}"))
        }
    }

    fn requests(&mut self, session: &mut Session) -> Vec<CapabilityInfo> {
        let Answered::Requests(work) = self.request(session, Record::Requests) else {
            panic!("the listener must publish its requests");
        };
        work.into_iter().map(|work| work.capability).collect()
    }

    fn issue(&mut self, session: &mut Session) -> CapabilityInfo {
        assert!(matches!(
            self.request(session, Record::Open("/".into())),
            Answered::Opened(Ok(_))
        ));
        let requests = self.requests(session);
        assert_eq!(requests.len(), 1);
        let issued = requests.into_iter().next().unwrap();
        assert!(((1 << 52)..(1 << 53)).contains(&issued.generation));
        assert_ne!(issued.owner, 0);
        issued
    }

    fn reply(&mut self, session: &mut Session, capability: &CapabilityInfo, text: &str) -> Verdict {
        let Answered::Replied(verdict) = self.request(session, delivery(capability, text)) else {
            panic!("the listener must report the reply verdict");
        };
        verdict
    }
}

#[test]
fn mounted_position_lookup_uses_the_installed_publication() {
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let dir = std::env::temp_dir().join(format!("exact-apple-mounted-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let dir = Scratch(dir);
    let entry = dir.0.join("app.contract");
    let original =
        "component App\n  view\n    column\n      text \"Original\" testId=\"original\"\n";
    std::fs::write(&entry, original).unwrap();
    let boot = || {
        let compiled = Compiled::new(&entry).unwrap();
        let engine = exact_apple_images::captured::both::E::compiled(&compiled, SESSION).unwrap();
        Session::prepared::<true>(engine).unwrap()
    };
    let mut mounted = boot();
    let revision = |session: &mut Session| {
        let engine = &session.engine().unwrap().engine;
        engine
            .development_locations()
            .unwrap()
            .0
            .contract_revision()
            .unwrap()
            .to_owned()
    };
    let old_revision = revision(&mut mounted);
    let changed = original.replace(
        "      text \"Original\"",
        "      text \"Inserted\" testId=\"inserted\"\n      text \"Original\"",
    );
    assert_ne!(original, changed);
    std::fs::write(&entry, changed).unwrap();
    let mut rebuilt = boot();
    let new_revision = revision(&mut rebuilt);
    assert_ne!(old_revision, new_revision);
    let mut resident = Resident::default();
    for (original, line, expected) in [
        (true, 4, "original"),
        (false, 4, "inserted"),
        (false, 5, "original"),
    ] {
        let session = if original { &mut mounted } else { &mut rebuilt };
        let request = Record::MountedAt {
            place: exact_session_host::SourcePosition {
                file: "app.contract".into(),
                line,
                col: Some(7),
            },
            sites: vec![],
            source_revision: if original {
                old_revision.clone()
            } else {
                new_revision.clone()
            },
        };
        let Answered::Located(Some(located)) = resident.request(session, request) else {
            panic!("the Apple carrier must resolve the mounted position");
        };
        assert_eq!(located.file, "app.contract");
        assert_eq!(located.position[..2], [line, 7]);
        assert_eq!(located.nodes.len(), 1);
        assert_eq!(located.sites, [located.nodes[0].site]);
        assert_eq!(located.nodes[0].test_id.as_deref(), Some(expected));
    }
    let before = turns(&mut mounted);
    resident.start(
        &mut mounted,
        Record::MountedAt {
            place: exact_session_host::SourcePosition {
                file: "app.contract".into(),
                line: 4,
                col: Some(7),
            },
            sites: vec![],
            source_revision: new_revision,
        },
    );
    let refused = resident.end(&mut mounted).unwrap_err();
    assert!(
        refused.contains("source differs") && refused.contains("reopen"),
        "{refused}"
    );
    assert_eq!(turns(&mut mounted), before);
}

fn delivery(capability: &CapabilityInfo, text: &str) -> Record {
    Record::Reply {
        capability: capability.clone(),
        reply: Reply::Response {
            status: 200,
            headers: vec![],
            body: serde_json::to_vec(&json!({"text": text})).unwrap(),
        },
    }
}

fn shown(session: &mut Session, expected: &str) {
    shown_at(session, "message", expected);
}

fn shown_at(session: &mut Session, test_id: &str, expected: &str) {
    let engine = session.engine().unwrap();
    let Asked::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .unwrap()
    else {
        panic!("{test_id} must be mounted");
    };
    assert!(matches!(
        engine.sync(Question::Text { node }),
        Ok(Asked::Texts(texts)) if texts == [expected]
    ));
}

fn turns(session: &mut Session) -> usize {
    session.engine().unwrap().engine.turns(0).len()
}

struct ImageOwner(*mut c_void);

impl Drop for ImageOwner {
    fn drop(&mut self) {
        unsafe { exact_apple_images::exact_images_free(self.0) };
    }
}

fn replacement_order<const SKIP_DRAIN: bool>(edits: usize) -> Result<(), String> {
    use exact_apple_images::{revision::*, snapshot::*, *};
    use sha2::{Digest, Sha256};

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-list/app.contract");
    let mut compiled = Compiled::new(&fixture).unwrap().plan().clone();
    let first = compiled.strings.len();
    compiled.strings.push("one");
    compiled.strings.push("two");
    let plan = compiled.encode();
    compiled.strings.set(first, "two");
    compiled.strings.set(first + 1, "one");
    let reordered = compiled.encode();
    assert_ne!(plan, reordered);
    let raw = resident_image_session(SESSION, || {
        exact_apple_session::core_engine(&plan, SESSION, Box::new(Measure), DEFAULT_VIEWPORT)
    })
    .unwrap();
    let _owner = ImageOwner(raw);
    let node = unsafe {
        let s = &mut *raw.cast::<Session>();
        s.engine().unwrap().open("/").unwrap();
        Listener::node(s, "search".into()).unwrap().unwrap()
    };
    let before = turns(unsafe { &mut *raw.cast::<Session>() });
    let snapshot = unsafe { exact_snapshot_create() };
    let revision = unsafe { exact_images_take(raw) };
    assert!(!revision.is_null());
    assert!(unsafe { exact_snapshot_apply(snapshot, revision) });
    let header = unsafe { &*exact_snapshot_header(snapshot) };
    let shown_node = unsafe { exact_snapshot_node(snapshot, node).as_ref() }.unwrap();
    let target = Target::new(header.revision, node, shown_node.generation);
    let ack = exact_engine_api::Acknowledgement::new(SESSION, header.revision, header.generation);
    assert!(unsafe { exact_images_acknowledge(raw, &ack) });
    unsafe {
        exact_revision_release(revision);
        exact_snapshot_free(snapshot);
    }
    let shown = unsafe { exact_images_shown_identity(raw) };
    assert!(!shown.is_null());
    let values: Vec<_> = (0..edits).map(|index| format!("edit-{index}")).collect();
    for value in &values {
        let mut queued = false;
        let accepted = unsafe {
            exact_images_text(
                raw,
                &target,
                shown,
                value.as_ptr(),
                value.len(),
                &mut queued,
            )
        };
        assert!(accepted && queued);
    }
    unsafe { captured::exact_shown_identity_release(shown) };

    let mut table = b"XST\x02".to_vec();
    table.extend(Sha256::digest(&plan));
    table.extend(0u32.to_le_bytes());
    table.extend(b"{}");
    table.extend(Sha256::digest(&table));
    let mut listener = Listener {
        selections: Some(table),
        ..Listener::default()
    };
    let mut wire = serde_json::to_value(Record::SetToken {
        name: "ink".into(),
        value: "blue".into(),
        range: None,
    })
    .unwrap();
    wire["set_token"]["publication"] = json!(reordered);
    let wire = serde_json::to_vec(&wire).unwrap();
    let mut len = 0;
    let started = std::time::Instant::now();
    let answer: Value = unsafe {
        let listener = (&mut listener as *mut Listener).cast();
        let out = if SKIP_DRAIN {
            host_begin::<true>(listener, raw, wire.as_ptr(), wire.len(), &mut len)
        } else {
            exact_host_begin(listener, raw, wire.as_ptr(), wire.len(), &mut len)
        };
        serde_json::from_slice(slice::from_raw_parts(out, len)).unwrap()
    };
    assert_eq!(answer, json!({"edited": true}));
    assert!(listener.kept);
    let s = unsafe { &mut *raw.cast::<Session>() };
    let e = s.engine().unwrap();
    let recorded = e.turns(before as u64);
    eprintln!(
        "replacement with {edits} queued edits: {} turns in {:?}",
        recorded.len(),
        started.elapsed()
    );
    if recorded.len() != edits || !recorded.iter().zip(&values).all(|(turn, text)| {
        turn.verdict == Verdict::Accepted
            && matches!(&turn.cause, Cause::Event(Event::Text { node: id, text: value }) if *id == node && value == text)
    }) {
        return Err("replacement reached the head before its queued edits".into());
    }
    e.engine
        .style_trace_from(node, "height", &listener.selections()?)?;
    let live = e.engine.plan().encode();
    listener.bound_selections(&live, &plan, false)?;
    assert!(matches!(
        e.sync(Question::Text { node }),
        Ok(Asked::Texts(texts)) if texts == [values.last().unwrap().clone()]
    ));
    assert!(unsafe { exact_images_run(raw) });
    assert_eq!(
        turns(unsafe { &mut *raw.cast::<Session>() }),
        before + edits
    );
    Ok(())
}

#[test]
fn design_replacement_settles_the_carriers_older_edits_in_order() {
    for edits in [2, 16] {
        replacement_order::<false>(edits).unwrap();
        assert_eq!(
            replacement_order::<true>(edits).unwrap_err(),
            "replacement reached the head before its queued edits"
        );
    }
}

fn refusal_preserves_work(
    resident: &mut Resident,
    session: &mut Session,
    refused: &CapabilityInfo,
    expected: Verdict,
    fresh: &CapabilityInfo,
) {
    let count = turns(session);
    assert_eq!(resident.reply(session, refused, "Wrong answer"), expected);
    assert_eq!(turns(session), count);
    assert_eq!(
        resident.requests(session).as_slice(),
        std::slice::from_ref(fresh)
    );
    shown(session, "Waiting");
}

fn land(resident: &mut Resident, session: &mut Session, fresh: &CapabilityInfo) {
    let count = turns(session);
    assert_eq!(
        resident.reply(session, fresh, "Fresh answer"),
        Verdict::Accepted
    );
    assert_eq!(turns(session), count + 1);
    assert!(resident.requests(session).is_empty());
    shown(session, "Fresh answer");
}

#[test]
fn old_construction_does_not_answer_the_reused_ticket() {
    let old = Resident::default().issue(&mut boot());
    let mut session = boot();
    let mut resident = Resident::default();
    assert_eq!(
        resident.reply(&mut session, &old, "No work"),
        Verdict::UnknownCapability
    );

    let fresh = resident.issue(&mut session);
    assert_eq!(
        (old.session, old.ticket, old.owner, old.kind),
        (fresh.session, fresh.ticket, fresh.owner, fresh.kind)
    );
    assert_ne!(old.generation, fresh.generation);
    refusal_preserves_work(
        &mut resident,
        &mut session,
        &old,
        Verdict::UnknownCapability,
        &fresh,
    );
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_owner_can_retry_with_the_outstanding_record() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    let legacy = CapabilityInfo {
        owner: 0,
        generation: 1,
        ..fresh.clone()
    };
    refusal_preserves_work(
        &mut resident,
        &mut session,
        &legacy,
        Verdict::OwnerGone,
        &fresh,
    );
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_owner_cannot_answer_ended_work() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    land(&mut resident, &mut session, &fresh);
    let legacy = CapabilityInfo {
        owner: 0,
        generation: 1,
        ..fresh
    };
    let count = turns(&mut session);
    assert_eq!(
        resident.reply(&mut session, &legacy, "Ended answer"),
        Verdict::UnknownCapability
    );
    assert_eq!(turns(&mut session), count);
    assert!(resident.requests(&mut session).is_empty());
    shown(&mut session, "Fresh answer");
}

#[test]
fn duplicate_has_the_door_verdict_without_a_second_engine_turn() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    land(&mut resident, &mut session, &fresh);
    let count = turns(&mut session);
    assert_eq!(
        resident.reply(&mut session, &fresh, "Duplicate answer"),
        Verdict::Consumed
    );
    assert_eq!(turns(&mut session), count);
    assert!(resident.requests(&mut session).is_empty());
    shown(&mut session, "Fresh answer");
}

fn check_refused_reply(history: usize, rescan: bool) -> Result<(), usize> {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../session/tests/refused-reply.contract");
    let engine = exact_apple_images::captured::both::E::from_app(&fixture, SESSION).unwrap();
    let mut session = Session::prepared::<false>(engine).unwrap();
    let mut resident = Resident::default();
    let capability = resident.issue(&mut session);
    let initial = turns(&mut session);
    for _ in 0..history {
        let engine = session.engine().unwrap();
        assert_eq!(
            engine.post(Event::Clock { by_ms: Some(1.0) }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    let before = initial + history;
    assert_eq!(turns(&mut session), before);
    let reply = Record::Reply {
        capability: capability.clone(),
        reply: Reply::Failed {
            kind: exact_engine_api::FailureKind::Network,
            message: "network failed".into(),
        },
    };
    shown_at(&mut session, "status", "Loading");
    resident.listener.seed_rescan = rescan;
    let start = std::time::Instant::now();
    let answer = resident.request(&mut session, reply.clone());
    let elapsed = start.elapsed();
    let visits = resident.listener.lookup_visits;
    assert_eq!(resident.listener.ended, [capability.ticket]);
    assert!(resident.requests(&mut session).is_empty());
    let engine = &session.engine().unwrap().engine;
    let landed = engine.turns(before as u64);
    let [turn] = landed.as_slice() else {
        panic!("a delivered reply must write exactly one engine turn: {landed:?}");
    };
    assert_eq!(turn.cause, Cause::Deliver(capability.ticket));
    assert_eq!(turn.verdict, Verdict::CommitRefused);
    let cause = engine
        .detail(turn.index)
        .unwrap()
        .refusal
        .as_deref()
        .unwrap();
    assert!(cause.contains("NonFiniteValue"), "{cause}");
    assert!(
        matches!(&answer, Answered::ReplyCommitRefused { cause: reported } if reported == cause),
        "the delivered refusal must carry its engine cause, got {answer:?}"
    );
    assert!(matches!(
        resident.request(&mut session, reply),
        Answered::Replied(Verdict::Consumed)
    ));
    assert_eq!(resident.listener.ended, [capability.ticket]);
    assert_eq!(turns(&mut session), before + 1);
    shown_at(&mut session, "status", "Loading");
    println!("{history} earlier turns: {visits} visits, bound 2, {elapsed:?}");
    // One outstanding exchange and one turn detail, regardless of history.
    if visits > 2 {
        return Err(visits);
    }
    assert_eq!(visits, 2);
    Ok(())
}

#[test]
fn delivered_commit_refusal_spends_the_ticket_and_reports_its_own_cause() {
    for history in [8, 64] {
        check_refused_reply(history, false).unwrap();
        assert_eq!(check_refused_reply(history, true), Err(3));
    }
}

#[test]
fn the_wire_record_must_match_session_and_owner() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    for wrong in [
        CapabilityInfo {
            session: fresh.session + 1,
            ..fresh.clone()
        },
        CapabilityInfo {
            owner: fresh.owner + 1,
            ..fresh.clone()
        },
        CapabilityInfo {
            session: fresh.session + 1,
            owner: 0,
            ..fresh.clone()
        },
        CapabilityInfo {
            kind: serde_json::from_value(json!("Subscription")).unwrap(),
            owner: 0,
            ..fresh.clone()
        },
    ] {
        refusal_preserves_work(
            &mut resident,
            &mut session,
            &wrong,
            Verdict::UnknownCapability,
            &fresh,
        );
    }
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn abort_preserves_the_reply_for_retry() {
    let mut session = boot();
    let mut resident = Resident::default();
    let fresh = resident.issue(&mut session);
    let count = turns(&mut session);
    resident.start(&mut session, delivery(&fresh, "Aborted answer"));
    unsafe { exact_host_abort((&mut resident.listener as *mut Listener).cast()) };
    assert!(
        matches!(resident.end(&mut session), Err(error) if error == "no record; begin one first")
    );
    assert_eq!(turns(&mut session), count);
    assert_eq!(
        resident.requests(&mut session).as_slice(),
        std::slice::from_ref(&fresh)
    );
    shown(&mut session, "Waiting");
    land(&mut resident, &mut session, &fresh);
}

#[test]
fn legacy_lookup_visits_each_catalogue_row_at_most_once() {
    for size in [8, 64] {
        let mut session = boot();
        let mut resident = Resident::default();
        let mut issued = resident.issue(&mut session);
        for _ in 1..size {
            land(&mut resident, &mut session, &issued);
            let node = Listener::node(&mut session, "advance".into())
                .unwrap()
                .unwrap();
            let engine = session.engine().unwrap();
            assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(engine.run(), Verdict::Accepted);
            let requests = resident.requests(&mut session);
            let [next] = requests.as_slice() else {
                panic!("advance must issue exactly one request");
            };
            assert!(next.ticket > issued.ticket);
            issued = next.clone();
        }
        let legacy = CapabilityInfo {
            owner: 0,
            generation: 1,
            ..issued.clone()
        };
        let limit = 2 * size - 1;
        assert_eq!(resident.listener.work.len(), size);
        assert_eq!(resident.listener.ended.len(), size - 1);
        let turns_before = turns(&mut session);
        let mut within_bound = |seed| {
            resident.listener.seed_rescan = seed;
            resident.listener.lookup_visits = 0;
            let start = std::time::Instant::now();
            assert_eq!(
                resident.reply(&mut session, &legacy, "Legacy answer"),
                Verdict::OwnerGone
            );
            let visits = resident.listener.lookup_visits;
            println!(
                "{size} work rows: {visits} visits, bound {limit}, {:?}",
                start.elapsed()
            );
            visits <= limit
        };
        assert!(within_bound(false));
        assert!(!within_bound(true));
        assert_eq!(turns(&mut session), turns_before);

        resident.listener.seed_rescan = false;
        resident.listener.lookup_visits = 0;
        let stale = CapabilityInfo {
            generation: issued.generation ^ 1,
            ..issued.clone()
        };
        let start = std::time::Instant::now();
        assert_eq!(
            resident.reply(&mut session, &stale, "Stale answer"),
            Verdict::UnknownCapability
        );
        let visits = resident.listener.lookup_visits;
        println!(
            "{size} work rows, stale: {visits} visits, {:?}",
            start.elapsed()
        );
        assert_eq!(visits, size);
        assert_eq!(turns(&mut session), turns_before);

        resident.listener.lookup_visits = 0;
        let start = std::time::Instant::now();
        land(&mut resident, &mut session, &issued);
        let visits = resident.listener.lookup_visits;
        println!(
            "{size} work rows, accepted: {visits} visits, {:?}",
            start.elapsed()
        );
        assert_eq!(visits, size);
    }
}

#[cfg(exact_native)]
fn resident_alert_refuses_a_reopened_publication(restamp: bool) -> Result<(), &'static str> {
    use exact_apple_images::{revision::*, snapshot::*, *};

    fn publication() -> (ImageOwner, Target, exact_engine_api::ShownIdentity) {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-alerts/app.contract");
        let plan = Compiled::new(&fixture).unwrap().plan().encode();
        let raw = resident_image_session(SESSION, || {
            exact_apple_session::core_engine(&plan, SESSION, Box::new(Measure), DEFAULT_VIEWPORT)
        })
        .unwrap();
        let owner = ImageOwner(raw);
        unsafe {
            let session = &mut *raw.cast::<Session>();
            session.engine().unwrap().open("/").unwrap();
            let node = Listener::node(session, "remove".into()).unwrap().unwrap();
            let revision = exact_images_take(raw);
            assert!(!revision.is_null());
            let snapshot = exact_snapshot_create();
            assert!(exact_snapshot_apply(snapshot, revision));
            let header = &*exact_snapshot_header(snapshot);
            let shown = exact_snapshot_node(snapshot, node)
                .as_ref()
                .expect("alert action was published");
            let target = Target::new(header.revision, node, shown.generation);
            assert!(exact_images_acknowledge(
                raw,
                &exact_engine_api::Acknowledgement::new(
                    SESSION,
                    header.revision,
                    header.generation,
                )
            ));
            exact_revision_release(revision);
            exact_snapshot_free(snapshot);
            let token = exact_images_shown_identity(raw);
            assert!(!token.is_null());
            let identity = *token;
            captured::exact_shown_identity_release(token);
            (owner, target, identity)
        }
    }

    let (first, old, captured) = publication();
    drop(first);
    let (current, target, identity) = publication();
    assert_eq!(
        (old.revision, old.node, old.generation),
        (target.revision, target.node, target.generation)
    );
    assert_ne!(captured, identity);
    let mut listener = Listener::default();
    let listener_raw = (&mut listener as *mut Listener).cast();
    let session = || unsafe { &mut *current.0.cast::<Session>() };
    let before = turns(session());
    let token = if restamp { identity } else { captured };
    let delivered = unsafe { exact_host_alert_action(listener_raw, current.0, &old, &token) };
    if delivered || turns(session()) != before {
        return Err("the retired alert action dispatched against the reopened session");
    }
    assert_eq!(listener.alert_verdict, Some(Verdict::Dropped));
    assert!(unsafe { exact_images_take(current.0) }.is_null());
    assert!(unsafe { exact_host_alert_action(listener_raw, current.0, &target, &identity) });
    assert_eq!(turns(session()), before + 1);
    assert_eq!(listener.alert_verdict, Some(Verdict::Accepted));
    let revision = unsafe { exact_images_take(current.0) };
    assert!(
        !revision.is_null(),
        "the current alert action did not publish"
    );
    unsafe { exact_revision_release(revision) };
    Ok(())
}

#[cfg(exact_native)]
#[test]
fn resident_alert_checks_the_construction_before_running_a_turn() {
    resident_alert_refuses_a_reopened_publication(false).unwrap();
    assert_eq!(
        resident_alert_refuses_a_reopened_publication(true),
        Err("the retired alert action dispatched against the reopened session")
    );
}

#[test]
fn plan_flags_derive_runtime_bits_without_info_plist() {
    let dir = std::env::temp_dir().join(format!("exact-plan-flags-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rich = dir.join("rich.contract");
    std::fs::write(
        &rich,
        concat!(
            "component Rich\n",
            "  state draft = \"\"\n",
            "  state locked = false\n",
            "  action edit(text: string)\n",
            "    draft = text\n",
            "  action submit\n",
            "    draft = \"\"\n",
            "  view\n",
            "    column testId=\"root\" inert=locked\n",
            "      input value=draft input=edit submit=submit aria-label=\"Name\"\n",
            "      dialog id=\"dlg\"\n",
            "        text \"Hi\"\n",
        ),
    )
    .unwrap();
    let mut plan = Compiled::new(&rich).unwrap().plan().clone();
    plan.code_mut().resize(64 * 1024, 0);
    let rich_bytes = plan.encode();
    let flags = unsafe { exact_session_plan_flags(rich_bytes.as_ptr(), rich_bytes.len()) };
    let paged =
        exact_plan::Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&rich_bytes)
            .unwrap();
    assert!(paged.is_code_paged());
    assert_eq!(plan_flags(&paged), flags);
    assert!(!paged.is_code_materialized());
    assert_ne!(flags & PLAN_FLAG_TEST_IDENTIFIERS, 0);
    assert_ne!(flags & PLAN_FLAG_AUTHORED_INERT, 0);
    assert_ne!(flags & PLAN_FLAG_NATIVE_DIALOG_INVOKERS, 0);
    assert_ne!(flags & PLAN_FLAG_FIELD_SUBMIT, 0);

    let minimal = dir.join("min.contract");
    std::fs::write(&minimal, "component Min\n  view\n    text \"Hello\"\n").unwrap();
    let min_bytes = Compiled::new(&minimal).unwrap().plan().encode();
    let min_flags = unsafe { exact_session_plan_flags(min_bytes.as_ptr(), min_bytes.len()) };
    assert_eq!(min_flags, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seeded_null_and_corrupt_plan_return_zero_flags() {
    let null_flags = unsafe { exact_session_plan_flags(std::ptr::null(), 0) };
    assert_eq!(null_flags, 0);
    let garbage = b"not-a-valid-plan";
    let bad_flags = unsafe { exact_session_plan_flags(garbage.as_ptr(), garbage.len()) };
    assert_eq!(bad_flags, 0);
}
