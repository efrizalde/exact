//! The bundled Notes Assistant service has one private connection per window.
use super::frames::{read_frame, write_frame};
use exact_core_engine::{Capability, HttpOwner};
use exact_core_plan::remote::Site;
use exact_engine_api::{Reply, Ticket, Work};
use exact_linux::{desktop::regions::Registry, Http, HttpAnswer};
use exact_sdui_server::assistant;
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    sync::{mpsc, Arc, Mutex},
    thread,
};

pub(super) struct Service {
    pub sites: Vec<Site>,
    pub dir: std::path::PathBuf,
    warning: super::applications::Warning,
    pub receipts: Arc<Mutex<Receipts>>,
    pending: VecDeque<(Work<Capability>, HttpAnswer)>,
    active: Option<Ticket>,
    tx: mpsc::SyncSender<Job>,
}

pub(super) type Frame = (u64, Arc<[u8]>);
#[derive(Default)]
pub(super) struct Receipts {
    screens: VecDeque<Frame>,
    pub loan: Option<Frame>,
}

impl Receipts {
    /// A resource can name only a response issued by its own service.
    pub(super) fn record(&mut self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
        let last = self.screens.back().map_or(0, |(n, _)| *n);
        let id = last.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
        self.screens.push_back((id, bytes.into()));
        if self.screens.len() > 4 {
            self.screens.pop_front();
        }
        Ok(format!("\"{id}\"").into_bytes())
    }

    pub(super) fn lookup(&self, handle: Option<&str>) -> Option<Frame> {
        let id = handle?.parse::<u64>().ok()?;
        self.screens.iter().find(|(r, _)| *r == id).cloned()
    }
}

#[repr(u8)]
enum Request {
    Recent,
    Pinned,
    Messages,
    Saved,
    Submit,
}
struct Job {
    request: Request,
    body: Vec<u8>,
    reply: HttpAnswer,
}

impl Service {
    pub fn start(
        sites: Vec<Site>,
        dir: std::path::PathBuf,
        warning: super::applications::Warning,
    ) -> (Self, thread::JoinHandle<io::Result<()>>) {
        let (tx, rx) = mpsc::sync_channel(1);
        let receipts = Arc::new(Mutex::new(Receipts::default()));
        let cache = receipts.clone();
        let fail = warning.clone();
        let worker = thread::spawn(move || drive(rx, cache).inspect_err(|_| fail.show()));
        (
            Self {
                sites,
                dir,
                warning,
                receipts,
                pending: VecDeque::new(),
                active: None,
                tx,
            },
            worker,
        )
    }
}

impl Http for Service {
    fn regions(&self) -> Option<&dyn Registry> {
        Some(self)
    }
    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        if self.pending.len() < 8 {
            self.pending.push_back((work.clone(), answer));
        } else {
            self.warning.show()
        }
    }
    fn finished(&mut self, cap: &Capability) {
        if self.active == Some(cap.ticket()) {
            self.active = None;
        }
    }
    fn dispatch<'a>(&mut self, live: &dyn Fn(&Capability) -> Option<HttpOwner<'a>>) {
        while self.active.is_none() {
            let Some((work, reply)) = self.pending.pop_front() else {
                break;
            };
            let Some(request) = live(&work.capability).and_then(|owner| classify(owner, &work))
            else {
                continue;
            };
            if self
                .tx
                .try_send(Job {
                    request,
                    body: work.body,
                    reply,
                })
                .is_ok()
            {
                self.active = Some(work.capability.ticket());
            } else {
                self.warning.show()
            }
        }
    }
}

pub(super) fn answer(body: Vec<u8>) -> Reply {
    Reply::Response {
        status: 200,
        headers: vec![],
        body,
    }
}

fn classify(owner: HttpOwner<'_>, work: &Work<Capability>) -> Option<Request> {
    match (owner, work.method.as_str(), work.url.as_str()) {
        (
            HttpOwner::Resource("assistantFeed"),
            "GET",
            "https://notes.example/screens/assistant?tab=recent",
        ) => Some(Request::Recent),
        (
            HttpOwner::Resource("assistantFeed"),
            "GET",
            "https://notes.example/screens/assistant?tab=pinned",
        ) => Some(Request::Pinned),
        (
            HttpOwner::Resource("assistantMessages"),
            "GET",
            "https://notes.example/assistant/messages?tab=recent",
        ) => Some(Request::Messages),
        (
            HttpOwner::Resource("assistantMessages"),
            "GET",
            "https://notes.example/assistant/messages?tab=pinned",
        ) => Some(Request::Saved),
        (HttpOwner::Mutation("sendPrompt"), "POST", "https://notes.example/assistant/prompt")
            if work.body.len() <= 65536 =>
        {
            Some(Request::Submit)
        }
        _ => None,
    }
}

fn drive(rx: mpsc::Receiver<Job>, cache: Arc<Mutex<Receipts>>) -> io::Result<()> {
    super::frames::connected("--assistant-service", |mut tx, mut input| {
        let loan = read_frame(&mut input)?;
        cache.lock().unwrap().loan = Some((1, loan.into()));
        for job in rx {
            let screen = matches!(job.request, Request::Recent | Request::Pinned);
            let submit = matches!(job.request, Request::Submit);
            tx.write_all(&[job.request as u8])?;
            if submit {
                write_frame(&mut tx, &job.body)?;
            }
            tx.flush()?;
            let bytes = read_frame(&mut input)?;
            let body = if screen {
                cache.lock().unwrap().record(bytes)?
            } else {
                bytes
            };
            job.reply.give(answer(body));
        }
        Ok(())
    })
}

pub(super) fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    write_frame(&mut out, &assistant::mortgage())?;
    out.flush()?;
    let mut tag = [0u8];
    let mut version = 1u32;
    while input.read(&mut tag)? != 0 {
        let body=match tag[0] {
            0=>assistant::stream("Recent",version),
            1=>assistant::stream("Pinned",version),
            2=>br#"[{"id":"calculator","role":"assistant","body":"Mortgage estimate","hasWidget":true}]"#.to_vec(),
            3=>br#"[{"id":"saved","role":"assistant","body":"No pinned messages","hasWidget":false}]"#.to_vec(),
            4=>{
                let request=read_frame(&mut input)?;
                let data:serde_json::Value=serde_json::from_slice(&request)?;
                data["prompt"].as_str().filter(|p|!p.is_empty()).ok_or(io::ErrorKind::InvalidData)?;
                version=version.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
                format!(r#"{{"id":"p{version}","status":"sent"}}"#).into_bytes()
            }
            _=>return Err(io::ErrorKind::InvalidInput.into())
        };
        write_frame(&mut out, &body)?;
        out.flush()?;
    }
    Ok(())
}
