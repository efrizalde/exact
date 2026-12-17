use super::*;

fn fixture() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/trials/gtk/departure"))
}

#[test]
fn seeded_activity_packages_the_owner_logo_without_network_access() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for file in ["app.json", "activities.contract"] {
        std::fs::copy(fixture().join(file), root.join(file)).unwrap();
    }
    let owner = std::fs::read_to_string(fixture().join("app.contract")).unwrap();
    let with_image = |source: &str| {
        let app = owner.replace(
            "      text \"Mountain View\"",
            &format!("      image \"{source}\" width=96"),
        );
        std::fs::write(root.join("app.contract"), app).unwrap();
        load(root)
    };
    let source = "assets/logo.png";
    assert!(with_image(source).is_err());
    std::fs::create_dir(root.join("assets")).unwrap();
    let logo = include_bytes!("../../../../apps/caltrain/assets/caltrain.png");
    std::fs::write(root.join(source), logo).unwrap();
    let installed = with_image(source).unwrap();
    assert_eq!(installed.images.files[source], logo);
    assert!(with_image("https://example.invalid/logo.png").is_err());
}

#[test]
fn seeded_activity_refuses_push_and_unsupported_sends_before_linking() {
    let app = load(fixture()).unwrap();
    assert_eq!(app.placements[0].plan.activity_slots.len(), 8);
    let staging = tempfile::tempdir().unwrap();
    let copy = |file: &str, from: &str, to: &str| {
        let content = std::fs::read_to_string(fixture().join(file)).unwrap();
        std::fs::write(staging.path().join(file), content.replace(from, to)).unwrap();
    };
    copy("activities.contract", "", "");
    copy("app.contract", "", "");
    copy("app.json", "\"title\":", "\"push\": true, \"title\":");
    assert!(load(staging.path()).is_err(), "push needs a remote service");
    copy("app.json", "", "");
    copy("app.contract", "\"immediate\"", "\"default\"");
    assert!(
        load(staging.path()).is_err(),
        "delayed dismissal has no presenter"
    );
    copy("app.contract", "\"departure\"", "\"another-kind\"");
    assert!(load(staging.path()).is_err(), "the kind is undeclared");
    copy("app.contract", "token: string?", "token: number");
    assert!(
        load(staging.path()).is_err(),
        "the activity record is malformed"
    );
    copy("app.contract", "", "");
    copy(
        "activities.contract",
        "text `${station} to ${destination}`",
        r#"image "symbol:sf/tram.fill" aria-label="Train""#,
    );
    assert!(
        load(staging.path()).is_err(),
        "the companion cannot display that image"
    );
}

#[test]
fn seeded_activity_uses_sent_state_and_only_the_named_placement() {
    let entry = load(fixture()).unwrap().placements.remove(0);
    let state = Value::record(vec![
        Value::str("Palo Alto"),
        Value::str("San Jose"),
        Value::Number(55.),
        Value::Number(300_000.),
        Value::str("Boarding"),
    ]);
    let render = Render::new(&entry, &state, None).unwrap();
    let labels = render
        .rows()
        .unwrap()
        .into_iter()
        .map(|r| r.text)
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        ["Palo Alto to San Jose", "Train 55 · Boarding", "05:00"]
    );
    assert!(Render::new(&entry, &Value::Unit, None).is_err());
}

struct NoQueries;
impl crate::Calls for NoQueries {
    fn call(&mut self, name: &str, _: &[Value], _: Answer) {
        panic!("activity command reached the query worker: {name}");
    }
}
type Board = crate::Host<NoQueries>;

fn service(host: &mut Board) -> &mut Service {
    host.activities.as_deref_mut().unwrap()
}

fn session() -> (Board, Inbox) {
    open(load(fixture()).unwrap())
}

fn open(local: Local) -> (Board, Inbox) {
    open_with(local, NoQueries)
}

fn open_with<C: crate::Calls>(
    Local {
        plan, placements, ..
    }: Local,
    calls: C,
) -> (crate::Host<C>, Inbox) {
    let (output, inbox) = futures_channel::mpsc::unbounded();
    let clock = super::super::wall::Clock::new(&plan).unwrap().unwrap();
    let mut host = crate::Host::start_measured(
        plan,
        (1, "/", |engine| {
            clock.boot(engine);
            engine.set_activities(true, None);
        }),
        calls,
        (),
        (540, 480),
        exact_linux_api::desktop_links(),
        Box::new(crate::font::Measurer),
    )
    .unwrap();
    host.activities = Some(Box::new(Service::new(placements, output)));
    host.settle().unwrap();
    host.frame().unwrap();
    (host, inbox)
}

fn press(host: &mut crate::Host<impl crate::Calls>, button: &str) {
    let id = host
        .find(button)
        .unwrap_or_else(|| panic!("missing {button}"));
    host.press(id).unwrap();
    host.frame().unwrap();
}

fn shown(inbox: &mut Inbox, status: &str) -> (String, u64) {
    let Output::Show(id, rev, _, rows) = inbox.try_recv().unwrap() else {
        panic!("no window")
    };
    assert!(rows.iter().any(|r| r.text.contains(status)));
    (id, rev)
}

fn deliver(host: &mut crate::Host<impl crate::Calls>, event: Event) {
    use super::super::{backend::Backend, worker::Action};
    host.input(Action::Activity(event)).unwrap();
    host.frame().unwrap();
}

#[test]
fn seeded_activity_waits_for_its_draw_and_retires_on_close() {
    let (mut host, mut inbox) = session();
    press(&mut host, "follow");
    let (id, first) = shown(&mut inbox, "On time");
    assert_eq!(host.unanswered(), 1);
    assert!(host.find("active").is_none());
    deliver(&mut host, Event::Drawn(id.clone(), first + 1));
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(host.text("receipt").as_deref(), Some("Tracking confirmed"));
    press(&mut host, "later");
    let (same, updated) = shown(&mut inbox, "Delayed by 10 minutes");
    assert_eq!(id, same);
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), updated));
    assert_eq!(host.unanswered(), 0);
    press(&mut host, "end");
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==id));
    deliver(&mut host, Event::Closed(id.clone()));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("follow").is_some());
    press(&mut host, "follow");
    let (next, seq) = shown(&mut inbox, "On time");
    assert_ne!(id, next);
    deliver(&mut host, Event::Closed(next.clone()));
    deliver(&mut host, Event::Drawn(next, seq));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("active").is_none());
}

