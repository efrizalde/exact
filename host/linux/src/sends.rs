//! UI-owned HTTP submissions and crash notices (LLP 1231.000 D16).
use crate::{reads, Http, HttpAnswer};
use exact_core_engine::{Capability, HttpOwner};
use exact_engine_api::{Reply, Ticket, Work};
use exact_linux_api::{http_origin, read_url, Raster};
use exact_plan::Plan;
use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
use exact_store_sqlite::{Sqlite, SqliteDirectory};
use futures_channel::mpsc::UnboundedSender;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::mpsc,
    thread,
};

const KEY: &[u8] = b"form-notice";

pub(crate) struct Notice {
    pub detail: String,
    pub acknowledge: mpsc::Sender<()>,
}

type Request = (Work<Capability>, HttpAnswer);

pub(crate) struct Sends {
    reads: reads::Reads,
    sources: HashMap<String, (String, String)>,
    queue: VecDeque<Request>,
    active: Option<(Ticket, thread::JoinHandle<bool>)>,
    notices: UnboundedSender<Notice>,
    acknowledgement: Option<mpsc::Receiver<()>>,
    db: Sqlite,
    sequence: u64,
    blocked: bool,
}

fn valid(work: &Work<Capability>) -> bool {
    let mut accept = false;
    let mut content = false;
    for (key, value) in &work.headers {
        let flag = if key.eq_ignore_ascii_case("accept") {
            &mut accept
        } else if key.eq_ignore_ascii_case("content-type") {
            &mut content
        } else {
            return false;
        };
        if *flag || value != "application/json" {
            return false;
        }
        *flag = true;
    }
    accept
        && content == !work.body.is_empty()
        && work.body.len() <= 1024 * 1024
        && work.url.len() <= 8192
        && read_url(&work.url)
}

impl Sends {
    pub(crate) fn open(
        path: &Path,
        plan: &Plan,
        notices: UnboundedSender<Notice>,
    ) -> Result<Self, String> {
        let mut sources = HashMap::new();
        for fetch in &plan.fetches {
            let name = plan.str(plan.sources[fetch.source.0 as usize].name);
            let origin = http_origin(plan.str(fetch.url)).ok_or("missing submission origin")?;
            sources.insert(
                name.to_owned(),
                (plan.str(fetch.method).to_owned(), origin.to_owned()),
            );
        }
        let db = SqliteDirectory.open(path, 1).map_err(|e| e.to_string())?;
        let mut sends = Self {
            reads: reads::Reads::open()?,
            sources,
            queue: VecDeque::new(),
            active: None,
            notices,
            acknowledgement: None,
            db,
            sequence: 0,
            blocked: false,
        };
        if let Some(last) = sends.record()? {
            sends.sequence = last["sequence"]
                .as_u64()
                .ok_or("invalid submission number")?;
            if last["format"] != 1 {
                return Err("incompatible submission notice".into());
            }
            if last["pending"]
                .as_bool()
                .ok_or("invalid submission state")?
            {
                sends.warn(&last)?;
            }
        }
        Ok(sends)
    }

