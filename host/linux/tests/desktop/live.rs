use super::*;
use exact_linux_api::live;

#[test]
fn seeded_live_queries_installed_fields_are_bound_to_the_plan_and_worker() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    let file = path.join(live::FILE);
    let entry = path.join("app.contract");
    std::fs::write(&file, b"worker").unwrap();
    std::fs::write(
        path.join("app.json"),
        r#"{"app":{"id":"org.example.release","name":"Facts","buildNumber":"008.2"}}"#,
    )
    .unwrap();
    for (shape, version, build) in [
        ("version: string", true, false),
        ("buildNumber: string", false, true),
        ("version: string, buildNumber: string", true, true),
    ] {
        let source = format!(
            "type Delivery = {{ {shape} }}\n{}",
            SOURCE.replace(
                "  state n",
                "  resource delivery = exactDelivery() as shape Delivery\n  state n"
            )
        );
        std::fs::write(&entry, source).unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        assert!(live::drawing_services(&plan, &[]).is_err());
        let mut app = live::describe(path, &plan, false, "sample").unwrap();
        live::seal(&mut app, &plan, &file).unwrap();
        let bytes = encode(&app, &plan).unwrap();
        let _ = live::decode(&bytes, &file, Provider::Queries).unwrap();
        let (_, body) = bytes.split_at(32);
        let mut parts = body.splitn(3, |b| *b == b'\n');
        let head = parts.next().unwrap();
        let row: serde_json::Value = serde_json::from_slice(parts.next().unwrap()).unwrap();
        let plan = parts.next().unwrap();
        assert_eq!(row["installed"]["version"].is_string(), version);
        assert_eq!(row["installed"]["buildNumber"].is_string(), build);
        if build {
            assert_eq!(row["installed"]["buildNumber"], "008.2");
        }
        for bad in [
            serde_json::Value::Null,
            serde_json::json!({"version":"9.9", "buildNumber":"23"}),
            serde_json::json!({"version":"1..0"}),
            serde_json::json!({"buildNumber":"../"}),
        ] {
            use sha2::{Digest, Sha256};
            let mut mixed = row.clone();
            mixed["installed"] = bad;
            let mut body = head.to_vec();
            body.push(b'\n');
            serde_json::to_writer(&mut body, &mixed).unwrap();
            body.push(b'\n');
            body.extend_from_slice(plan);
            let mut bytes = Sha256::digest(&body).to_vec();
            bytes.extend(body);
            assert!(live::decode(&bytes, &file, Provider::Queries).is_err());
        }
    }
}

const SOURCE: &str = r#"component App:
  state n = 1
  resource result = twice(n) as shape number
  action increment:
    n = n + 1
  view:
    column:
      button "Add" press=increment testId="add"
      text result.toString() testId="result"
"#;

