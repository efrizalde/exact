mod support;

use exact_engine_api::{Answered, Cause, Engine, Event, Question, Reply, Verdict};
use exact_engine_carrier::{Answered as Carried, Asked, Heard};
use exact_plan::Value;
use exact_session::{
    api::{Answer, Op, Until},
    built_carrier,
    client::Client,
    start_app_verifying, AppCarriers, CarrierChannel, Hosts, Started, Starts,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{mpsc, Arc},
    time::Duration,
};
use support::Scratch;

const SOURCE: &str = r#"
type Note = {
  id: string,
  title: string,
}

collection notes: Note key id origin:
  order (id)

component Notes:
  resource label = heading() as shape string else empty()
  action save:
    write saved = notes.put(Note(id="first", title=label))
  view:
    column:
      text label testId="heading"
      if failed(label):
        text "Module failed" testId="module-failed"
      if current(notes):
        button "Save" press=save testId="save"
      if pending(saved):
        text "Saving" testId="saving"
      list virtualized=true height=192 estimated-item-height=48 testId="notes":
        for n in notes:
          text n.title height=48
"#;

const PLAIN: &str = r#"
component Notes
  resource label = heading() as shape string else empty()
  view
    column
      text label testId="heading"
      if failed(label)
        text "Module failed" testId="module-failed"
"#;

fn shows(client: &Client, test_id: &str, text: &str) {
    let answer = client
        .call(Op::Wait {
            until: Until::Shows {
                test_id: test_id.into(),
                text: text.into(),
            },
            within_ms: 5000,
            host: None,
        })
        .unwrap();
    assert!(matches!(answer, Answer::Held(_)), "{test_id}: {answer:?}");
}

fn fixture(root: &Path, source: &str) -> PathBuf {
    let app = root.join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"test.origin.module","name":"Origin Module"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.ts"),
        "export function heading(): string { return 'Module title'; }",
    )
    .unwrap();
    app
}

#[test]
fn startup_refuses_files_and_symlinks_to_files_as_session_directories() {
    let scratch = tempfile::tempdir().unwrap();
    let file = scratch.path().join("regular");
    let link = scratch.path().join("link");
    fs::write(&file, "keep this file").unwrap();
    std::os::unix::fs::symlink(&file, &link).unwrap();
    for dir in [&file, &link] {
        let refusal = exact_session::start::<exact_core_engine::CoreEngine, _>(dir, || {
            panic!("startup must refuse the path before preparing the engine")
        });
        assert!(matches!(refusal, Err(why) if why.contains("directory")));
        assert!(!exact_session::socket(dir).exists());
        assert_eq!(fs::read_to_string(dir).unwrap(), "keep this file");
    }
}

/// What each refused data path is, as the test leaves it.
fn data_path(app: &Path, failure: &str) -> Option<PathBuf> {
    let data = app.join(".exact/data");
    match failure {
        "id" => {
            fs::create_dir(app.join(".shells")).unwrap();
            fs::write(
                app.join(".shells/app.json"),
                r#"{"app":{"id":"test.origin.other","name":"Origin Module"}}"#,
            )
            .unwrap();
            stamp(app);
            return None;
        }
        "relative" => return Some(PathBuf::from(RELATIVE)),
        // An explicit path whose trailing separator or `.` a lookup follows through the link.
        "dangling/" | "dangling/." => {
            fs::create_dir(app.join(".exact")).unwrap();
            std::os::unix::fs::symlink(app.join(".exact/file"), &data).unwrap();
            return Some(format!("{}{}", data.display(), &failure["dangling".len()..]).into());
        }
        "ancestor" => {
            std::os::unix::fs::symlink(app.join("elsewhere"), app.join(".exact")).unwrap();
            return None;
        }
        _ => {}
    }
    fs::create_dir(app.join(".exact")).unwrap();
    let file = app.join(".exact/file");
    match failure {
        "file" => {
            fs::write(&file, "keep the rows").unwrap();
            fs::rename(&file, &data).unwrap();
        }
        "symlink" => {
            fs::write(&file, "keep the rows").unwrap();
            std::os::unix::fs::symlink(&file, &data).unwrap();
        }
        "fifo" => {
            let made = Command::new("mkfifo").arg(&data).status().unwrap();
            assert!(made.success());
        }
        "dangling" => std::os::unix::fs::symlink(&file, &data).unwrap(),
        _ => unreachable!("{failure}"),
    }
    None
}