    fn record(&self) -> Result<Option<Value>, String> {
        self.db
            .get(KEY)
            .map_err(|e| e.to_string())?
            .map(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
            .transpose()
    }

    fn store(&mut self, record: &Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
        let batch = Batch::new([Operation::Put(KEY.into(), bytes)]).map_err(|e| e.to_string())?;
        self.db
            .commit(&batch, Durability::Strict)
            .map_err(|e| e.to_string())
    }

    fn clear(&mut self) -> Result<(), String> {
        let mut record = self.record()?.ok_or("missing submission notice")?;
        record["pending"] = false.into();
        self.store(&record)
    }

    fn warn(&mut self, record: &Value) -> Result<(), String> {
        let source = record["source"]
            .as_str()
            .ok_or("missing submission source")?;
        let origin = record["origin"]
            .as_str()
            .ok_or("missing submission origin")?;
        let method = record["method"]
            .as_str()
            .ok_or("missing submission method")?;
        let detail = format!(
            "{source} ({method} to {origin}, attempt {}) may already have taken effect. Check with the service before submitting again. Nothing will be retried automatically.",
            self.sequence
        );
        let (acknowledge, receiver) = mpsc::channel();
        self.acknowledgement = Some(receiver);
        self.notices
            .unbounded_send(Notice {
                detail,
                acknowledge,
            })
            .map_err(|e| e.to_string())
    }

    fn acknowledge(&mut self) {
        if self
            .acknowledgement
            .as_ref()
            .is_some_and(|rx| rx.try_recv().is_ok())
        {
            self.acknowledgement = None;
            self.blocked |= self.clear().is_err();
        }
    }

    fn start(&mut self, source: &str, work: Work<Capability>, answer: HttpAnswer) {
        let Some(sequence) = self.sequence.checked_add(1) else {
            return answer.give(reads::refused("submission sequence exhausted"));
        };
        let marker = json!({"format":1, "sequence":sequence, "pending":true, "source": source,
            "method":work.method, "origin":http_origin(&work.url)});
        if self.store(&marker).is_err() {
            self.blocked = true;
            return answer.give(reads::refused("could not record submission"));
        }
        self.sequence = sequence;
        let ticket = work.capability.ticket();
        // No pool reuse on the write path. A new connection makes one attempt.
        let result = thread::Builder::new()
            .name("exact-submit".into())
            .spawn(move || {
                let result = reads::send(&reads::agent(), &work.method, &work.url, &work.body);
                let uncertain = match &result {
                    Ok(Reply::Response { status, .. }) => {
                        !matches!(status, 200..=299 | 400..=407 | 409..=499)
                    }
                    Err(
                        ureq::Error::BadUri(_)
                        | ureq::Error::Http(_)
                        | ureq::Error::HostNotFound
                        | ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect),
                    ) => false,
                    Err(ureq::Error::Io(e))
                        if e.kind() == std::io::ErrorKind::ConnectionRefused =>
                    {
                        false
                    }
                    _ => true,
                };
                answer.give(result.unwrap_or_else(reads::failure));
                uncertain
            });
        match result {
            Ok(thread) => self.active = Some((ticket, thread)),
            Err(_) => self.blocked |= self.clear().is_err(),
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        let Some((_, thread)) = self.active.take() else {
            return Ok(());
        };
        if thread.join().unwrap_or(true) {
            self.warn(&self.record()?.ok_or("missing submission notice")?)
        } else {
            self.clear()
        }
    }
}

impl Drop for Sends {
    fn drop(&mut self) {
        let _ = self.finish();
        self.acknowledge();
    }
}

impl Http for Sends {
    fn image(&self, url: String, answer: Box<dyn FnOnce(Option<Raster>) + Send>) -> bool {
        self.reads.image(url, answer)
    }

    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        if self.queue.len() >= 32 || !valid(work) {
            return answer.give(reads::refused(
                "request outside the Linux submission budget",
            ));
        }
        self.queue.push_back((work.clone(), answer));
    }

    fn finished(&mut self, cap: &Capability) {
        if self
            .active
            .as_ref()
            .is_some_and(|(id, _)| *id == cap.ticket())
        {
            self.blocked |= self.finish().is_err();
        }
    }