#[test]
fn seeded_live_queries_bind_the_sibling_plan_and_provider() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"id":"org.example.live","name":"Test"}}"#,
    )
    .unwrap();
    let compile = |src: &str| {
        let path = root.path().join("app.contract");
        std::fs::write(&path, src).unwrap();
        contract::compile_path(&path).unwrap()
    };
    let plain = compile(SOURCE);
    let app = live::describe(root.path(), &plain, false, "sample").unwrap();
    assert_eq!(app.provider(&plain), Provider::Queries);
    let time = r#"time datetime=1700000300000 format="countdown""#;
    let countdown =
        compile(&SOURCE.replace("      button", &format!("      {time}\n      button")));
    let app = live::describe(root.path(), &countdown, false, "sample").unwrap();
    assert_eq!(app.provider(&countdown), Provider::TimedQueries);
    let untimed = compile(&format!("component App:\n  view:\n    {time}\n"));
    assert!(describe(root.path(), &untimed, false)
        .unwrap_err()
        .contains("Datetime"));
    let timed = format!(
        "type Clock = {{ epochAtZero: number }}\n{}",
        SOURCE.replace(
            "  state n",
            "  resource clock = exactTime() as shape Clock\n  state n"
        )
    );
    let malformed = timed.replace("epochAtZero: number", "epochAtZero: string");
    assert!(live::describe(root.path(), &compile(&malformed), false, "sample").is_err());
    let plan = compile(&timed);
    let mut app = live::describe(root.path(), &plan, false, "sample").unwrap();
    assert_eq!(app.provider(&plan).runner(), "exact-linux-timed-queries");
    assert!(encode(&app, &plan).is_err());
    let file = root.path().join(live::FILE);
    std::fs::write(&file, b"original worker").unwrap();
    live::seal(&mut app, &plan, &file).unwrap();
    let bytes = encode(&app, &plan).unwrap();
    live::decode(&bytes, &file, Provider::TimedQueries).unwrap();
    assert!(live::decode(&bytes, &file, Provider::Queries).is_err());
    assert!(decode(&bytes).is_err());
    let mut renamed = app.clone();
    renamed.id = "org.example.other".into();
    let wrong = encode(&renamed, &plan).unwrap();
    assert!(live::decode(&wrong, &file, Provider::TimedQueries).is_err());
    let other = compile(&timed.replace("n = 1", "n = 2"));
    let wrong = encode(&app, &other).unwrap();
    assert!(live::decode(&wrong, &file, Provider::TimedQueries).is_err());
    std::fs::write(&file, b"replacement").unwrap();
    assert!(live::decode(&bytes, &file, Provider::TimedQueries).is_err());
    std::fs::remove_file(&file).unwrap();
    assert!(live::decode(&bytes, &file, Provider::TimedQueries).is_err());
}

#[cfg(all(target_os = "linux", feature = "queries"))]
#[test]
fn seeded_live_worker_delivers_through_the_engine_and_retires() {
    use std::{os::unix::fs::PermissionsExt, sync::mpsc, time::Duration};
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("worker");
    let reply = |key, n| {
        let mut bytes = exact_plan::bytes::Writer::default();
        exact_plan::Value::Number(n).encode(&mut bytes);
        let answer = exact_engine_carrier::Answered {
            key,
            reply: exact_engine_api::Reply::Called(Ok(bytes.into_vec())),
        };
        format!("exact-carrier {}", serde_json::to_string(&answer).unwrap())
    };
    let script = format!(
        "#!/bin/sh\nread call\necho '{}'\nread call\necho '{}'\nread call\n",
        reply(1, 2.),
        reply(2, 4.)
    );
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
    let (calls, thread) = exact_linux::live::Queries::start(file).unwrap();
    let plan = contract::compile(SOURCE).unwrap();
    let mut host: exact_linux::Host<_, ()> = exact_linux::Host::boot_product(
        plan,
        "/",
        calls,
        (),
        (400, 400),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    let (send, hear) = mpsc::channel();
    host.wake_with(Box::new(move || {
        let _ = send.send(());
    }));
    for expected in ["2", "4"] {
        if expected == "4" {
            host.press(host.find("add").unwrap()).unwrap()
        }
        loop {
            host.settle().unwrap();
            host.frame().unwrap();
            if host.text("result").as_deref() == Some(expected) {
                break;
            }
            hear.recv_timeout(Duration::from_secs(3))
                .expect("worker answer");
        }
    }
    drop(host);
    thread.join().unwrap();
}

#[test]
fn seeded_live_worker_withdraws_a_retired_call_and_ignores_its_late_value() {
    use exact_linux::{Answer, Calls, Host};
    use std::sync::mpsc;
    struct Pending(mpsc::Sender<Answer>, mpsc::Sender<u64>);
    impl Calls for Pending {
        fn cancellable() -> bool {
            true
        }
        fn cancel(&mut self, key: u64) {
            self.1.send(key).unwrap();
        }
        fn call(&mut self, _: &str, _: &[exact_plan::Value], answer: Answer) {
            self.0.send(answer).unwrap();
        }
    }
    let (ask, pending) = mpsc::channel();
    let (cancel, retired) = mpsc::channel();
    let mut host: Host<_, ()> = Host::boot_product(
        contract::compile(SOURCE).unwrap(),
        "/",
        Pending(ask, cancel),
        (),
        (400, 400),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    let old = pending.try_recv().unwrap();
    host.press(host.find("add").unwrap()).unwrap();
    host.settle().unwrap();
    assert_eq!(retired.try_recv().unwrap(), 1);
    let current = pending.try_recv().unwrap();
    current.give(Ok(exact_plan::Value::Number(4.)));
    old.give(Ok(exact_plan::Value::Number(2.)));
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("result").as_deref(), Some("4"));
}

#[test]
fn seeded_live_queries_keep_embedded_delivery_and_activity_status_in_the_host() {
    use exact_linux::{Answer, Calls, Host};
    use exact_plan::Value;
    struct Twice;
    impl Calls for Twice {
        fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
            assert_eq!(source, "twice");
            assert_eq!(args, &[Value::Number(1.)]);
            answer.give(Ok(Value::Number(2.)));
        }
    }
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"id":"org.example.facts","name":"Facts"}}"#,
    )
    .unwrap();
    let entry = root.path().join("app.contract");
    let source = r#"type Delivery = { stream: string, seq: number, staged: bool }
