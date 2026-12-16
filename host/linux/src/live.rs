//! Per-session live Rust queries (LLP 1231.000 D28).
use crate::{Answer, Calls};
use exact_engine_api::{CallFailure, Reply};
use exact_engine_carrier::{Asked, Carrier, Heard};
use exact_plan::Value;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_LINE: u64 = 16 << 20;
const MAX_ARGS: usize = 256 << 10;
const MAX_QUEUE: usize = 32;
const DEADLINE: Duration = Duration::from_secs(8);
const DRAIN: Duration = Duration::from_millis(150);
const CLOSING: Duration = Duration::from_millis(20);

struct Request {
    call: Asked,
    answer: Answer,
}

#[derive(Default)]
struct Queue {
    requests: Mutex<Option<VecDeque<Request>>>,
    wake: Condvar,
}

pub struct Queries(Arc<Queue>);

impl Queries {
    pub fn start(file: PathBuf) -> Result<(Self, thread::JoinHandle<()>), String> {
        let queue = Arc::new(Queue {
            requests: Mutex::new(Some(VecDeque::new())),
            ..Default::default()
        });
        let owner = queue.clone();
        let supervisor = thread::Builder::new()
            .name("exact-queries".into())
            .spawn(move || supervise(&file, owner))
            .map_err(|e| e.to_string())?;
        Ok((Self(queue), supervisor))
    }
}

impl Drop for Queries {
    fn drop(&mut self) {
        self.0.requests.lock().unwrap().take();
        self.0.wake.notify_one();
    }
}

impl Calls for Queries {
    fn cancellable() -> bool {
        true
    }

    fn cancel(&mut self, key: u64) {
        if let Some(queue) = self.0.requests.lock().unwrap().as_mut() {
            queue.retain(|r| r.call.key != key);
        }
    }

    fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
        let mut bytes = exact_plan::bytes::Writer::default();
        Value::List(args.to_vec().into()).encode(&mut bytes);
        let call = Asked {
            key: answer.key(),
            source: source.to_owned(),
            args: bytes.into_vec(),
        };
        if call.args.len() + source.len() > MAX_ARGS {
            return answer.give(Err("Linux query arguments exceed 256 KiB".into()));
        }
        let mut guard = self.0.requests.lock().unwrap();
        let Some(queue) = guard.as_mut().filter(|q| q.len() < MAX_QUEUE) else {
            return answer.give(Err("Linux query queue is full or closed".into()));
        };
        queue.push_back(Request { call, answer });
        self.0.wake.notify_one();
    }
}

impl Queue {
    fn next(&self) -> Option<Request> {
        let mut guard = self.requests.lock().unwrap();
        loop {
            if let Some(request) = guard.as_mut()?.pop_front() {
                return Some(request);
            }
            guard = self.wake.wait(guard).unwrap();
        }
    }
}

struct Generation {
    child: Carrier,
    events: Receiver<Heard>,
}

impl Generation {
    fn start(file: &Path) -> Result<Self, String> {
        let (send, events) = mpsc::sync_channel(2);
        let child = Carrier::start_bounded(Command::new(file), MAX_LINE, move |msg| {
            let _ = send.send(msg);
        })?;
        Ok(Self { child, events })
    }

    // The data instance is serial. Only the current request can have
    // reached it. A new child always gets a new reply channel.
    fn answer(
        &mut self,
        call: &Asked,
        owner: &Queue,
    ) -> Result<(Result<Vec<u8>, CallFailure>, bool), String> {
        self.child.ask(call)?;
        let mut until = Instant::now() + DEADLINE;
        let mut draining = false;
        loop {
            if owner.requests.lock().unwrap().is_none() {
                return Err("window closed".into());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("Linux query worker timed out".into());
            }
            match self.events.recv_timeout(left.min(CLOSING)) {
                Ok(Heard::Answered(result)) if result.key == call.key => {
                    let Reply::Called(reply) = result.reply else {
                        return Err("expected a query reply".into());
                    };
                    return Ok((reply, draining));
                }
                Ok(Heard::Answered(_)) => return Err("unexpected Linux query key".into()),
                Ok(Heard::WriteFailed(_)) => {
                    self.child.interrupt();
                    until = until.min(Instant::now() + DRAIN);
                    draining = true;
                }
                Ok(Heard::Ended(why)) => return Err(why),
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Linux query worker stopped".into())
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn supervise(file: &Path, owner: Arc<Queue>) {
    let mut generation = None::<Generation>;
    let mut starts = VecDeque::new();
    while let Some(Request { call, answer }) = owner.next() {
        if generation
            .as_ref()
            .is_some_and(|g| !matches!(g.events.try_recv(), Err(mpsc::TryRecvError::Empty)))
        {
            generation = None;
        }
        if generation.is_none() {
            let now = Instant::now();
            starts.retain(|&start| now.duration_since(start) < Duration::from_secs(10));
            if starts.len() >= 3 {
                answer.give(Err("Linux query worker restarted too often".into()));
                continue;
            }
            starts.push_back(now);
            match Generation::start(file) {
                Ok(g) => generation = Some(g),
                Err(reason) => {
                    answer.give(Err(reason));
                    continue;
                }
            }
        }
        match generation.as_mut().unwrap().answer(&call, &owner) {
            Ok((reply, drained)) => {
                answer.complete(reply);
                if drained {
                    generation = None
                }
            }
            Err(why) => {
                answer.give(Err(format!("{}: {why}", call.source)));
                generation = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::{Mail, Mailbox};
    use exact_engine_carrier::Answered;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn seeded_worker_rejects_a_duplicate_and_recovers_after_eof() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("serve");
        let line = |key| {
            let result = Answered {
                key,
                reply: Reply::Called(Ok(vec![key as u8])),
            };
            serde_json::to_string(&result).unwrap()
        };
        let script = format!(
            r#"#!/bin/sh
while read -r call; do
    case "$call" in
        *'"key":1,'*|*'"key":2,'*) echo 'exact-carrier {}' ;;
        *'"key":3,'*) exit 1 ;;
        *'"key":4,'*) echo 'exact-carrier {}' ;;
        *) exit 2 ;;
    esac
done
"#,
            line(1),
            line(4)
        );
        std::fs::write(&file, script).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (mut worker, supervisor) = Queries::start(file).unwrap();
        let mailbox = Arc::new(Mailbox::default());
        let (send, hear) = mpsc::channel();
        mailbox.wake_with(Box::new(move || send.send(()).unwrap()));
        for key in 1..=4 {
            worker.call("test", &[], Answer::to(key, mailbox.clone()));
            hear.recv_timeout(Duration::from_secs(3)).expect("answer");
            let mail = mailbox.take();
            let [Mail::Called(returned, reply)] = mail.as_slice() else {
                panic!("expected a single reply");
            };
            assert_eq!(*returned, key);
            match key {
                2 => assert!(reply.as_ref().unwrap_err().message.contains("unexpected")),
                3 => assert!(reply.as_ref().unwrap_err().message.contains("closed")),
                _ => assert_eq!(reply.as_ref().unwrap(), &[key as u8]),
            }
        }
        drop(worker);
        supervisor.join().unwrap();
        assert!(mailbox.take().is_empty());
    }
}