/// A relative data directory, which no refused start may create under the test's directory.
const RELATIVE: &str = "origin-module-relative-data";

/// Each refused data path stands as it was: nothing is created through it.
fn data_path_stands(app: &Path, failure: &str) {
    use std::os::unix::fs::FileTypeExt;
    let data = app.join(".exact/data");
    match failure {
        "file" | "symlink" => {
            assert_eq!(fs::read_to_string(&data).unwrap(), "keep the rows");
        }
        "fifo" => assert!(fs::symlink_metadata(&data).unwrap().file_type().is_fifo()),
        "dangling" | "dangling/" | "dangling/." => {
            assert!(fs::symlink_metadata(&data).unwrap().is_symlink());
            assert!(!app.join(".exact/file").exists());
        }
        "relative" => assert!(!Path::new(RELATIVE).exists()),
        "ancestor" => {
            assert!(fs::symlink_metadata(app.join(".exact"))
                .unwrap()
                .is_symlink());
            assert!(!app.join("elsewhere").exists());
        }
        _ => assert!(!data.exists()),
    }
}

#[test]
fn invalid_collection_identity_or_data_path_precedes_carrier_and_socket_claim() {
    let failures = [
        ("id", "make both state one id"),
        ("file", "the data path is a file"),
        ("symlink", "the data path is a file"),
        ("fifo", "the data path is not a directory"),
        ("dangling", "the data path is a symbolic link to nothing"),
        ("dangling/", "the data path is a symbolic link to nothing"),
        ("dangling/.", "the data path is a symbolic link to nothing"),
        ("ancestor", "/.exact is a symbolic link to nothing"),
        ("relative", "the path is not absolute"),
    ];
    for module in [false, true] {
        for (failure, expected) in failures {
            // The module entry opens the app's own data directory, which is absolute and
            // spelled without a trailing separator.
            if module && matches!(failure, "relative" | "dangling/" | "dangling/.") {
                continue;
            }
            let scratch = tempfile::tempdir().unwrap();
            // The canonical parent names the socket the same before and after the session's
            // directory exists, whatever links the temporary directory's path holds.
            let root = scratch.path().canonicalize().unwrap();
            let app = fixture(&root, SOURCE);
            if !module {
                fs::remove_file(app.join("app.ts")).unwrap();
            }
            let data = data_path(&app, failure);

            for existing in [false, true] {
                let session = root.join("session");
                if existing {
                    fs::create_dir(&session).unwrap();
                }
                let socket = exact_session::socket(&session);
                if existing {
                    fs::write(&socket, "unclaimed").unwrap();
                }
                let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                let result = if module {
                    let starts = starts.clone();
                    let carriers = AppCarriers::with_module(built_carrier(), move |_, _, _| {
                        starts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        Err::<fn(Asked), _>("module factory was invoked".into())
                    })
                    .with_collection_module();
                    start_app_verifying(&session, &app, Hosts::default(), carriers, None)
                } else {
                    exact_session::start_app_with_data(
                        &session,
                        &app,
                        Hosts::default(),
                        {
                            let starts = starts.clone();
                            Arc::new(move |_: &Path| {
                                starts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                Err("process was invoked".into())
                            })
                        },
                        Some(data.clone().unwrap_or_else(|| app.join(".exact/data"))),
                    )
                };
                let why = result.map(drop).unwrap_err();
                assert!(why.contains(expected), "{module}/{failure}: {why}");
                assert_eq!(starts.load(std::sync::atomic::Ordering::Relaxed), 0);
                if existing {
                    let unclaimed = fs::read_to_string(&socket);
                    if socket.exists() {
                        fs::remove_file(&socket).unwrap();
                    }
                    assert_eq!(unclaimed.unwrap(), "unclaimed");
                    assert_eq!(fs::read_dir(&session).unwrap().count(), 0);
                    fs::remove_dir(&session).unwrap();
                } else {
                    assert!(!session.exists());
                    assert!(!socket.exists());
                }
                data_path_stands(&app, failure);
            }
        }
    }
}