#[test]
fn seeded_activity_retires_a_hidden_start_and_restores_a_hidden_update() {
    let (mut host, mut inbox) = session();
    press(&mut host, "follow");
    let (old, seq) = shown(&mut inbox, "On time");
    let due = service(&mut host).deadline().unwrap();
    service(&mut host).advance(due + 1.).unwrap();
    host.settle().unwrap();
    assert_eq!(host.unanswered(), 0);
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==old));
    deliver(&mut host, Event::Drawn(old, seq));
    assert!(service(&mut host).active.is_empty());
    press(&mut host, "follow");
    let (id, seq) = shown(&mut inbox, "On time");
    deliver(&mut host, Event::Drawn(id.clone(), seq));
    let before = service(&mut host).active[&id].state.clone();
    press(&mut host, "later");
    let (_, update) = shown(&mut inbox, "Delayed by 10 minutes");
    let due = service(&mut host).pending[&id].limit;
    service(&mut host).advance(due + 1.).unwrap();
    assert_eq!(shown(&mut inbox, "On time").0, id);
    deliver(&mut host, Event::Drawn(id.clone(), update));
    assert_eq!(service(&mut host).active[&id].state, before);
    assert_eq!(host.unanswered(), 0);
    press(&mut host, "later");
    let (_, retry) = shown(&mut inbox, "Delayed by 10 minutes");
    deliver(&mut host, Event::Drawn(id.clone(), update));
    assert_eq!(host.unanswered(), 1);
    assert_eq!(service(&mut host).active[&id].state, before);
    deliver(&mut host, Event::Drawn(id.clone(), retry));
    assert_ne!(service(&mut host).active[&id].state, before);
    deliver(&mut host, Event::Closed(id));
    assert!(service(&mut host).active.is_empty());
    assert!(host.find("follow").is_some());
}

#[test]
fn seeded_activity_refuses_foreign_or_retired_ids_and_oversized_states() {
    let (mut first, mut inbox) = session();
    let (mut other, _) = session();
    press(&mut first, "follow");
    let (id, rev) = shown(&mut inbox, "On time");
    deliver(&mut first, Event::Drawn(id.clone(), rev));
    let active = &service(&mut first).active[&id];
    let state = active
        .render
        .host
        .engine
        .slot_by_name(contract::snapshot::STATE_SLOT)
        .unwrap()
        .clone();
    let descriptor = Value::str(
        service(&mut first).entries["departure"].signatures["updateActivity"]
            .first()
            .unwrap(),
    );
    let args = [Value::str(&id), state, descriptor];
    assert!(service(&mut other)
        .request("updateActivity", &args)
        .is_err());
    let mut bad = args.clone();
    bad[1] = Value::record(vec![
        Value::str(&"x".repeat(4096)),
        Value::str("San Jose"),
        Value::Number(55.),
        Value::Number(0.),
        Value::str("Boarding"),
    ]);
    assert!(service(&mut first).request("updateActivity", &bad).is_err());
    bad[1] = Value::Unit;
    assert!(service(&mut first).request("updateActivity", &bad).is_err());
    assert_eq!(service(&mut first).active.len(), 1);
    press(&mut first, "end");
    deliver(&mut first, Event::Closed(id));
    assert!(service(&mut first)
        .request("updateActivity", &args)
        .is_err());
}

#[test]
fn seeded_activity_reserves_capacity_before_first_paint() {
    let dir = tempfile::tempdir().unwrap();
    timetable(dir.path());
    let (mut host, _inbox) = open(load(dir.path()).unwrap());
    let start = "startActivity";
    let args = [
        Value::str("departure"),
        Value::record(vec![
            Value::str("Palo Alto"),
            Value::str("San Jose"),
            Value::Number(55.),
            Value::Number(300_000.),
            Value::str("Boarding"),
        ]),
        Value::str(
            service(&mut host).entries["departure"].signatures[start]
                .first()
                .unwrap(),
        ),
    ];
    let mailbox = std::sync::Arc::new(crate::answer::Mailbox::default());
    let alert = [
        Value::str("service-alert"),
        Value::record(vec![
            Value::str("Delay"),
            Value::str("Northbound"),
            Value::Number(0.),
        ]),
        Value::str(
            service(&mut host).entries["service-alert"].signatures[start]
                .first()
                .unwrap(),
        ),
    ];
    for key in 1..=64 {
        let state = if key % 2 == 0 { &args } else { &alert };
        service(&mut host).call(start, state, Answer::to(key, mailbox.clone()));
    }
    assert_eq!(service(&mut host).pending.len(), 64);
    assert!(service(&mut host).request(start, &args).is_err());
    assert!(service(&mut host).request(start, &alert).is_err());
    let dismiss = service(&mut host).pending.keys().next().unwrap().clone();
    deliver(&mut host, Event::Closed(dismiss));
    assert!(service(&mut host).request(start, &args).is_ok());
}

#[test]
fn seeded_activity_static_text_needs_no_periodic_wake() {
    let root = tempfile::tempdir().unwrap();
    for file in ["app.contract", "app.json"] {
        std::fs::copy(fixture().join(file), root.path().join(file)).unwrap();
    }
    let source = std::fs::read_to_string(fixture().join("activities.contract")).unwrap();
    let text = source.replace(
        r#"time datetime=at format="countdown""#,
        r#"text "Followed""#,
    );
    std::fs::write(root.path().join("activities.contract"), text).unwrap();
    let (mut host, mut inbox) = open(load(root.path()).unwrap());
    press(&mut host, "follow");
    let (id, rev) = shown(&mut inbox, "Followed");
    deliver(&mut host, Event::Drawn(id.clone(), rev));
    assert!(service(&mut host).deadline().is_none());
    press(&mut host, "later");
    shown(&mut inbox, "Delayed by 10 minutes");
    let due = service(&mut host).deadline().unwrap();
    service(&mut host).advance(due + 1.).unwrap();
    assert_eq!(shown(&mut inbox, "On time").0, id);
    assert!(service(&mut host).deadline().is_none());
}