type Activities = { linked: bool, activities: string[64], frequentPushesEnabled: bool }
component App:
  resource delivery = exactDelivery() as shape Delivery
  resource activities = exactActivities() as shape Activities
  resource result = twice(1) as shape number
  view:
    column:
      text `${delivery.stream} ${delivery.seq} ${delivery.staged}` testId="delivery"
      text `${activities.linked} ${activities.activities.length} ${activities.frequentPushesEnabled}` testId="activities"
      text result.toString() testId="result"
"#;
    let compile = |s: &str| {
        std::fs::write(&entry, s).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let plan = compile(source);
    let mut app = live::describe(root.path(), &plan, false, "sample").unwrap();
    let file = root.path().join(live::FILE);
    std::fs::write(&file, b"worker").unwrap();
    live::seal(&mut app, &plan, &file).unwrap();
    assert_eq!(app.provider(&plan), Provider::Queries);
    let bytes = encode(&app, &plan).unwrap();
    assert!(live::decode(&bytes, &file, Provider::TimedQueries).is_err());
    let (_, plan) = live::decode(&bytes, &file, Provider::Queries).unwrap();
    let mut host: Host<_, ()> = Host::boot_product(
        plan,
        "/",
        Twice,
        (),
        (400, 400),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("result").as_deref(), Some("2"));
    assert_eq!(host.text("delivery").as_deref(), Some("embedded 0 false"));
    assert_eq!(host.text("activities").as_deref(), Some("false 0 false"));
    for changed in [
        source.replace("linked: bool", "linked: string"),
        source.replace("seq: number", "seq: string"),
        source.replace("seq: number", "seq: number, compatibilityId: string"),
    ] {
        assert!(live::describe(root.path(), &compile(&changed), false, "sample").is_err());
    }
    for command in ["deliveryCheck()", "deliveryActivate()"] {
        let action = SOURCE.replace("n = n + 1", command);
        let error = live::describe(root.path(), &compile(&action), false, "sample").unwrap_err();
        assert!(error.contains("delivery commands"), "{error}");
    }
}

#[test]
fn seeded_live_queries_require_every_drawer_and_refuse_other_services() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("app.contract");
    let compile = |source: &str| {
        std::fs::write(&entry, source).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let source = SOURCE.replace(
        "    column:",
        "    column:\n      canvas surface=plot(n) width=120 height=80",
    );
    let plan = compile(&source);
    let drawer = [("plot".to_owned(), 1)];
    assert!(live::describe(root.path(), &plan, false, "sample")
        .unwrap_err()
        .contains("drawing surfaces"));
    live::drawing_services(&plan, &drawer).unwrap();
    for duplicate in [1, 2] {
        let roster = [drawer[0].clone(), ("plot".to_owned(), duplicate)];
        assert!(live::drawing_services(&plan, &roster).is_err());
    }
    for wrong in [("other", 1), ("plot", 0), ("plot", 2)] {
        assert!(live::drawing_services(&plan, &[(wrong.0.into(), wrong.1)]).is_err());
    }
    let blocked = compile(&source.replace("n = n + 1", "deliveryActivate()"));
    assert!(live::drawing_services(&blocked, &drawer)
        .unwrap_err()
        .contains("delivery commands"));
}