fn check_fresh_session(dir: &Path, app: &Path) {
    assert!(!dir.exists());
    let Started::New(handle) =
        start_app_verifying(dir, app, Hosts::default(), built_carrier(), None).unwrap()
    else {
        panic!("a new session");
    };
    let mut client = Client::connect(dir).expect("connect to the newly created session");
    client.open("/").unwrap();
    shows(&client, "ready", "Ready");
    exact_session::close(dir).unwrap();
    handle.join();
}

const READY: &str = "component Ready\n  view\n    text \"Ready\" testId=\"ready\"\n";

#[test]
fn declared_only_plans_do_not_start_the_module_factory() {
    let collection = r#"type Note = {
  id: string,
}
collection notes: Note key id origin:
  order (id)
component Ready:
  view:
    column:
      if current(notes):
        text "Ready" testId="ready"
      list virtualized=true height=192 estimated-item-height=48:
        for note in notes:
          text note.id height=48
"#;
    for (name, source) in [("plain", READY), ("collection", collection)] {
        let scratch = Scratch::new(name);
        let app = fixture(&scratch.0, source);
        let session = scratch.0.join("session");
        let carriers = AppCarriers::with_module(built_carrier(), |_, _, _| {
            Err::<fn(Asked), _>("a declared-only plan cannot start the module factory".into())
        })
        .with_collection_module();
        let Started::New(handle) =
            start_app_verifying(&session, &app, Hosts::default(), carriers, None).unwrap()
        else {
            panic!("a new session");
        };
        let mut client = Client::connect(&session).unwrap();
        client.open("/").unwrap();
        shows(&client, "ready", "Ready");
        exact_session::close(&session).unwrap();
        handle.join();
    }
}

#[test]
fn a_fresh_relative_session_can_be_connected() {
    let scratch = tempfile::tempdir_in(".").unwrap();
    let root = Path::new(scratch.path().file_name().unwrap());
    let app = fixture(root, READY);
    check_fresh_session(&root.join("session"), &app);
}

#[test]
fn a_fresh_session_under_a_symlinked_parent_can_be_connected() {
    let scratch = Scratch::new("aliased-session");
    let app = fixture(&scratch.0, READY);
    let parent = scratch.0.join("parent");
    fs::create_dir(&parent).unwrap();
    let alias = scratch.0.join("alias");
    std::os::unix::fs::symlink(&parent, &alias).unwrap();
    check_fresh_session(&alias.join("session"), &app);
}

#[test]
fn the_module_answer_can_be_saved_and_reopened_through_the_engine() {
    let scratch = Scratch::new("origin-module");
    let app = fixture(&scratch.0, SOURCE);
    for (name, title) in [("write", "Module title"), ("reopen", "New answer")] {
        let session = scratch.0.join(name);
        let carriers = AppCarriers::with_module(built_carrier(), move |_, plan, hear| {
            let plan = exact_plan::Plan::decode(&plan).unwrap();
            assert!(plan
                .sources
                .iter()
                .any(|row| plan.str(row.name) == "heading"));
            Ok(move |asked: Asked| {
                assert_eq!(asked.source, "heading");
                assert_eq!(Value::from_bytes(&asked.args).unwrap(), Value::list(vec![]));
                hear(Heard::Answered(Carried {
                    key: asked.key,
                    reply: Reply::Called(Ok(Value::str(title).to_bytes())),
                }));
            })
        })
        .with_collection_module();
        let started =
            start_app_verifying(&session, &app, Hosts::default(), carriers, None).unwrap();
        let Started::New(handle) = started else {
            panic!("a new session");
        };
        let mut client = Client::connect(&session).unwrap();
        client.open("/").unwrap();
        shows(&client, "heading", title);
        shows(&client, "save", "Save");
        if name == "write" {
            let node = client
                .call(Op::Sync(Question::Find {
                    test_id: "save".into(),
                }))
                .unwrap();
            let Answer::Answered(Answered::Node(Some(node))) = node else {
                panic!("save button: {node:?}");
            };
            let answer = client.call(Op::Input(Event::Press { node })).unwrap();
            assert!(matches!(answer, Answer::Verdict(Verdict::Accepted)));
        }
        shows(&client, "notes", "Module title");
        let closed = client.call(Op::Close).unwrap();
        assert!(matches!(closed, Answer::Closed(_)), "{closed:?}");
        handle.join();
    }
}