#[test]
fn seeded_activity_loader_rechecks_the_plans_and_policy_after_a_valid_checksum() {
    use sha2::{Digest, Sha256};

    let Local { plan, .. } = load(fixture()).unwrap();
    let app = api::activity::compile(fixture(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), api::Provider::Activities);
    let bytes = api::encode(&app, &plan).unwrap();
    assert!(api::decode(&bytes).is_err());
    let loaded = api::activity::decode(&bytes).unwrap();
    assert_eq!(loaded.placements[0].kind, "departure");
    assert_eq!(loaded.placements[0].plan.app_id, plan.app_id);

    let mut parts = bytes[32..].splitn(3, |b| *b == b'\n');
    let header = parts.next().unwrap();
    let section = parts.next().unwrap();
    let programs = parts.next().unwrap();
    let replace = |input: &[u8], from: &str, to: &str| {
        let text = std::str::from_utf8(input).unwrap();
        assert!(text.contains(from));
        text.replace(from, to).into_bytes()
    };
    let refuse = |header: &[u8], section: &[u8], plans: &[u8]| {
        let body = [header, b"\n", section, b"\n", plans].concat();
        let mut stamped = Sha256::digest(&body).to_vec();
        stamped.extend(body);
        let reason = api::activity::decode(&stamped)
            .err()
            .expect("invalid package accepted");
        assert!(
            reason.contains("Rebuild the Linux activity package"),
            "{reason}"
        );
    };
    refuse(
        &replace(header, "local-activities-v1", "plain-v2"),
        section,
        programs,
    );
    refuse(
        &replace(header, &plan.app_id, "org.other.board"),
        section,
        programs,
    );
    refuse(
        header,
        &replace(section, "\"push\":false", "\"push\":true"),
        programs,
    );
    refuse(
        header,
        &replace(section, "\"departure\"", "\"another\""),
        programs,
    );
    refuse(header, section, &programs[1..]);
    let mut other = app.clone();
    let Some(api::Payload::Activities(entry)) = &mut other.payload else {
        panic!()
    };
    entry[0].plan.app_id = "org.other.board".into();
    let wrong = api::encode(&other, &plan).unwrap();
    assert!(api::activity::decode(&wrong).is_err());
    let mut unbound = programs.to_vec();
    let start = b"startActivity";
    let index = unbound
        .windows(start.len())
        .position(|s| s == start)
        .unwrap();
    unbound[index..index + start.len()].copy_from_slice(b"otherActivity");
    refuse(header, section, &unbound);
}

#[test]
fn seeded_activity_enforces_the_compiler_payload_limit_at_runtime() {
    let entry = load(fixture()).unwrap().placements.remove(0);
    let digest = contract::snapshot::shape_digest(&entry.plan);
    let state = serde_json::json!({
        "station":"A/B","destination":"San Jose","train":55.0,"at":300000.0,"status":""
    });
    let bytes =
        contract::snapshot::payload_bytes(&entry.kind, &"0".repeat(64), &digest, &state).unwrap();
    let value = |length: usize| {
        Value::record(vec![
            Value::str("A/B"),
            Value::str("San Jose"),
            Value::Number(55.),
            Value::Number(300000.),
            Value::str(&"x".repeat(length)),
        ])
    };
    entry.encode(&value(4096 - bytes)).unwrap();
    assert!(entry.encode(&value(4097 - bytes)).is_err());
}

fn combined(root: &Path) -> (api::App, exact_plan::Plan) {
    for file in ["activities.contract", "app.json"] {
        std::fs::copy(fixture().join(file), root.join(file)).unwrap();
    }
    let source = std::fs::read_to_string(fixture().join("app.contract")).unwrap()
        .replace("component App:", "component App:\n  state n = 1\n  resource train = board(n) as shape number\n  action changeStation:\n    n = n + 1")
        .replace("train=101", "train=train")
        .replace("      text \"Mountain View\"", "      button \"Next\" press=changeStation testId=\"next\"\n      text \"Mountain View\"");
    std::fs::write(root.join("app.contract"), source).unwrap();
    let plan = compile_plan(root).unwrap();
    assert!(api::activity::compile(root, &plan, false).is_err());
    assert!(api::live::describe(root, &plan, false, "schedule").is_err());
    let app = api::activity::compile_for(root, &plan, false, Some("schedule")).unwrap();
    assert_eq!(app.provider(&plan), api::Provider::ActivityQueries);
    (app, plan)
}

#[test]
fn seeded_activity_queries_bind_the_release_before_opening_the_worker() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    combined(root);
    let source = root.join("app.contract");
    let body = std::fs::read_to_string(&source).unwrap().replace(
        "component App:",
        "type Delivery = { version: string, buildNumber: string }\ncomponent App:\n  resource installed = exactDelivery() as shape Delivery",
    );
    std::fs::write(source, body).unwrap();
    let plan = compile_plan(root).unwrap();
    assert!(api::activity::compile_for(root, &plan, false, Some("schedule")).is_err());
    let release = api::delivery::Release {
        version: "3.1",
        build_number: Some("009"),
    };
    let mut app =
        api::activity::product(root, &plan, false, Some("schedule"), Some(release)).unwrap();
    let file = root.join(api::live::FILE);
    std::fs::write(&file, b"schedule").unwrap();
    api::live::seal(&mut app, &plan, &file).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let local = api::activity::decode_queries(&bytes, &file).unwrap();
    let facts = local.installed.unwrap().facts();
    assert_eq!(
        (facts.version.as_str(), facts.build_number.as_str()),
        ("3.1", "009")
    );
    assert!(!facts.staged);
}