#[test]
fn seeded_live_page_requires_a_bundle_and_all_drawers() {
    let root = tempfile::tempdir().unwrap();
    let entry = root.path().join("app.contract");
    let compile = |source: &str| {
        std::fs::write(&entry, source).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let source = SOURCE
        .replace(
            "  action increment:",
            "  action receive(payload):\n    n = 3\n  action increment:",
        )
        .replace(
            "    column:",
            r#"    column:
      canvas surface=plot(n) width=120 height=80
      if n == 1:
        iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive
      else:
        iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=receive"#,
        );
    let plan = compile(&source);
    let drawer = [("plot".to_owned(), 1)];
    assert!(live::describe(root.path(), &plan, false, "sample")
        .unwrap_err()
        .contains("embedded document"));
    assert!(live::drawing_services(&plan, &drawer)
        .unwrap_err()
        .contains("embedded document"));
    live::drawing_bundle(&plan, &drawer).unwrap();
    assert!(live::drawing_bundle(&plan, &[])
        .unwrap_err()
        .contains("drawing surfaces"));
    for changed in [
        source.replacen("allow-scripts ", "", 1),
        source.replacen("index.html", "other.html", 1),
        source.replacen("message=receive", "", 1),
    ] {
        assert!(live::drawing_bundle(&compile(&changed), &drawer).is_err());
    }
    let blocked = compile(&source.replace("n = n + 1", "deliveryActivate()"));
    assert!(live::drawing_bundle(&blocked, &drawer)
        .unwrap_err()
        .contains("delivery commands"));
}

#[test]
fn seeded_embedded_facts_are_bound_to_the_presenter_and_declared_fields() {
    use exact_linux_api::delivery;
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"name":"Status","id":"org.example.status","buildNumber":"008"}}"#,
    )
    .unwrap();
    let compile = |source: &str| {
        let path = root.path().join("app.contract");
        std::fs::write(&path, source).unwrap();
        contract::compile_path(&path).unwrap()
    };
    let source = r#"type Release = { buildNumber: string, staged: bool }
type Activities = { linked: bool }
component App:
  resource release = exactDelivery() as shape Release
  resource status = exactActivities() as shape Activities
  view:
    text `${release.staged} ${status.linked}`