    fn dispatch<'a>(&mut self, live: &dyn Fn(&Capability) -> Option<HttpOwner<'a>>) {
        let warned = self.acknowledgement.is_some();
        self.acknowledge();
        for _ in 0..self.queue.len() {
            let (work, answer) = self.queue.pop_front().unwrap();
            let Some(owner) = live(&work.capability) else {
                continue;
            };
            let (name, write) = match owner {
                HttpOwner::Resource(name) => (name, false),
                HttpOwner::Mutation(name) => (name, true),
            };
            if !self.sources.get(name).is_some_and(|(method, origin)| {
                method == &work.method && http_origin(&work.url) == Some(origin)
            }) {
                answer.give(reads::refused("unbound HTTP source"));
            } else if !write && work.method == "GET" {
                self.reads.submit(&work, answer);
            } else if !write && work.method == "POST" && work.cacheable {
                self.reads.query(work.url, work.body, answer);
            } else if !write || !matches!(work.method.as_str(), "POST" | "PATCH") || work.cacheable
            {
                answer.give(reads::refused("unsupported HTTP effect"));
            } else if self.blocked || warned {
                answer.give(reads::refused("verify the previous submission first"));
            } else if self.active.is_some() {
                self.queue.push_back((work, answer));
            } else {
                self.start(name, work, answer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Host;
    use rustix::event::{poll, PollFd, PollFlags};
    use std::{
        io::{BufRead, BufReader, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };

    const LIMIT: Duration = Duration::from_secs(4);

    fn receive(server: &TcpListener, path: &str) -> TcpStream {
        let mut events = [PollFd::new(server, PollFlags::IN)];
        assert_eq!(
            poll(
                &mut events,
                Some(&rustix::time::Timespec {
                    tv_sec: LIMIT.as_secs() as i64,
                    tv_nsec: 0
                })
            )
            .unwrap(),
            1
        );
        let (stream, _) = server.accept().unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let mut lines = BufReader::new(&stream).lines();
        let line = lines.next().unwrap().unwrap();
        assert_eq!(line, format!("POST /{path} HTTP/1.1"));
        while !lines.next().unwrap().unwrap().is_empty() {}
        stream
    }

    #[test]
    fn seeded_submission_rechecks_the_lease_after_a_held_send() {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let plan = contract::compile(&format!(
            r#"source change(id: number) -> number:
  url "http://{}/{{id}}"
  method "POST"

component App:
  state id = 0
  mutation saved as shape number
  action save:
    let next = id + 1
    id = next
    send saved = change(next)
  view:
    column:
      button "Save" press=save testId="save"
      text `${{match saved {{ case some(n) => n, case none => 0 }}}}` testId="status"
"#,
            server.local_addr().unwrap()
        ))
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let (tx, mut notices) = futures_channel::mpsc::unbounded();
        let sends = Sends::open(root.path(), &plan, tx.clone()).unwrap();
        assert!(Sends::open(root.path(), &plan, tx).is_err());
        let mut host: Host<(), Sends> = Host::boot(plan, "/", (), sends, (400, 480)).unwrap();
        let save = |host: &mut Host<(), Sends>| {
            host.frame().unwrap();
            host.press(host.find("save").unwrap()).unwrap();
        };
        save(&mut host);
        let mut first = receive(&server, "1");
        save(&mut host);
        save(&mut host);
        let (tx, rx) = mpsc::channel();
        host.wake_with(Box::new(move || {
            let _ = tx.send(());
        }));
        first
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n1")
            .unwrap();
        rx.recv_timeout(LIMIT).unwrap();
        host.settle().unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("status").as_deref(), Some("0"));
        let mut third = receive(&server, "3");
        save(&mut host);
        third
            .write_all(b"HTTP/1.1 504 Gateway Timeout\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let deadline = std::time::Instant::now() + LIMIT;
        let notice = loop {
            host.settle().unwrap();
            if let Ok(notice) = notices.try_recv() {
                break notice;
            }
            rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
        };
        assert!(notice.detail.contains("change"));
        notice.acknowledge.send(()).unwrap();
        host.settle().unwrap();
        save(&mut host);
        let mut fifth = receive(&server, "5");
        fifth
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n5")
            .unwrap();
        let deadline = std::time::Instant::now() + LIMIT;
        loop {
            host.settle().unwrap();
            host.frame().unwrap();
            if host.text("status").as_deref() == Some("5") {
                break;
            }
            rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
        }
    }
}