#[test]
fn seeded_activity_queries_bind_the_worker_and_the_whole_placement() {
    use sha2::{Digest, Sha256};
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(api::live::FILE);
    let (mut app, plan) = combined(folder.path());
    assert!(api::encode(&app, &plan).is_err());
    std::fs::write(&file, b"schedule").unwrap();
    api::live::seal(&mut app, &plan, &file).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let local = api::activity::decode_queries(&bytes, &file).unwrap();
    assert!(local.installed.is_none());
    assert!(api::activity::decode(&bytes).is_err());
    assert!(api::live::decode(&bytes, &file, api::Provider::TimedQueries).is_err());
    let body = &bytes[32..];
    for word in ["Train departure", "board", "schedule"] {
        let mut changed = body.to_vec();
        let at = body
            .windows(word.len())
            .rposition(|v| v == word.as_bytes())
            .unwrap();
        changed[at] ^= 0x20;
        let mut stamped = Sha256::digest(&changed).to_vec();
        stamped.extend(changed);
        let err = api::activity::decode_queries(&stamped, &file)
            .err()
            .unwrap();
        assert!(
            err.contains("worker and plan do not match"),
            "{word}: {err}"
        );
    }
    std::fs::write(&file, b"replacement").unwrap();
    assert!(api::activity::decode_queries(&bytes, &file).is_err());
    let plain = load(fixture()).unwrap();
    let mut mixed = app;
    api::live::seal(&mut mixed, &plain.plan, &file).unwrap();
    let bytes = api::encode(&mixed, &plain.plan).unwrap();
    assert!(api::activity::decode_queries(&bytes, &file).is_err());
}

