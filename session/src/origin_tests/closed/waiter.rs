//! A client waiting on a handle is answered `Closed` before the end's wait, as it was before
//! the end could wait: the handles are let go with the inbox, before the engine's end.

use super::*;

/// How long the verify runs on after the close is sent: the close reaches the session's
/// thread first, so the verify ends while the close joins it.
const RUNS_ON: Duration = Duration::from_millis(500);

/// One shown add held at the door and a client waiting on a verify the session runs. The
/// close arrives while the verify runs, joins it, and the waiter is answered `Closed`. On
/// that answer the waiter's thread lets the door hold nothing more: the end, waiting for
/// the held edit, has its commit before its wait runs out only if the waiter was answered
/// before the end. The edit is saved, and the end did not wait out its wait.
#[test]
fn a_client_waiting_on_a_handle_is_answered_before_the_end() {
    let (go, release) = mpsc::channel::<()>();
    let release = Mutex::new(release);
    let verifier: crate::Verifier = Arc::new(move |_: &Path, _| {
        let _ = release.lock().unwrap().recv();
        api::OpenVerdict {
            result: serde_json::json!({}),
            text: String::new(),
            findings: vec![],
        }
    });
    let data = tempfile::tempdir().unwrap();
    let path = data.path().canonicalize().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("s");
    let session = served_with(&app(), &dir, &path, scratch, LONG, Some(verifier));
    let verify = Op::StartVerify(Default::default());
    let Ok(Answer::Handle(handle)) = session.client.call(verify) else {
        panic!("the verify starts");
    };
    let waiter = Client::connect(&dir).unwrap();
    let gate = session.gate.clone();
    let waiting = std::thread::spawn(move || {
        let within_ms = BOUND.as_millis() as u64;
        let answer = waiter.call(Op::WaitHandle {
            handle: handle.handle,
            within_ms,
        });
        let at = Instant::now();
        gate.release_all();
        (answer.map(drop).map_err(|r| r.code), at)
    });
    session.gate.hold();
    session.add("only");
    assert_eq!(session.gate.holding(), 1, "the add's edit is held");
    let gate = session.gate.clone();
    let closing = std::thread::spawn(move || session.close());
    std::thread::sleep(RUNS_ON);
    go.send(()).unwrap();
    let (count, took, waited) = closing.join().unwrap();
    let (answer, at) = waiting.join().unwrap();
    let began = gate.closing.lock().unwrap().began;
    let after = began.map(|b| at.saturating_duration_since(b));
    println!(
        "waiter: {answer:?}, {after:?} after the end began; unsaved {count:?}, close took \
         {took:?}, end waited {waited:?}"
    );
    assert_eq!(
        answer,
        Err(api::Code::Closed),
        "the waiter is answered Closed"
    );
    assert_eq!(count, Some(0), "the waiter's answer let the edit through");
    let waited = waited.expect("the end waited").wait;
    assert!(
        waited < LONG,
        "the end did not wait out its wait: {waited:?}"
    );
    assert_eq!(relaunched(&path), ["only"]);
}
