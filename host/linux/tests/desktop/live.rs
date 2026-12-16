use super::*;
use exact_linux_api::live;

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
        source.replace("seq: number", "seq: number, version: string"),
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