#[test]
fn seeded_activity_queries_finish_independently_of_a_pending_draw() {
    struct Schedule(std::sync::mpsc::Sender<Answer>);
    impl crate::Calls for Schedule {
        fn call(&mut self, name: &str, _: &[Value], answer: Answer) {
            assert_eq!(name, "board");
            self.0.send(answer).unwrap();
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join(api::live::FILE);
    let (mut app, plan) = combined(folder.path());
    std::fs::write(&file, b"schedule").unwrap();
    api::live::seal(&mut app, &plan, &file).unwrap();
    let local = api::activity::decode_queries(&api::encode(&app, &plan).unwrap(), &file).unwrap();
    let (send, calls) = std::sync::mpsc::channel();
    let (mut host, mut inbox) = open_with(local, Schedule(send));
    calls.try_recv().unwrap().give(Ok(Value::Number(131.)));
    host.settle().unwrap();
    host.frame().unwrap();
    press(&mut host, "follow");
    let (id, rev) = shown(&mut inbox, "Train 131");
    press(&mut host, "next");
    assert_eq!(host.unanswered(), 2);
    calls
        .try_recv()
        .unwrap()
        .give(Err("schedule unavailable".into()));
    host.settle().unwrap();
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(id.clone(), rev));
    assert_eq!(host.unanswered(), 0);
    assert!(host.find("active").is_some());
    press(&mut host, "next");
    let pending = calls.try_recv().unwrap();
    deliver(&mut host, Event::Closed(id.clone()));
    assert!(matches!(inbox.try_recv(), Ok(Output::Close(closed)) if id == closed));
    assert_eq!(host.unanswered(), 1);
    pending.give(Ok(Value::Number(129.)));
    host.settle().unwrap();
    host.frame().unwrap();
    press(&mut host, "follow");
    shown(&mut inbox, "Train 129");
    assert!(matches!(
        calls.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
}

fn timetable(root: &Path) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/caltrain");
    std::fs::copy(
        sample.join("activities.contract"),
        root.join("activities.contract"),
    )
    .unwrap();
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(sample.join("app.json")).unwrap()).unwrap();
    let mut kinds = manifest["live_activities"].take();
    assert_eq!(kinds[1]["push"], true);
    kinds[1].as_object_mut().unwrap().remove("push");
    let app = serde_json::json!({"app": manifest["app"], "data": manifest["data"], "live_activities": kinds});
    std::fs::write(root.join("app.json"), app.to_string()).unwrap();
    let source = std::fs::read_to_string(fixture().join("app.contract")).unwrap()
        .replace("Departure, Trip", "DepartureActivity, DepartureState, ServiceAlertActivity, ServiceAlertState")
        .replace("Trip(", "DepartureState(")
        .replace("destination=", "headsign=")
        .replace("first(facts.activities)", r#"first(facts.activities.filter(a => a.kind == "departure"))"#)
        .replace("  state delay", r#"  mutation alert as shape Handle
  derive notice = first(facts.activities.filter(a => a.kind == "service-alert"))
  derive alertId = match notice { case some(a) => a.id, case none => "" }
  action warn:
    send alert = startActivity("service-alert", ServiceAlertState(title="Delay", message="Trains delayed.", updatedAt=clock.epochAtZero + 1000))
  action clear:
    send alert = endActivity(alertId, ServiceAlertState(title="Clear", message="On time.", updatedAt=clock.epochAtZero), "immediate")
  state delay"#)
        .replace("      if facts.linked:", r#"      if alertId == "":
        button "Alert" press=warn testId="warn"
      else:
        button "Clear" press=clear testId="clear"
      if facts.linked:"#);
    std::fs::write(root.join("app.contract"), source).unwrap();
}

#[test]
fn seeded_activity_kinds_commit_and_retire_independently() {
    let dir = tempfile::tempdir().unwrap();
    timetable(dir.path());
    let (mut host, mut inbox) = open(load(dir.path()).unwrap());
    press(&mut host, "follow");
    let (train, first) = shown(&mut inbox, "Train 101");
    press(&mut host, "warn");
    let (alert, second) = shown(&mut inbox, "Trains delayed.");
    assert_ne!(train, alert);
    deliver(&mut host, Event::Drawn(train.clone(), second));
    assert_eq!(host.unanswered(), 2);
    deliver(&mut host, Event::Drawn(alert.clone(), second));
    assert!(host.find("clear").is_some());
    assert!(host.find("active").is_none());
    deliver(&mut host, Event::Drawn(train.clone(), first));
    assert!(host.find("active").is_some());
    let svc = service(&mut host);
    let end = "endActivity";
    let trip = &svc.active[&train];
    let state = trip
        .render
        .host
        .engine
        .slot_by_name(contract::snapshot::STATE_SLOT)
        .unwrap()
        .clone();
    let descriptor = Value::str(trip.entry.signatures[end].first().unwrap());
    let mut args = [
        Value::str(&alert),
        state,
        Value::str("immediate"),
        descriptor,
    ];
    assert!(svc.request(end, &args).is_err());
    args[1] = svc.active[&alert]
        .render
        .host
        .engine
        .slot_by_name(contract::snapshot::STATE_SLOT)
        .unwrap()
        .clone();
    assert!(
        svc.request(end, &args).is_err(),
        "the descriptor belongs to the train"
    );
    assert_eq!(svc.active.len(), 2);
    press(&mut host, "later");
    let (delayed, rev) = shown(&mut inbox, "Delayed by 10 minutes");
    assert_eq!(train, delayed);
    press(&mut host, "clear");
    assert!(matches!(inbox.try_recv(), Ok(Output::Close(id)) if id == alert));
    deliver(&mut host, Event::Closed(alert.clone()));
    deliver(&mut host, Event::Drawn(alert, second));
    assert!(host.find("warn").is_some());
    assert_eq!(host.unanswered(), 1);
    deliver(&mut host, Event::Drawn(train.clone(), rev));
    assert_eq!(host.unanswered(), 0);
    assert!(service(&mut host).active[&train].state.contains("Delayed"));
}

#[test]
fn seeded_activity_kinds_reject_swapped_snapshots_and_partial_support() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    timetable(root);
    let plan = compile_plan(root).unwrap();
    let app = api::activity::compile(root, &plan, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let mut parts = bytes[32..].splitn(3, |b| *b == b'\n');
    let header = parts.next().unwrap();
    let line = parts.next().unwrap();
    let body = parts.next().unwrap();
    let mut entries: Vec<serde_json::Value> = serde_json::from_slice(line).unwrap();
    assert_eq!(entries.len(), 2);
    let refuse = |entries: &[serde_json::Value], body: &[u8]| {
        let line = serde_json::to_vec(entries).unwrap();
        let package = [header, b"\n", &line, b"\n", body].concat();
        let mut stamped = Sha256::digest(&package).to_vec();
        stamped.extend(package);
        assert!(api::activity::decode(&stamped).is_err());
    };
    let (train, rest) = body.split_at(entries[0]["bytes"].as_u64().unwrap() as usize);
    let (alert, owner) = rest.split_at(entries[1]["bytes"].as_u64().unwrap() as usize);
    let swapped = [alert, train, owner].concat();
    entries.swap(0, 1);
    refuse(&entries, &swapped);
    entries.swap(0, 1);
    entries[0]["bytes"] = alert.len().into();
    entries[1]["bytes"] = train.len().into();
    refuse(&entries, &swapped);
    entries[0]["bytes"] = train.len().into();
    entries[1]["bytes"] = alert.len().into();
    entries[1]["push"] = true.into();
    refuse(&entries, body);
    entries[1] = entries[0].clone();
    refuse(&entries, &[train, train, owner].concat());
    let file = root.join("app.contract");
    let source = std::fs::read_to_string(&file).unwrap();
    for bad in [
        source.replace(
            r#"startActivity("service-alert""#,
            r#"startActivity("departure""#,
        ),
        source.replace(
            r#"title="Delay""#,
            r#"title=(delay > 0 ? "Delay" : "Notice")"#,
        ),
        source.replace(
            r#"startActivity("service-alert""#,
            r#"startActivity((delay > 0 ? "foreign" : "service-alert")"#,
        ),
    ] {
        std::fs::write(&file, bad).unwrap();
        let plan = compile_plan(root).unwrap();
        assert!(api::activity::compile(root, &plan, false).is_err());
    }
}

#[test]
fn seeded_activity_kinds_follow_the_id_when_shapes_match() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    timetable(root);
    let json = root.join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&json).unwrap()).unwrap();
    let mut other = manifest["live_activities"][0].clone();
    other["kind"] = "express".into();
    other["title"] = "Express".into();
    manifest["live_activities"]
        .as_array_mut()
        .unwrap()
        .push(other);
    std::fs::write(json, manifest.to_string()).unwrap();
    let file = root.join("app.contract");
    let source = std::fs::read_to_string(&file)
        .unwrap()
        .replace(
            "  action warn:",
            r#"  action express:
    send alert = startActivity("express", departure)
  action warn:"#,
        )
        .replace(
            "      if facts.linked:",
            r#"      button "Express" press=express testId="express"
      if facts.linked:"#,
        );
    std::fs::write(file, source).unwrap();
    let (mut host, mut inbox) = open(load(root).unwrap());
    press(&mut host, "follow");
    let (train, rev) = shown(&mut inbox, "On time");
    deliver(&mut host, Event::Drawn(train.clone(), rev));
    press(&mut host, "express");
    let Output::Show(express, rev, title, _) = inbox.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(title, "Express");
    deliver(&mut host, Event::Drawn(express.clone(), rev));
    let svc = service(&mut host);
    let state = svc.active[&train]
        .render
        .host
        .engine
        .slot_by_name(contract::snapshot::STATE_SLOT)
        .unwrap()
        .clone();
    let update = "updateActivity";
    let descriptor = svc.entries["departure"].signatures[update].first().unwrap();
    let args = [Value::str(&express), state, Value::str(descriptor)];
    let (id, next) = svc.request(update, &args).unwrap();
    assert_eq!(id, express);
    assert_eq!(next.unwrap().entry.kind, "express");
    assert_eq!(svc.active[&train].entry.kind, "departure");
}

#[test]
fn seeded_activity_kinds_explain_the_remaining_timetable_services() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/caltrain");
    let plan = compile_plan(&root).unwrap();
    let error = api::activity::compile_for(&root, &plan, false, Some("caltrain-logic"))
        .err()
        .expect("the desktop presenter cannot deliver push updates");
    for missing in [
        "service-alert",
        "push",
        "delivery commands",
        "drawing surfaces",
        "embedded document",
    ] {
        assert!(error.contains(missing), "missing {missing} in {error}");
    }
}