#[test]
fn a_refused_module_start_leaves_no_collection_directory() {
    let scratch = Scratch::new("origin-module-refused");
    let app = fixture(&scratch.0, SOURCE);
    let session = scratch.0.join("session");
    let carriers = AppCarriers::with_module(built_carrier(), |_, _, _| {
        Err::<fn(Asked), _>("module start refused".into())
    })
    .with_collection_module();
    let started = start_app_verifying(&session, &app, Hosts::default(), carriers, None);
    assert!(matches!(started, Err(why) if why == "module start refused"));
    let data = app.join(".exact/data");
    assert!(!data.exists(), "a refused start opened the collection");
    assert!(Client::connect(&session).is_err());
}

#[test]
fn an_open_module_session_attaches_after_a_data_manifest_appears() {
    let scratch = Scratch::new("origin-module-attach");
    let app = fixture(&scratch.0, SOURCE);
    let session = scratch.0.join("session");
    let first = AppCarriers::with_module(built_carrier(), |_, _, hear| {
        Ok(move |asked: Asked| {
            hear(Heard::Answered(Carried {
                key: asked.key,
                reply: Reply::Called(Ok(Value::str("Module title").to_bytes())),
            }));
        })
    })
    .with_collection_module();
    let Started::New(handle) =
        start_app_verifying(&session, &app, Hosts::default(), first, None).unwrap()
    else {
        panic!("a new session");
    };
    let mut client = Client::connect(&session).unwrap();
    client.open("/").unwrap();
    shows(&client, "heading", "Module title");

    fs::create_dir(app.join("data")).unwrap();
    fs::write(app.join("data/Cargo.toml"), "").unwrap();
    let second = || {
        AppCarriers::with_module(built_carrier(), |_, _, _| {
            Err::<fn(Asked), _>("the existing session already owns the carrier".into())
        })
        .with_collection_module()
    };
    let attached = start_app_verifying(&session, &app, Hosts::default(), second(), None);
    shows(&client, "heading", "Module title");
    let closed = client.call(Op::Close).unwrap();
    assert!(matches!(closed, Answer::Closed(_)), "{closed:?}");
    handle.join();
    assert_eq!(
        attached.map(|started| matches!(started, Started::Attached)),
        Ok(true)
    );
    let fresh = start_app_verifying(&session, &app, Hosts::default(), second(), None);
    assert!(matches!(fresh, Err(why) if why.contains("Both app.ts and data/Cargo.toml")));
}

#[test]
fn verifying_accepts_a_concrete_launcher_in_an_arc() {
    fn launcher(app: &Path) -> Result<Starts, String> {
        assert!(app.join("app.contract").is_file());
        Err("the fixture's launcher refused".into())
    }

    let scratch = Scratch::new("concrete-launcher");
    let app = fixture(&scratch.0, PLAIN);
    // With app.ts present the session answers heading in-process.
    fs::remove_file(app.join("app.ts")).unwrap();
    let session = scratch.0.join("session");
    let started =
        start_app_verifying(&session, &app, Hosts::default(), Arc::new(launcher), None).unwrap();
    let Started::New(handle) = started else {
        panic!("a new session");
    };
    let mut client = Client::connect(&session).unwrap();
    client.open("/").unwrap();
    shows(&client, "module-failed", "Module failed");
    let Answer::Calls(calls) = client.call(Op::Calls).unwrap() else {
        panic!("the session's calls");
    };
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].settled,
        "failed: heading: the fixture's launcher refused"
    );
    exact_session::close(&session).unwrap();
    handle.join();
}

