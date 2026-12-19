//! Retire the call queue and the interpreter with the login that created them.
use super::*;
use exact_engine_api::{Call, Reply};
use std::sync::{mpsc::Receiver, Mutex, Weak};

struct Batch {
    live: Weak<()>,
    requests: Receiver<Request>,
}

pub(in crate::desktop) struct AccountCalls<C> {
    active: Option<(u64, CollectionCalls<C>)>,
    next: Weak<Mutex<Option<Batch>>>,
    start: SyncSender<()>,
}

impl<C> AccountCalls<C> {
    pub(in crate::desktop) fn open(plan: Plan, module: Vec<u8>) -> Result<Self, String> {
        Self::spawn(move |batch| {
            let Ok(mut app) = api::script::IbexAppCarrier::from_plan(
                plan.clone(),
                module.clone(),
                Default::default(),
            ) else {
                // Dropping the receiver fails its queued and subsequent calls.
                return;
            };
            for request in batch.requests {
                if batch.live.upgrade().is_none() {
                    break;
                }
                request.invoke(&mut app);
            }
        })
    }

    fn spawn(serve: impl Fn(Batch) + Send + 'static) -> Result<Self, String> {
        let (start, ready) = mpsc::sync_channel(1);
        let slot = Arc::new(Mutex::new(None::<Batch>));
        let next = Arc::downgrade(&slot);
        thread::Builder::new()
            .name("exact-account-app".into())
            .spawn(move || {
                for () in ready {
                    let batch = slot.lock().unwrap().take();
                    if let Some(batch) = batch.filter(|b| b.live.upgrade().is_some()) {
                        serve(batch);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            active: None,
            next,
            start,
        })
    }

    pub(in crate::desktop) fn dispatch(
        &mut self,
        generation: u64,
        calls: Vec<Call<C>>,
        input: &Sender<Action>,
    ) {
        if self
            .active
            .as_ref()
            .is_some_and(|(id, _)| *id != generation)
        {
            self.active = None;
        }
        if calls.is_empty() {
            return;
        }
        let (_, current) = self.active.get_or_insert_with(|| {
            let (send, requests) = mpsc::sync_channel(QUEUE_CAPACITY);
            let owner = Arc::new(());
            // While the last invocation finishes, only the newest queue may wait.
            // The worker alone owns the slot so its exit disconnects all senders.
            if let Some(slot) = self.next.upgrade() {
                *slot.lock().unwrap() = Some(Batch {
                    live: Arc::downgrade(&owner),
                    requests,
                });
                let _ = self.start.try_send(());
            }
            let worker = Worker {
                send: Some(send),
                thread: None,
                _owner: owner,
            };
            (generation, CollectionCalls::attach(worker, input.clone()))
        });
        current.dispatch(calls);
    }

    pub(in crate::desktop) fn drain(&mut self, deliver: impl FnMut(C, Reply)) {
        if let Some((_, calls)) = &mut self.active {
            calls.drain(deliver);
        }
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