#[test]
fn seeded_activity_drawing_requires_every_service_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    combined(root);
    let file = root.join("app.contract");
    let source = std::fs::read_to_string(&file)
        .unwrap()
        .replace("  view:", "  action restart:\n    reload()\n  view:")
        .replace(
            "      text \"Mountain View\"",
            "      button \"Reload\" press=restart\n      canvas surface=chart(train) width=120 height=40",
        );
    let compile = |body: &str| {
        std::fs::write(&file, body).unwrap();
        compile_plan(root).unwrap()
    };
    let plan = compile(&source);
    assert!(!plan.surfaces.is_empty());
    let chart = ("chart".to_owned(), 1);
    let roster = [chart.clone()];
    assert!(api::activity::compile_for(root, &plan, false, Some("schedule")).is_err());
    assert!(api::live::drawing_services(&plan, &roster).is_err());
    let prepare = |p: &exact_plan::Plan, drawers: &[(String, usize)]| {
        api::activity::drawing(root, p, drawers, false)
    };
    let entries = prepare(&plan, &roster).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, "departure");
    assert!(api::activity::drawing(root, &plan, &roster, true).is_err());
    for bad in [
        vec![],
        vec![("chart".into(), 2)],
        vec![chart.clone(), chart.clone()],
        vec![chart, ("extra".into(), 1)],
    ] {
        assert!(prepare(&plan, &bad).is_err());
    }
    let page = source
        .replace("  action restart:", "  action receive(payload):\n    n = 2\n  action restart:")
        .replace("      canvas", r#"      iframe id="preview" src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive
      canvas"#);
    let bundled = |plan: &exact_plan::Plan| api::activity::drawing(root, plan, &roster, true);
    let with_page = compile(&page);
    assert!(prepare(&with_page, &roster).is_err());
    bundled(&with_page).unwrap();
    bundled(&compile(&page.replace("reload()", r#"setScheme("dark")"#))).unwrap();
    for change in [
        r#"setScheme("dark", "light")"#,
        "deliveryActivate()",
        "reload(\"preview\")",
        "send reply = unsupported(1)",
    ] {
        let blocked = compile(&page.replace("reload()", change));
        assert!(bundled(&blocked).is_err());
    }
    let malformed = compile(&source.replace("token: string?", "token: number"));
    assert!(prepare(&malformed, &roster).is_err());
    let plan = compile(&source);
    let manifest = root.join("app.json");
    let contents = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        contents.replace("\"title\":", "\"push\": true, \"title\":"),
    )
    .unwrap();
    assert!(prepare(&plan, &roster).unwrap_err().contains("push"));
}

#[test]
fn seeded_activity_pending_draw_cannot_complete_a_replacement_session() {
    let (mut prior, mut old_display) = session();
    press(&mut prior, "follow");
    let (old, revision) = shown(&mut old_display, "On time");
    assert_eq!(prior.unanswered(), 1);
    drop(prior);
    assert!(matches!(
        old_display.try_recv(),
        Err(futures_channel::mpsc::TryRecvError::Closed)
    ));

    let (mut host, mut inbox) = session();
    press(&mut host, "follow");
    let (id, next) = shown(&mut inbox, "On time");
    assert_eq!(next, revision);
    let deadline = next_deadline(Some(service(&mut host)), None).unwrap();
    for due in [deadline - 1., deadline + 1.] {
        assert_eq!(
            next_deadline(Some(service(&mut host)), Some(due)),
            Some(due.min(deadline))
        );
    }
    deliver(&mut host, Event::Drawn(old.clone(), revision));
    deliver(&mut host, Event::Closed(old));
    assert_eq!(host.unanswered(), 1);
    assert!(host.find("active").is_none());
    deliver(&mut host, Event::Drawn(id.clone(), next));
    deliver(&mut host, Event::Drawn(id, next));
    assert_eq!(host.unanswered(), 0);
    assert_eq!(host.text("receipt").as_deref(), Some("Tracking confirmed"));
}

#[cfg(feature = "drawing-activities")]
#[test]
fn seeded_activity_installed_drawing_binds_roles_and_worker() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    combined(root);
    let file = root.join("app.contract");
    let source = std::fs::read_to_string(&file)
        .unwrap()
        .replace("  view:", "  action restart:\n    reload()\n  view:")
        .replace(
            "      text \"Mountain View\"",
            "      button \"Reload\" aria-keyshortcuts=\"Escape\" press=restart\n      canvas surface=chart(train) width=120 height=40\n      canvas surface=cards(train) width=120 height=40",
        );
    let compile = |src: &str| {
        std::fs::write(&file, src).unwrap();
        compile_plan(root).unwrap()
    };
    let plan = compile(&source);
    assert_eq!(plan.surfaces.len(), 2);
    assert!(api::activity::compile_for(root, &plan, false, Some("schedule")).is_err());
    let chart = ("chart".to_owned(), 1);
    let cards = ("cards".to_owned(), 1);
    let linked = api::activity::Drawing {
        drawers: vec![chart.clone()],
        projector: Some(cards.clone()),
        artwork: None,
    };
    let worker = root.join(api::live::FILE);
    std::fs::write(&worker, b"app worker").unwrap();
    let mut app = linked.product(root, &plan, "schedule", None).unwrap();
    assert_eq!(app.provider(&plan), api::Provider::DrawingActivities);
    assert!(api::encode(&app, &plan).is_err());
    let seal = |app: &mut api::App, p: &exact_plan::Plan| {
        api::live::seal(app, p, &worker).unwrap();
        api::encode(app, p).unwrap()
    };
    let checksum = |bytes: &[u8]| -> [u8; 32] { bytes[..32].try_into().unwrap() };
    let bytes = seal(&mut app, &plan);
    let pin = checksum(&bytes);
    let local = linked.decode(&bytes, &pin, &worker).unwrap();
    let mut changed = linked.clone();
    changed.artwork = changed.projector.take();
    assert!(changed.decode(&bytes, &pin, &worker).is_err());
    assert_eq!(local.placements[0].kind, "departure");
    assert!(api::activity::decode_queries(&bytes, &worker).is_err());
    #[cfg(feature = "page-activities")]
    assert!(linked.decode_page(&bytes, &pin, &worker).is_err());
    let swapped = api::activity::Drawing {
        drawers: vec![cards],
        projector: Some(chart),
        artwork: None,
    };
    assert!(swapped.decode(&bytes, &pin, &worker).is_err());
    let mut next = app.clone();
    next.name.push_str(" 2");
    let renamed = seal(&mut next, &plan);
    assert!(linked.decode(&renamed, &pin, &worker).is_err());
    assert!(linked
        .decode(&renamed, &checksum(&renamed), &worker)
        .is_ok());
    // Even a new pin and a fresh receipt cannot authorize a different command.
    let blocked = compile(&source.replace("reload()", "deliveryActivate()"));
    assert!(linked.product(root, &blocked, "schedule", None).is_err());
    let changed = seal(&mut app, &blocked);
    assert!(linked
        .decode(&changed, &checksum(&changed), &worker)
        .is_err());
    std::fs::write(&worker, b"changed worker").unwrap();
    assert!(linked.decode(&bytes, &pin, &worker).is_err());
}

#[test]
fn seeded_activity_reload_pins_the_original_worker_across_an_upgrade() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(api::live::FILE);
    std::fs::write(&path, b"first").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(pin(&path).is_err());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (_file, original) = pin(&path).unwrap();
    let next = dir.path().join("replacement");
    std::fs::write(&next, b"second").unwrap();
    std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(next, &path).unwrap();
    let (_replacement, installed) = pin(&path).unwrap();
    assert_eq!(std::fs::read(original).unwrap(), b"first");
    assert_eq!(std::fs::read(installed).unwrap(), b"second");
}

