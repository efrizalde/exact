use super::*;
use std::time::Duration;

#[test]
fn seeded_account_script_discards_a_stalled_login_and_coalesces_waiting_logins() {
    let (input, events) = mpsc::channel();
    let (entered, seen) = mpsc::channel();
    let (allow, gate) = mpsc::channel();
    let (done, finished) = mpsc::channel();
    let limit = Duration::from_secs(8);
    let mut calls = AccountCalls::spawn(move |batch| {
        let request = batch.requests.recv_timeout(limit).unwrap();
        entered
            .send((thread::current().id(), request.source))
            .unwrap();
        gate.recv_timeout(limit).unwrap();
        request.answer.give(Ok(Value::Bool(true)));
        done.send(()).unwrap();
    })
    .unwrap();
    let request = |capability: u64| Call {
        capability,
        target: "preview".into(),
        source: format!("request{capability}"),
        args: Vec::new(),
    };
    calls.dispatch(1, vec![request(1)], &input);
    let (worker, source) = seen.recv_timeout(limit).unwrap();
    assert_eq!(source, "request1");
    // Leave one call in flight and fill the previous login's waiting queue.
    calls.dispatch(1, (2..=129).map(request).collect(), &input);
    calls.dispatch(2, vec![], &input);
    assert!(calls.active.is_none());
    for generation in 3..=12 {
        calls.dispatch(generation, vec![request(1000 + generation)], &input);
    }
    allow.send(()).unwrap();
    finished.recv_timeout(limit).unwrap();
    assert_eq!(
        seen.recv_timeout(limit).unwrap(),
        (worker, "request1012".into())
    );
    assert!(
        events.try_recv().is_err(),
        "a retired login woke the session"
    );
    calls.drain(|_, _| panic!("a retired login delivered a result"));
    allow.send(()).unwrap();
    finished.recv_timeout(limit).unwrap();
    assert!(matches!(events.try_recv(), Ok(Action::Wake)));
    let mut delivered = vec![];
    calls.drain(|capability, reply| {
        assert!(matches!(reply, Reply::Called(Ok(_))));
        delivered.push(capability);
    });
    assert_eq!(delivered, [1012]);
    calls.drain(|_, _| panic!("one invocation delivered twice"));
}
