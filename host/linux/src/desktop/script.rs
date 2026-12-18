//! Run one application worker per window, off both GTK and the engine thread.
use super::*;
use crate::{Answer, Calls};
use exact_plan::{Plan, Value};
use std::sync::{mpsc::SyncSender, Arc};

const QUEUE_CAPACITY: usize = 128;

struct Request {
    source: String,
    args: Vec<u8>,
    answer: Answer,
}

impl Request {
    fn invoke(self, app: &mut api::script::IbexAppCarrier) {
        let reply = app
            .invoke_bytes(&self.source, &self.args)
            .map(|(bytes, _)| bytes)
            .map_err(|e| e.to_call_failure(&self.source));
        self.answer.complete(reply);
    }
}

pub(super) type Store = Box<dyn FnMut(&str, &[u8]) -> exact_engine_api::Reply + Send>;

pub(super) struct Worker<const DURABLE: bool> {
    send: Option<SyncSender<Request>>,
    thread: Option<thread::JoinHandle<()>>,
    _owner: Arc<()>,
}

impl<const DURABLE: bool> Worker<DURABLE> {
    pub(super) fn open(
        plan: Plan,
        module: Vec<u8>,
        mut native: Option<(Vec<String>, Store)>,
    ) -> Result<Self, String> {
        let (send, recv) = mpsc::sync_channel::<Request>(QUEUE_CAPACITY);
        let (ready, started) = mpsc::sync_channel(1);
        let owner = Arc::new(());
        let window = Arc::downgrade(&owner);
        let thread = std::thread::Builder::new()
            .name("exact-app".into())
            .spawn(move || {
                let opened =
                    api::script::IbexAppCarrier::from_plan(plan, module, Default::default());
                let _ = ready.send(opened.as_ref().map(|_| ()).map_err(Clone::clone));
                let Ok(mut app) = opened else { return };
                for request in recv {
                    if !DURABLE && window.upgrade().is_none() {
                        break;
                    }
                    if let Some((_, store)) = native
                        .as_mut()
                        .filter(|(sources, _)| sources.contains(&request.source))
                    {
                        match store(&request.source, &request.args) {
                            exact_engine_api::Reply::Called(result) => {
                                request.answer.complete(result)
                            }
                            _ => request
                                .answer
                                .give(Err("Unexpected native document reply".into())),
                        }
                        continue;
                    }
                    request.invoke(&mut app);
                }
            })
            .map_err(|e| e.to_string())?;
        started
            .recv()
            .map_err(|_| "The app.ts worker stopped before startup")??;
        Ok(Self {
            send: Some(send),
            thread: DURABLE.then_some(thread),
            _owner: owner,
        })
    }
}

impl<const DURABLE: bool> Drop for Worker<DURABLE> {
    fn drop(&mut self) {
        self.send.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl<const DURABLE: bool> Calls for Worker<DURABLE> {
    fn durable() -> bool {
        DURABLE
    }

    fn call(&mut self, source: &str, arguments: &[Value], answer: Answer) {
        let mut writer = exact_plan::bytes::Writer::default();
        Value::List(arguments.to_vec().into()).encode(&mut writer);
        self.enqueue(Request {
            source: source.into(),
            args: writer.into_vec(),
            answer,
        });
    }
}

impl<const DURABLE: bool> Worker<DURABLE> {
    fn enqueue(&self, request: Request) {
        let queue = self.send.as_ref().unwrap();
        let failed = match queue.try_send(request) {
            Ok(()) => return,
            // Backpressure belongs on the engine thread. A burst of typing
            // must not evict the most recent checkpoint.
            Err(mpsc::TrySendError::Full(request)) if DURABLE => match queue.send(request) {
                Ok(()) => return,
                Err(error) => error.0,
            },
            Err(mpsc::TrySendError::Full(request) | mpsc::TrySendError::Disconnected(request)) => {
                request
            }
        };
        failed
            .answer
            .give(Err("The application worker is busy or unavailable".into()));
    }
}

pub fn run<const MOTION: bool>() -> Result<(), String> {
    let provider = api::MotionWindow::Script.presenter(MOTION);
    let Some((bundle, dev, entry)) = entry::package_for::<MOTION>(provider)? else {
        return Ok(());
    };
    let (mut app, plan) =
        bundle.decode(|data| api::script::decode_window::<MOTION>(data, provider))?;
    if dev && !app.dev {
        return Err("Use a development build for --dev".into());
    }
    entry.check(&plan)?;
    let Some(api::Payload::Script(module)) = app.payload.take() else {
        return Err("Missing app.ts module".into());
    };
    windows::run::<MOTION, _>(app, plan, entry, dev, move |plan| {
        Worker::<false>::open(plan.clone(), module.clone(), None)
    })
}

#[cfg(feature = "origin")]
pub(super) struct CollectionCalls<C> {
    worker: Worker<false>,
    replies: Arc<crate::answer::Mailbox>,
    pending: HashMap<u64, C>,
    next: u64,
}

#[cfg(feature = "origin")]
impl<C> CollectionCalls<C> {
    pub(super) fn open(
        plan: &Plan,
        module: Vec<u8>,
        input: Sender<Action>,
    ) -> Result<Self, String> {
        Ok(Self::attach(
            Worker::open(plan.clone(), module, None)?,
            input,
        ))
    }

    fn attach(worker: Worker<false>, input: Sender<Action>) -> Self {
        let replies = Arc::new(crate::answer::Mailbox::default());
        let live = Arc::downgrade(&worker._owner);
        replies.wake_with(Box::new(move || {
            if live.upgrade().is_some() {
                let _ = input.send(Action::Wake);
            }
        }));
        Self {
            worker,
            replies,
            pending: HashMap::new(),
            next: 0,
        }
    }

    pub(super) fn dispatch(&mut self, calls: Vec<exact_engine_api::Call<C>>) {
        for call in calls {
            let id = self.next;
            self.next = id.checked_add(1).expect("application call id exhausted");
            self.pending.insert(id, call.capability);
            self.worker.enqueue(Request {
                source: call.source,
                args: call.args,
                answer: Answer::to(id, self.replies.clone()),
            });
        }
    }

    pub(super) fn drain(&mut self, mut deliver: impl FnMut(C, exact_engine_api::Reply)) {
        for message in self.replies.take() {
            let crate::answer::Mail::Called(id, result) = message else {
                unreachable!("only application calls use this mailbox")
            };
            if let Some(capability) = self.pending.remove(&id) {
                deliver(capability, exact_engine_api::Reply::Called(result));
            }
        }
    }
}

#[cfg(feature = "account")]
mod account;
#[cfg(feature = "account")]
pub(super) use account::AccountCalls;

#[cfg(all(test, feature = "origin"))]
#[path = "script_tests.rs"]
mod tests;