#[cfg(feature = "page-activities")]
#[test]
fn seeded_activity_installed_page_retains_the_sealed_release() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    combined(root);
    let file = root.join("app.contract");
    let source = std::fs::read_to_string(&file)
        .unwrap()
        .replace("  view:", "  action receive(payload):\n    n = 2\n  view:")
        .replace(
            "      text \"Mountain View\"",
            r#"      iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive
      canvas surface=chart(train) width=120 height=40"#,
        );
    std::fs::write(&file, &source).unwrap();
    let plan = compile_plan(root).unwrap();
    let linked = api::activity::Drawing {
        drawers: vec![("chart".to_owned(), 1)],
        projector: None,
        artwork: None,
    };
    let worker = root.join(api::live::FILE);
    std::fs::write(&worker, b"app worker").unwrap();
    let deck = root.join("deck");
    std::fs::create_dir(&deck).unwrap();
    let paths = ["deck/index.html", "deck/app.mjs"];
    std::fs::write(root.join(paths[0]), "<p>Train</p>").unwrap();
    std::fs::write(root.join(paths[1]), "export default 1").unwrap();
    let build = |names: &[&str]| {
        let mut app = linked.product_with_page(root, &plan, "schedule", None, names)?;
        api::live::seal(&mut app, &plan, &worker)?;
        api::encode(&app, &plan)
    };
    let checksum = |bytes: &[u8]| -> [u8; 32] { bytes[..32].try_into().unwrap() };
    assert!(linked.product(root, &plan, "schedule", None).is_err());
    assert!(build(&paths[1..]).is_err());
    let bytes = build(&paths).unwrap();
    assert_eq!(build(&[paths[1], paths[0]]).unwrap(), bytes);
    let pin = checksum(&bytes);
    assert!(linked.decode(&bytes, &pin, &worker).is_err());
    assert!(api::activity::decode_queries(&bytes, &worker).is_err());

    std::fs::write(root.join(paths[1]), "export default 2").unwrap();
    let next = build(&paths).unwrap();
    assert!(linked.decode_page(&next, &pin, &worker).is_err());
    // Replacing just the page and recomputing the outer pin leaves a stale worker receipt.
    use sha2::{Digest, Sha256};
    let mut mixed = bytes.clone();
    let target = b"export default 1";
    let pos = mixed
        .windows(target.len())
        .position(|s| s == target)
        .unwrap();
    mixed[pos + target.len() - 1] = b'2';
    let digest = Sha256::digest(&mixed[32..]);
    mixed[..32].copy_from_slice(&digest);
    assert!(linked
        .decode_page(&mixed, &checksum(&mixed), &worker)
        .err()
        .unwrap()
        .contains("worker and plan do not match"));

    // A fully resealed owner still has to agree with the embedded page.
    let mut app = linked
        .product_with_page(root, &plan, "schedule", None, &paths)
        .unwrap();
    for changed in [
        source.replace("/deck/index.html", "/deck/other.html"),
        source.replace("allow-scripts ", ""),
        source.replace("n = 2", "deliveryActivate()"),
    ] {
        std::fs::write(&file, changed).unwrap();
        let owner = compile_plan(root).unwrap();
        api::live::seal(&mut app, &owner, &worker).unwrap();
        let denied = api::encode(&app, &owner).unwrap();
        assert!(linked
            .decode_page(&denied, &checksum(&denied), &worker)
            .is_err());
    }

    std::fs::remove_dir_all(deck).unwrap();
    for (release, expected) in [(&bytes, "export default 1"), (&next, "export default 2")] {
        let local = linked
            .decode_page(release, &checksum(release), &worker)
            .unwrap();
        assert_eq!(local.placements[0].kind, "departure");
        let (sites, page) = local.page.unwrap();
        assert_eq!(sites.len(), 1);
        assert_eq!(page.entry, "/deck/index.html");
        assert_eq!(
            page.get("/deck/app.mjs"),
            Some((expected.as_bytes(), "text/javascript"))
        );
        assert_eq!(page.get("/deck/other.mjs"), None);
    }
}