"#;
    let plan = compile(source);
    let product = |p: &exact_plan::Plan| delivery::product(root.path(), p, false, None);
    let app = product(&plan).unwrap();
    assert_eq!(app.provider(&plan), Provider::Facts);
    let bytes = encode(&app, &plan).unwrap();
    assert!(decode(&bytes).is_err());
    let (app, _) = delivery::decode(&bytes).unwrap();
    assert!(live::receipt(&app).is_none());
    assert_eq!(
        delivery::installed(&app).unwrap().build_number(),
        Some("008")
    );
    let mut parts = bytes[32..].splitn(3, |&b| b == b'\n');
    let header = parts.next().unwrap();
    assert_eq!(parts.next().unwrap(), br#"{"buildNumber":"008"}"#);
    let body = parts.next().unwrap();
    for bad in [
        "null",
        r#"{"buildNumber":"1..2"}"#,
        r#"{"version":"1"}"#,
        r#"{"buildNumber":"2","version":"1"}"#,
        r#"{"buildNumber":"2","signed":true}"#,
    ] {
        let payload = [header, b"\n", bad.as_bytes(), b"\n", body].concat();
        let mut mixed = Sha256::digest(&payload).to_vec();
        mixed.extend(payload);
        assert!(delivery::decode(&mixed).is_err(), "{bad}");
    }
    let status = compile(&source.replace("buildNumber: string, ", ""));
    let status_app = product(&status).unwrap();
    assert!(delivery::installed(&status_app).is_none());
    delivery::decode(&encode(&status_app, &status).unwrap()).unwrap();
    assert!(delivery::decode(&encode(&app, &status).unwrap()).is_err());
    assert!(delivery::decode(&encode(&status_app, &plan).unwrap()).is_err());
    let plain = compile("component App:\n  view:\n    text \"Ready\"\n");
    assert_eq!(product(&plain).unwrap().provider(&plain), Provider::Plain);
    assert!(delivery::decode(&encode(&status_app, &plain).unwrap()).is_err());
    assert!(delivery::decode(&encode(&product(&plain).unwrap(), &plain).unwrap()).is_err());
    for bad in [
        source.replace("linked: bool", "linked: string"),
        source.replace("buildNumber: string", "compatibilityId: string"),
        source.replace(
            "  view:",
            "  resource val = twice(1) as shape number\n  view:",
        ),
        source.replace("  view:", "  action check:\n    deliveryCheck()\n  view:"),
        source.replace(
            "  view:",
            "  action update:\n    deliveryActivate()\n  view:",
        ),
    ] {
        let mixed = compile(&bad);
        assert!(product(&mixed).is_err(), "{bad}");
        assert!(
            delivery::decode(&encode(&app, &mixed).unwrap()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn seeded_desktop_clock_matches_the_decoded_plan_and_presenter() {
    use exact_linux_api::{delivery, services};
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("app.json"),
        r#"{"app":{"id":"org.example.time","name":"Time"}}"#,
    )
    .unwrap();
    let entry = root.path().join("app.contract");
    let compile = |source: &str| {
        std::fs::write(&entry, source).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let release = r#"type Release = { version: string }
component App:
  resource release = exactDelivery() as shape Release
  state show = false
  action toggle:
    show = !show
  view:
    column:
      button "Toggle" press=toggle
      text release.version
"#;
    let hidden = format!(
        "{release}      if show:\n        time datetime=1700000300000 format=\"countdown\"\n"
    );
    let time = r#"type Clock = { timeZone: string }
component App:
  resource clock = exactTime() as shape Clock
  view:
    text clock.timeZone
"#;
    let countdown =
        "component App:\n  view:\n    time datetime=1700000300000 format=\"countdown\"\n";
    let raw = compile("component App:\n  view:\n    text \"Ready\"\n");
    let plain = describe(root.path(), &raw, false).unwrap();
    let product =
        |plan: &exact_plan::Plan| delivery::product(root.path(), plan, false, None).unwrap();
    let before = compile(release);
    let untimed = product(&before);
    let ordinary = encode(&untimed, &before).unwrap();
    assert!(delivery::decode_for(&ordinary, Provider::TimedFacts).is_err());
    for source in [hidden.as_str(), time, countdown] {
        let plan = compile(source);
        let app = product(&plan);
        assert_eq!(app.provider(&plan), Provider::TimedFacts);
        let bytes = encode(&app, &plan).unwrap();
        assert!(live::receipt(&app).is_none());
        assert!(decode(&bytes).is_err());
        assert!(decode(&encode(&plain, &plan).unwrap()).is_err());
        assert!(delivery::decode(&bytes).is_err());
        let (restored, decoded) = delivery::decode_for(&bytes, Provider::TimedFacts).unwrap();
        assert_eq!(restored.provider(&decoded), Provider::TimedFacts);
        assert_eq!(services::select(&decoded), services::select(&plan));
        assert!(services::needs_clock(&decoded));
        assert_eq!(delivery::installed(&restored).is_some(), source == hidden);
    }
    let rewrite = |package: &[u8], plan: &exact_plan::Plan| {
        use sha2::{Digest, Sha256};
        let parts = package[32..].splitn(3, |&b| b == b'\n').collect::<Vec<_>>();
        let body = [parts[0], b"\n", parts[1], b"\n", &plan.encode()].concat();
        let mut out = Sha256::digest(&body).to_vec();
        out.extend(body);
        out
    };
    let offscreen = compile(&hidden);
    let timed = encode(&product(&offscreen), &offscreen).unwrap();
    assert!(delivery::decode(&rewrite(&ordinary, &offscreen)).is_err());
    assert!(delivery::decode_for(&rewrite(&timed, &before), Provider::TimedFacts).is_err());
    let mixed = compile(&hidden.replace(
        "  state show",
        "  resource value = twice(1) as shape number\n  state show",
    ));
    assert!(delivery::decode_for(&rewrite(&timed, &mixed), Provider::TimedFacts).is_err());
    assert_eq!(services::select(&mixed), Some(Provider::TimedQueries));
}
