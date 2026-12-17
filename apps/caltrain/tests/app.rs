//! The v1 app end to end: `app.contract` → plan → bake → `CoreEngine`.
//! Authored behavior checked without a platform host.

use exact_core_engine::CoreEngine;
use exact_data_seam::{DataError, DataSource};
use exact_engine_api::{Answered, Engine, Event, Question, Reply, Verdict};
use exact_plan::{Plan, Value};

fn find_node(engine: &mut CoreEngine, test_id: &str) -> Option<u32> {
    match engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(node)) => node,
        other => panic!("Find({test_id}) failed: {other:?}"),
    }
}

fn node_of(engine: &mut CoreEngine, test_id: &str) -> u32 {
    find_node(engine, test_id).unwrap_or_else(|| panic!("expected node with testId={test_id}"))
}

fn text_of(engine: &mut CoreEngine, test_id: &str) -> Option<String> {
    let node = find_node(engine, test_id)?;
    match engine.sync(Question::Text { node }) {
        Ok(Answered::Texts(mut texts)) => texts.pop(),
        other => panic!("Text({test_id}) failed: {other:?}"),
    }
}

fn all_texts(engine: &mut CoreEngine, test_id: &str) -> Vec<String> {
    let Some(node) = find_node(engine, test_id) else {
        return Vec::new();
    };
    match engine.sync(Question::Text { node }) {
        Ok(Answered::Texts(texts)) => texts,
        other => panic!("Text({test_id}) failed: {other:?}"),
    }
}