#[test]
fn a_module_end_reported_during_startup_is_heard_before_the_first_call() {
    struct Retired(mpsc::Sender<()>);
    impl Drop for Retired {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    let scratch = Scratch::new("origin-module-ended");
    let app = fixture(&scratch.0, SOURCE);
    let session = scratch.0.join("session");
    let (retired, notice) = mpsc::channel();
    let carriers = AppCarriers::with_module(built_carrier(), move |_, _, hear| {
        hear(Heard::Ended("ended during startup".into()));
        let retired = Retired(retired);
        Ok(move |_: Asked| {
            let _ = &retired;
        })
    })
    .with_collection_module();
    let Started::New(handle) =
        start_app_verifying(&session, &app, Hosts::default(), carriers, None).unwrap()
    else {
        panic!("a new session");
    };
    let retired_before_open = notice.recv_timeout(Duration::from_secs(2));
    let mut client = Client::connect(&session).unwrap();
    if retired_before_open.is_ok() {
        client.open("/").unwrap();
        shows(&client, "module-failed", "Module failed");
        shows(&client, "save", "Save");
    }
    let closed = client.call(Op::Close).unwrap();
    assert!(matches!(closed, Answer::Closed(_)), "{closed:?}");
    handle.join();
    assert_eq!(retired_before_open, Ok(()), "the pre-open wake was lost");
}

#[test]
fn refused_module_replies_settle_as_they_do_without_a_collection() {
    let scratch = Scratch::new("origin-module-replies");
    let mut seen = Vec::new();
    for (name, source) in [("plain", PLAIN), ("collection", SOURCE)] {
        let root = scratch.0.join(name);
        fs::create_dir(&root).unwrap();
        let app = fixture(&root, source);
        let session = root.join("session");
        let module = |_: &Path, _: Vec<u8>, hear: std::sync::Arc<dyn Fn(Heard) + Send + Sync>| {
            Ok(move |asked: Asked| {
                hear(Heard::Answered(Carried {
                    key: asked.key,
                    reply: Reply::Called(Ok(Value::Number(12.).to_bytes())),
                }));
            })
        };
        let started = if name == "collection" {
            let carriers =
                AppCarriers::with_module(built_carrier(), module).with_collection_module();
            start_app_verifying(&session, &app, Hosts::default(), carriers, None)
        } else {
            CarrierChannel::start_app_with(&session, &app, Hosts::default(), module)
        }
        .unwrap();
        let Started::New(handle) = started else {
            panic!("a new session");
        };
        let mut client = Client::connect(&session).unwrap();
        client.open("/").unwrap();
        shows(&client, "module-failed", "Module failed");
        let Answer::Calls(calls) = client.call(Op::Calls).unwrap() else {
            panic!("the session's calls");
        };
        assert_eq!(calls.len(), 1);
        let deliveries: Vec<_> = client
            .turns(0)
            .into_iter()
            .filter(|turn| turn.cause == Cause::Deliver(calls[0].ticket))
            .collect();
        assert_eq!(deliveries.len(), 1);
        let delivered = &deliveries[0];
        assert_eq!(delivered.verdict, Verdict::ReplyRefused);
        assert!(delivered.writes.is_empty(), "{:?}", delivered.writes);
        seen.push((calls[0].settled.clone(), delivered.verdict));
        if name == "collection" {
            shows(&client, "save", "Save");
        } else {
            assert!(!app.join(".exact/data").exists());
        }
        let closed = client.call(Op::Close).unwrap();
        assert!(matches!(closed, Answer::Closed(_)), "{closed:?}");
        handle.join();
    }
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn the_public_launcher_answers_an_app_module_call_and_saves_it_in_a_collection() {
    let scratch = Scratch::new("module-origin-launcher");
    let app = fixture(&scratch.0, SOURCE);
    let session = scratch.0.join("session");
    fs::create_dir(&session).unwrap();
    let Started::New(handle) =
        CarrierChannel::start_app_with(&session, &app, Hosts::default(), |_, _, hear| {
            Ok(move |asked: Asked| {
                assert_eq!(asked.source, "heading");
                hear(Heard::Answered(Carried {
                    key: asked.key,
                    reply: Reply::Called(Ok(Value::str("Module title").to_bytes())),
                }));
            })
        })
        .unwrap()
    else {
        panic!("a new session");
    };
    let mut client = Client::connect(&session).unwrap();
    client.open("/").unwrap();
    shows(&client, "heading", "Module title");
    shows(&client, "save", "Save");
    let answer = client
        .call(Op::Sync(Question::Find {
            test_id: "save".into(),
        }))
        .unwrap();
    let Answer::Answered(Answered::Node(Some(node))) = answer else {
        panic!("save button: {answer:?}");
    };
    let answer = client.call(Op::Input(Event::Press { node })).unwrap();
    assert!(matches!(answer, Answer::Verdict(Verdict::Accepted)));
    shows(&client, "notes", "Module title");
    exact_session::close(&session).unwrap();
    handle.join();
}

#[test]
fn a_collection_without_app_ts_opens_through_the_public_launcher() {
    let scratch = Scratch::new("process-origin");
    let source = r#"type Note = {
  id: string,
  title: string,
}
collection notes: Note key id origin:
  order (id)
component Notes:
  action save:
    write saved = notes.put(Note(id="first", title="Saved"))
  view:
    column:
      if current(notes):
        button "Save" press=save testId="save"
      list virtualized=true height=192 estimated-item-height=48 testId="notes":
        for n in notes:
          text n.title height=48
"#;
    let app = fixture(&scratch.0, source);
    fs::remove_file(app.join("app.ts")).unwrap();
    let session = scratch.0.join("session");
    let Started::New(handle) =
        CarrierChannel::start_app_with(&session, &app, Hosts::default(), |_, _, _| {
            Err::<fn(Asked), _>("a collection without app.ts cannot start a module".into())
        })
        .unwrap()
    else {
        panic!("a new session");
    };
    let mut client = Client::connect(&session).unwrap();
    client.open("/").unwrap();
    shows(&client, "save", "Save");
    let answer = client
        .call(Op::Sync(Question::Find {
            test_id: "save".into(),
        }))
        .unwrap();
    let Answer::Answered(Answered::Node(Some(node))) = answer else {
        panic!("save button: {answer:?}");
    };
    let answer = client.call(Op::Input(Event::Press { node })).unwrap();
    assert!(matches!(answer, Answer::Verdict(Verdict::Accepted)));
    shows(&client, "notes", "Saved");
    exact_session::close(&session).unwrap();
    handle.join();
}

#[test]
fn a_collection_process_refusal_leaves_the_writer_unopened() {
    let scratch = Scratch::new("refused-process-origin");
    let app = fixture(&scratch.0, SOURCE);
    fs::remove_file(app.join("app.ts")).unwrap();
    let session = scratch.0.join("session");
    let expected_app = app.canonicalize().unwrap();
    let process = Arc::new(move |app: &Path| -> Result<Starts, String> {
        assert_eq!(app, expected_app);
        Err("Repair the data crate's heading source.".into())
    });
    let carriers = AppCarriers::with_module(process, |_, _, _| -> Result<fn(Asked), String> {
        panic!("this app selects the process carrier")
    })
    .with_collection_module();
    let why = refused_start(
        &session,
        start_app_verifying(&session, &app, Hosts::default(), carriers, None),
    );
    assert_eq!(why, "Repair the data crate's heading source.");
    assert!(!app.join(".exact/data").exists());
}

#[test]
fn a_collection_process_launcher_can_supply_heading_without_a_data_crate() {
    let scratch = Scratch::new("supplied-process-origin");
    let app = fixture(&scratch.0, SOURCE);
    fs::remove_file(app.join("app.ts")).unwrap();
    assert!(!app.join("data").exists());
    let session = scratch.0.join("session");
    let reply =
        serde_json::to_string(&Reply::Called(Ok(Value::str("Process title").to_bytes()))).unwrap();
    let process = Arc::new(move |_: &Path| -> Result<Starts, String> {
        let reply = reply.clone();
        Ok(Box::new(move || {
            let mut command = Command::new("sh");
            command.args([
                "-c",
                r#"while IFS= read -r call; do
                  case "$call" in
                    '{"key":'*',"source":"heading","args":'*)
                      key=${call#'{"key":'}
                      printf 'exact-carrier {"key":%s,"reply":%s}\n' "${key%%,*}" "$1"
                      ;;
                    *) exit 1 ;;
                  esac
                done"#,
                "heading-carrier",
                &reply,
            ]);
            command
        }))
    });
    let Started::New(handle) =
        start_app_verifying(&session, &app, Hosts::default(), process, None).unwrap()
    else {
        panic!("a new session");
    };
    let mut client = Client::connect(&session).unwrap();
    client.open("/").unwrap();
    shows(&client, "heading", "Process title");
    shows(&client, "save", "Save");
    exact_session::close(&session).unwrap();
    handle.join();
}