#[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
#[test]
fn seeded_activity_bulletin_commits_only_drawn_state_and_fences_late_replies() {
    use serde_json::json;
    let mut local = load(fixture()).unwrap();
    local.placements[0].publisher = Some("https://example.org/service".into());
    let (mut host, mut inbox) = open(local);
    let (input, _actions) = std::sync::mpsc::channel();
    service(&mut host).subscribe(input);
    let (requests, rx) = std::sync::mpsc::channel();
    service(&mut host)
        .feeds
        .get_mut("departure")
        .unwrap()
        .worker = Some(requests);
    let poll = |host: &mut Board| {
        let service = service(host);
        let due = service.feeds["departure"].due;
        service.advance(due).unwrap();
        rx.try_recv().expect("one request for the active topic")
    };
    let reply = |host: &mut Board, data: serde_json::Value| {
        deliver(
            host,
            Event::Bulletin(remote::Reply {
                kind: "departure".into(),
                result: remote::parse(data.to_string().as_bytes()).map(Some),
            }),
        );
    };
    let state = json!({"station":"Palo Alto","destination":"San Jose","train":55,"at":1000,"status":"Boarding"});
    let update = |n| json!({"generation":2,"revision":n,"state":state});
    let end = |n| json!({"generation":2,"revision":n,"end":true});
    press(&mut host, "follow");
    let (id, first) = shown(&mut inbox, "On time");
    service(&mut host).advance(0.).unwrap();
    assert!(rx.try_recv().is_err());
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(poll(&mut host), None);
    reply(&mut host, json!({"generation":1,"revision":5,"end":true}));
    assert!(inbox.try_recv().is_err());
    assert_eq!(poll(&mut host), Some((1, 5)));
    let mut malformed = update(1);
    malformed["state"]["train"] = "55".into();
    reply(&mut host, malformed);
    assert!(service(&mut host).feeds["departure"].stale);
    assert!(inbox.try_recv().is_err());
    assert_eq!(poll(&mut host), Some((1, 5)));
    reply(&mut host, update(1));
    assert!(!service(&mut host).feeds["departure"].stale);
    let (_, missed) = shown(&mut inbox, "Boarding");
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert!(service(&mut host).active[&id].state.contains("On time"));
    let timeout = service(&mut host).pending[&id].limit;
    service(&mut host).advance(timeout).unwrap();
    assert_eq!(shown(&mut inbox, "On time").1, 0);
    deliver(&mut host, Event::Drawn(id.clone(), missed));
    assert_eq!(rx.try_recv().unwrap(), Some((1, 5)));
    reply(&mut host, update(1));
    let (_, next) = shown(&mut inbox, "Boarding");
    deliver(&mut host, Event::Drawn(id.clone(), next));
    assert!(service(&mut host).active[&id].state.contains("Boarding"));
    for old in [update(1), json!({"generation":1,"revision":99,"end":true})] {
        assert_eq!(poll(&mut host), Some((2, 1)));
        reply(&mut host, old);
        assert!(inbox.try_recv().is_err());
    }
    poll(&mut host);
    press(&mut host, "later");
    let (_, later) = shown(&mut inbox, "Delayed");
    reply(&mut host, update(2));
    assert!(inbox.try_recv().is_err());
    deliver(&mut host, Event::Drawn(id.clone(), later));
    assert_eq!(poll(&mut host), Some((2, 1)));
    reply(&mut host, end(3));
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==id));
    assert!(host.find("active").is_some());
    deliver(&mut host, Event::Closed(id));
    press(&mut host, "follow");
    let (id, first) = shown(&mut inbox, "On time");
    deliver(&mut host, Event::Drawn(id.clone(), first));
    assert_eq!(poll(&mut host), None);
    press(&mut host, "end");
    assert!(matches!(inbox.try_recv(),Ok(Output::Close(k)) if k==id));
    deliver(&mut host, Event::Closed(id));
    press(&mut host, "follow");
    let (id, first) = shown(&mut inbox, "On time");
    deliver(&mut host, Event::Drawn(id, first));
    reply(&mut host, update(8));
    assert!(inbox.try_recv().is_err());
    assert_eq!(poll(&mut host), None);
    reply(&mut host, update(9));
    let (a, revision) = shown(&mut inbox, "Boarding");
    deliver(&mut host, Event::Drawn(a.clone(), revision));

    // A second window joins the topic without inheriting the first cursor.
    let service = service(&mut host);
    let entry = &service.entries["departure"];
    let args = [
        Value::str("departure"),
        entry.replacement(&state).unwrap(),
        Value::str(entry.signatures["startActivity"].first().unwrap()),
    ];
    let (b, start) = service.request("startActivity", &args).unwrap();
    service.stage(b.clone(), start, None);
    let (_, revision) = shown(&mut inbox, "Boarding");
    deliver(&mut host, Event::Drawn(b.clone(), revision));
    assert_eq!(poll(&mut host), None);
    assert!(rx.try_recv().is_err());
    reply(&mut host, update(10));
    let mut both = vec![a, b];
    for _ in 0..2 {
        let (id, revision) = shown(&mut inbox, "Boarding");
        both.retain(|x| *x != id);
        deliver(&mut host, Event::Drawn(id, revision));
    }
    assert!(both.is_empty());
    assert_eq!(poll(&mut host), Some((2, 10)));
}

#[cfg(all(feature = "drawing-activities", feature = "signed-network"))]
#[test]
fn seeded_activity_bulletin_needs_one_complete_operation() {
    use serde_json::json;
    for document in [
        json!({}),
        json!({"generation":1,"revision":1}),
        json!({"generation":1,"revision":1,"end":false}),
        json!({"generation":1,"revision":1,"end":true,"state":{}}),
        json!({"generation":1,"revision":1,"state":null}),
        json!({"generation":1,"revision":0,"end":true}),
        json!({"generation":0,"revision":1,"end":true}),
        json!({"generation":1,"revision":1,"end":true,"action":"open"}),
    ] {
        assert!(
            remote::parse(document.to_string().as_bytes()).is_err(),
            "{document}"
        );
    }
}