fn press_raw(engine: &mut CoreEngine, test_id: &str) {
    let node = node_of(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    caltrain::present(engine);
}

fn take_activity_call(
    engine: &mut CoreEngine,
) -> exact_engine_api::Call<exact_core_engine::Capability> {
    use exact_engine_api::Calls;
    engine.take_calls().remove(0)
}

fn reply_activity_id(
    engine: &mut CoreEngine,
    call: &exact_engine_api::Call<exact_core_engine::Capability>,
    id: &str,
) {
    assert_eq!(
        engine.deliver(
            &call.capability,
            Reply::Called(Ok(Value::record(vec![Value::str(id)]).to_bytes())),
        ),
        Verdict::Accepted
    );
    caltrain::present(engine);
}

fn press<D: DataSource>(engine: &mut CoreEngine, data: &mut D, test_id: &str) {
    let node = node_of(engine, test_id);
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    caltrain::drain_calls(engine, data);
    caltrain::present(engine);
}

fn set_text<D: DataSource>(engine: &mut CoreEngine, data: &mut D, test_id: &str, text: &str) {
    let node = node_of(engine, test_id);
    assert_eq!(
        engine.post(Event::Text {
            node,
            text: text.into(),
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    caltrain::drain_calls(engine, data);
    caltrain::present(engine);
}

fn advance<D: DataSource>(engine: &mut CoreEngine, data: &mut D, by_ms: f64) {
    assert_eq!(
        engine.post(Event::Clock { by_ms: Some(by_ms) }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    caltrain::drain_calls(engine, data);
    caltrain::present(engine);
}

fn ids_with_prefix(engine: &CoreEngine, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    engine.test_identifiers(None, |_, _, tid| {
        if tid.starts_with(prefix) && tid != "station-name" && tid != "station-search" {
            out.push(tid.to_string());
        }
    });
    out
}

#[test]
fn the_app_compiles_deterministically_and_bakes_its_first_frame() {
    let a = caltrain::compile().unwrap();
    let b = caltrain::compile().unwrap();
    assert_eq!(a.encode(), b.encode(), "compiling twice is byte-identical");
    assert_eq!(a.slots.len(), 22);
    assert_eq!(a.resources.len(), 11);
    assert_eq!(a.actions.len(), 26);
    assert_eq!(a.timers.len(), 3);
    assert!(
        a.resources.iter().all(|r| r.initial.len == 0),
        "unbaked: no compiled data yet"
    );

    let baked = caltrain::build().unwrap();
    assert!(
        baked.resources.iter().all(|r| r.initial.len > 0),
        "baked: every resource has its boot value"
    );
    let bytes = baked.encode();
    let decoded = Plan::decode(&bytes).unwrap();
    assert_eq!(decoded, baked);
    assert_eq!(
        caltrain::build().unwrap().encode(),
        bytes,
        "baking twice is byte-identical"
    );
}

#[test]
fn the_first_frame_needs_no_data_source() {
    /// A source that refuses everything: the baked plan must not ask.
    struct Refusing;
    impl DataSource for Refusing {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::Unavailable(format!("boot asked for {source}")))
        }
    }
    let baked = caltrain::build().unwrap();
    let mut engine = CoreEngine::new(baked, 1, caltrain::host_inputs()).unwrap();
    engine.open("/").unwrap();
    let mut refusing = Refusing;
    let asked = caltrain::drain_calls(&mut engine, &mut refusing);
    assert_eq!(asked, 0, "baked boot must ask no data source");
    caltrain::present(&mut engine);
    assert_eq!(
        text_of(&mut engine, "station-name").as_deref(),
        Some("Mountain View")
    );
    assert!(engine.project_tables().unwrap().unwrap().items.len() > 20);
}

#[test]
fn screen_urls_boot_the_picker_and_the_deck() {
    let plan = caltrain::build().unwrap();
    for (url, target) in [
        ("/stations", "stations-screen"),
        ("/web-deck", "deck-screen"),
    ] {
        let mut engine = caltrain::boot_at(plan.clone(), url).unwrap();
        assert_eq!(engine.url(), url);
        assert!(find_node(&mut engine, target).is_some());
    }
}

#[test]
fn station_markers_center_on_the_drawn_line() {
    let mut engine = caltrain::boot(caltrain::build().unwrap()).unwrap();
    let tables = engine.project_tables().unwrap().unwrap();
    let item = |id| tables.items.iter().find(|i| i.node.node == id).unwrap();
    let map = item(node_of(&mut engine, "line-map"));
    assert!(map.node.width > 0.);
    for station in ["map-sf", "map-mv"] {
        let row = item(node_of(&mut engine, station));
        let marker = item(row.children[1]).node;
        let center = row.node.x + marker.x + marker.width / 2.;
        assert_eq!(center, map.node.width / 2., "{station}");
    }
}

#[test]
fn the_home_screen_shows_both_boards_with_live_countdowns() {
    let mut data = caltrain_data::Caltrain;
    let mut engine = caltrain::boot(caltrain::build().unwrap()).unwrap();
    assert_eq!(
        text_of(&mut engine, "station-name").as_deref(),
        Some("Mountain View")
    );
    let north = ids_with_prefix(&engine, "dep-mv-north");
    let south = ids_with_prefix(&engine, "dep-mv-south");
    assert!(
        north.len() > 3 && south.len() > 3,
        "upcoming trains in both directions: {} / {}",
        north.len(),
        south.len()
    );
    // The first northbound departure after 11:10 UTC on the seeded schedule.
    let first = ids_with_prefix(&engine, "countdown-mv-north");
    let countdown = text_of(&mut engine, &first[0]).unwrap();
    let minutes: f64 = countdown.parse().unwrap();
    assert!(minutes > 0.0 && minutes < 60.0, "{countdown}");

    // Layout ran on boot; the station name has a non-empty frame.
    let name_node = node_of(&mut engine, "station-name");
    let tables = engine.project_tables().unwrap().unwrap();
    let item = tables
        .items
        .iter()
        .find(|i| i.node.node == name_node)
        .expect("station-name item");
    assert!(item.node.width > 0.0 && item.node.height > 0.0);

    // A minute of ticks under the seekable clock: the countdown drops by one.
    advance(&mut engine, &mut data, 60_000.0);
    let later: f64 = text_of(&mut engine, &first[0]).unwrap().parse().unwrap();
    assert_eq!(later, minutes - 1.0);
}

#[test]
fn an_hour_away_on_the_live_clock_shows_the_time_after_one_tick() {
    let mut data = caltrain_data::Caltrain;
    let mut engine = caltrain::boot(caltrain::build().unwrap()).unwrap();
    let epoch = engine
        .slot_by_name("seededEpoch")
        .and_then(Value::as_number)
        .unwrap();
    advance(&mut engine, &mut data, 3_600_000.0);
    assert_eq!(
        engine.slot_by_name("nowMs").and_then(Value::as_number),
        Some(epoch + 3_600_000.0)
    );
}

#[test]
fn the_home_screen_explains_when_service_has_ended() {
    let now = caltrain_data::DAY_START_MS + 24.0 * 60.0 * 60_000.0;
    let plan = contract::compile_path_source(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app.contract"),
        &caltrain::SOURCE.replace(
            "state seededEpoch = 1787915400000",
            &format!("state seededEpoch = {now}"),
        ),
    )
    .unwrap();
    let mut engine = caltrain::boot(plan).unwrap();
    assert!(
        find_node(&mut engine, "board-north").is_some(),
        "the north board stays present"
    );
    let texts = all_texts(&mut engine, "board-north");
    assert!(
        texts.iter().any(|t| t == "No more trains today"),
        "expected 'No more trains today' in {texts:?}"
    );
}

#[test]
fn changing_station_re_requests_the_boards_and_search_filters_by_key() {
    let mut data = caltrain_data::Caltrain;
    let mut engine = caltrain::boot(caltrain::build().unwrap()).unwrap();
    press(&mut engine, &mut data, "change-station");
    assert_eq!(engine.url(), "/stations");
    let nearest = ids_with_prefix(&engine, "station-");
    assert_eq!(
        &nearest[..3],
        ["station-mv", "station-sunnyvale", "station-paloalto"],
        "nearest three to Mountain View, then all"
    );
    assert_eq!(nearest.len(), 3 + caltrain_data::STATIONS.len());

    set_text(&mut engine, &mut data, "station-search", "san");
    let matches = ids_with_prefix(&engine, "station-");
    assert_eq!(matches, ["station-sf", "station-sanmateo", "station-sj"]);

    press(&mut engine, &mut data, "station-sf");
    assert_eq!(
        engine.slot_by_name("stationId"),
        Some(&Value::some(Value::str("sf")))
    );
    assert_eq!(engine.url(), "/");
    assert_eq!(engine.slot_by_name("query"), Some(&Value::str("")));
    assert_eq!(
        text_of(&mut engine, "station-name").as_deref(),
        Some("San Francisco")
    );
    assert!(
        ids_with_prefix(&engine, "dep-sf-north").is_empty(),
        "nothing goes north of San Francisco"
    );
    assert!(ids_with_prefix(&engine, "dep-sf-south").len() > 3);
    assert_eq!(
        text_of(&mut engine, "board-north").as_deref(),
        Some("No more trains today")
    );
}

/// The real clock's epoch at zero in the activity tests: 2027-01-15, months
/// after the seeded day.
const LAUNCHED: f64 = 1_800_000_000_000.0;

#[test]
fn an_explicit_activity_update_sends_the_changed_state() {
    use exact_engine_api::Calls;
    let mut app = caltrain::boot(caltrain::build().unwrap()).unwrap();
    assert_eq!(app.set_activities(true, None), Verdict::Accepted);
    assert_eq!(app.set_time(LAUNCHED, 0.0), Verdict::Accepted);
    caltrain::present(&mut app);

    // Start tracking from the home screen button.
    press_raw(&mut app, "start-activity");
    let start = take_activity_call(&mut app);
    assert_eq!(start.source, "startActivity");
    let args = Value::from_bytes(&start.args).unwrap();
    let args_debug = format!("{args:?}");
    assert!(
        args_debug.contains(&format!("{}", LAUNCHED + 600_000.0)),
        "{args_debug}"
    );
    reply_activity_id(&mut app, &start, "train-id");

    press_raw(&mut app, "delay-train");
    let early = take_activity_call(&mut app);
    assert_eq!(early.source, "updateActivity");
    let early_args = format!("{:?}", Value::from_bytes(&early.args).unwrap());
    assert!(early_args.contains("train-id"), "{early_args}");

    press_raw(&mut app, "end-activity");
    assert_eq!(app.slot_by_name("trainDelay"), Some(&Value::Number(0.0)));
    app.take_calls();

    assert_eq!(
        app.set_activities(
            true,
            Some(r#"{"activities":[{"id":"train-id","kind":"departure","state":"{}","activityState":"active","token":null}],"frequentPushesEnabled":false}"#),
        ),
        Verdict::Accepted
    );
    caltrain::present(&mut app);

    press_raw(&mut app, "delay-train");
    let calls = app.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].source, "updateActivity");
    let payload = format!("{:?}", Value::from_bytes(&calls[0].args).unwrap());
    assert!(payload.contains("Delayed by 10 minutes"), "{payload}");
    assert!(
        payload.contains(&format!("{}", LAUNCHED + 1_200_000.0)),
        "{payload}"
    );
    assert!(payload.contains("train-id"), "{payload}");
}

#[test]
fn an_activity_being_started_takes_no_second_start_delay_or_end() {
    use exact_engine_api::Calls;
    let mut app = caltrain::boot(caltrain::build().unwrap()).unwrap();
    assert_eq!(app.set_activities(true, None), Verdict::Accepted);
    assert_eq!(app.set_time(LAUNCHED, 0.0), Verdict::Accepted);
    caltrain::present(&mut app);

    press_raw(&mut app, "start-activity");
    let start = take_activity_call(&mut app);
    assert_eq!(app.slot_by_name("trainDelay"), Some(&Value::Number(0.0)));
    assert!(find_node(&mut app, "start-activity").is_none());
    assert!(find_node(&mut app, "delay-train").is_none());

    reply_activity_id(&mut app, &start, "train-id");

    assert!(find_node(&mut app, "start-activity").is_none());
    assert!(find_node(&mut app, "delay-train").is_some());

    press_raw(&mut app, "end-activity");
    app.take_calls();
    // After an end, start-activity reappears and starts a fresh request.
    press_raw(&mut app, "start-activity");
    assert_eq!(app.take_calls().len(), 1);
    assert!(find_node(&mut app, "delay-train").is_none());

    press_raw(&mut app, "start-alert");
    app.take_calls();
    assert!(find_node(&mut app, "start-alert").is_none());
}

#[test]
fn service_alert_controls_end_their_own_activity_after_recovery() {
    let mut app = caltrain::boot(caltrain::build().unwrap()).unwrap();
    assert_eq!(app.set_activities(true, None), Verdict::Accepted);
    assert_eq!(app.set_time(LAUNCHED, 0.0), Verdict::Accepted);
    caltrain::present(&mut app);

    press_raw(&mut app, "start-alert");
    let start = take_activity_call(&mut app);
    assert_eq!(start.source, "startActivity");
    let payload = format!("{:?}", Value::from_bytes(&start.args).unwrap());
    assert!(payload.contains("service-alert"), "{payload}");
    assert!(payload.contains(&format!("{LAUNCHED}")), "{payload}");
    reply_activity_id(&mut app, &start, "alert-id");

    press_raw(&mut app, "end-alert");
    let end = take_activity_call(&mut app);
    assert_eq!(end.source, "endActivity");
    let end_payload = format!("{:?}", Value::from_bytes(&end.args).unwrap());
    assert!(end_payload.contains("alert-id"), "{end_payload}");
    assert_eq!(app.slot_by_name("alertStarted"), Some(&Value::Bool(false)));

    assert_eq!(
        app.set_activities(
            true,
            Some(r#"{"activities":[{"id":"train-id","kind":"departure","state":"{}","activityState":"active","token":null},{"id":"recovered-alert","kind":"service-alert","state":"{}","activityState":"active","token":null}],"frequentPushesEnabled":false}"#),
        ),
        Verdict::Accepted
    );
    caltrain::present(&mut app);

    press_raw(&mut app, "end-alert");
    let end = take_activity_call(&mut app);
    assert_eq!(end.source, "endActivity");
    let payload = format!("{:?}", Value::from_bytes(&end.args).unwrap());
    assert!(payload.contains("recovered-alert"), "{payload}");
    assert!(!payload.contains("train-id"), "{payload}");
}

#[test]
fn seeded_activity_bulletin_dismissal_retires_the_start_receipt() {
    let mut app = caltrain::boot(caltrain::build().unwrap()).unwrap();
    assert_eq!(app.set_activities(true, None), Verdict::Accepted);
    assert_eq!(app.set_time(LAUNCHED, 0.), Verdict::Accepted);
    caltrain::present(&mut app);
    for (kind, start, end) in [
        ("service-alert", "start-alert", "end-alert"),
        ("departure", "start-activity", "end-activity"),
    ] {
        press_raw(&mut app, start);
        let call = take_activity_call(&mut app);
        let listed = format!(
            r#"{{"activities":[{{"id":"id","kind":"{kind}","state":"{{}}","activityState":"active","token":null}}],"frequentPushesEnabled":false}}"#
        );
        assert_eq!(app.set_activities(true, Some(&listed)), Verdict::Accepted);
        reply_activity_id(&mut app, &call, "id");
        advance(&mut app, &mut caltrain_data::Caltrain, 0.);
        assert!(find_node(&mut app, end).is_some());
        assert_eq!(app.set_activities(true, None), Verdict::Accepted);
        caltrain::present(&mut app);
        assert!(find_node(&mut app, start).is_some(), "{kind}");
        assert!(find_node(&mut app, end).is_none());
    }
}