#[test]
fn a_collection_without_a_data_crate_reports_the_built_in_launcher_refusal() {
    let scratch = Scratch::new("missing-process-origin");
    let app = fixture(&scratch.0, SOURCE);
    fs::remove_file(app.join("app.ts")).unwrap();
    let session = scratch.0.join("session");
    let started = start_app_verifying(&session, &app, Hosts::default(), built_carrier(), None);
    let why = refused_start(&session, started);
    assert!(why.contains("data/Cargo.toml"), "{why}");
    assert!(why.contains("a Cargo package at `data/`"), "{why}");
    assert!(!app.join(".exact/data").exists());
}

#[test]
fn a_collection_manifest_mismatch_refuses_before_the_process_factory() {
    manifest_mismatch("process-mismatch", false);
}

#[test]
fn a_collection_manifest_mismatch_refuses_before_the_module_factory() {
    manifest_mismatch("module-mismatch", true);
}

fn manifest_mismatch(name: &str, module: bool) {
    let scratch = Scratch::new(name);
    let app = fixture(&scratch.0, SOURCE);
    fs::create_dir(app.join(".shells")).unwrap();
    fs::write(
        app.join(".shells/app.json"),
        r#"{"app":{"id":"test.origin.compiled","name":"Origin Module"}}"#,
    )
    .unwrap();
    stamp(&app);
    if !module {
        fs::remove_file(app.join("app.ts")).unwrap();
        fs::create_dir(app.join("data")).unwrap();
        fs::write(app.join("data/Cargo.toml"), "").unwrap();
    }
    let process = Arc::new(|app: &Path| -> Result<Starts, String> {
        fs::create_dir_all(app.join(".exact/carrier")).unwrap();
        Err("the process factory ran before validating the app id".into())
    });
    let carriers = AppCarriers::with_module(process, |_, _, _| {
        Err::<fn(Asked), _>("the module factory ran before validating the app id".into())
    })
    .with_collection_module();
    let session = scratch.0.join("session");
    let why = refused_start(
        &session,
        start_app_verifying(&session, &app, Hosts::default(), carriers, None),
    );
    assert!(why.contains("test.origin.module"), "{why}");
    assert!(why.contains("test.origin.compiled"), "{why}");
    assert!(why.contains(".shells/app.json"), "{why}");
    assert!(!app.join(".exact/carrier").exists());
    assert!(!app.join(".exact/data").exists());
}

fn stamp(app: &Path) {
    let digest = contract::plan_digest(&fs::read(app.join("app.json")).unwrap());
    fs::write(app.join(".shells/app-source.sha256"), digest).unwrap();
}

fn refused_start(session: &Path, started: Result<Started, String>) -> String {
    match started {
        Err(why) => {
            assert!(Client::connect(session).is_err());
            why
        }
        Ok(Started::New(handle)) => {
            exact_session::close(session).unwrap();
            handle.join();
            panic!("the refusal opened a session");
        }
        Ok(Started::Attached) => panic!("a fresh directory attached to a session"),
    }
}
