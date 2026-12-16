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
    let plan = compile(SOURCE);
    let mut app = live::describe(root.path(), &plan, false, "sample").unwrap();
    assert_eq!(app.provider(&plan), Provider::Queries);
    assert!(encode(&app, &plan).is_err());
    let file = root.path().join(live::FILE);
    std::fs::write(&file, b"original worker").unwrap();
    live::seal(&mut app, &plan, &file).unwrap();
    let bytes = encode(&app, &plan).unwrap();
    live::decode(&bytes, &file).unwrap();
    assert!(decode(&bytes).is_err());
    let mut renamed = app.clone();
    renamed.id = "org.example.other".into();
    let wrong = encode(&renamed, &plan).unwrap();
    assert!(live::decode(&wrong, &file).is_err());
    let other = compile(&SOURCE.replace("n = 1", "n = 2"));
    let wrong = encode(&app, &other).unwrap();
    assert!(live::decode(&wrong, &file).is_err());
    std::fs::write(&file, b"replacement").unwrap();
    assert!(live::decode(&bytes, &file).is_err());
    std::fs::remove_file(&file).unwrap();
    assert!(live::decode(&bytes, &file).is_err());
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
