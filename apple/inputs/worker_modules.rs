//! Swift providers run on main. The worker owns their plan, leases and admission checks.
use super::*;
#[cfg(exact_mac_calls)]
use exact_apple_session::app_modules::Inbox;
use exact_apple_session::app_modules::{Cancel, Notice, Pending, Receive};

#[derive(Default)]
pub(super) struct Publisher {
    activated: bool,
    pending: Pending<<CoreEngine as Engine>::Capability>,
}

pub(super) fn gesture(event: &Event) -> bool {
    let Event::Shown { input, .. } = event else {
        return false;
    };
    match **input {
        Event::Press { .. } => true,
        #[cfg(exact_native)]
        Event::Submit { .. } => true,
        #[cfg(exact_native)]
        Event::Native {
            kind: exact_scene::NativeEvent::Activate,
            ref value,
            ..
        } if !value.is_empty() => true,
        _ => false,
    }
}

impl Publisher {
    pub(super) fn posted(&mut self, gesture: bool, verdict: Verdict) {
        self.activated = gesture && verdict == Verdict::Queued;
    }

    pub(super) fn committed(&mut self, verdict: Verdict) {
        self.activated &= verdict == Verdict::Accepted;
    }
}

#[derive(Default)]
pub(super) struct Projection {
    #[cfg(exact_mac_calls)]
    pub(super) inbox: Inbox,
    notices: Vec<Notice>,
    live: BTreeMap<u64, (CapabilityInfo, bool)>,
}

impl Projection {
    pub(super) fn settled(&self) -> bool {
        // A live subscription must not block a workspace save or window close.
        self.notices.is_empty() && self.live.values().all(|(_, stream)| *stream)
    }

    fn push(&mut self, notice: Notice) {
        match &notice {
            Notice::Start {
                id, stamp, stream, ..
            } => {
                self.live.insert(*id, (stamp.clone(), *stream));
            }
            Notice::Cancel(id) => {
                self.live.remove(id);
                // An unclaimed request never escapes after its owner has retired.
                if let Some(index) = self.notices.iter().position(
                    |entry| matches!(entry, Notice::Start { id: queued, .. } if queued == id),
                ) {
                    self.notices.remove(index);
                    return;
                }
            }
        }
        self.notices.push(notice);
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Answer {
    Sample(u64),
    Finish(u64),
}

impl WorkerCore {
    pub(super) fn publish_modules(&mut self) -> bool {
        let pending = &mut self.modules.pending;
        #[cfg(exact_mac_calls)]
        pending.append(&mut self.meta.0.lock().unwrap().appkit.modules.inbox);
        let notices = pending.collect(
            &mut self.loaded.engine,
            std::mem::take(&mut self.modules.activated),
        );
        let calls = pending.take_ordinary();
        if notices.is_empty() && calls.is_empty() {
            return false;
        }
        let mut meta = self.meta.0.lock().unwrap();
        #[cfg(exact_mac_calls)]
        meta.appkit.calls.extend(calls);
        for notice in notices {
            meta.appkit.modules.push(notice);
        }
        true
    }

    pub(super) fn deliver_module(&mut self, answer: Answer, reply: Reply) -> Verdict {
        let Reply::Called(value) = reply else {
            return Verdict::Dropped;
        };
        let engine = &mut self.loaded.engine;
        let pending = &mut self.modules.pending;
        let verdict = match answer {
            Answer::Sample(id) => match value {
                Ok(bytes) => pending.publish(engine, id, &bytes),
                Err(_) => Verdict::Dropped,
            },
            Answer::Finish(id) => {
                pending.complete(engine, id, value.is_ok(), &value.unwrap_or_default())
            }
        };
        self.loaded.settle(self.loaded.now());
        self.loaded.forget_turns(self.loaded.next_turn_index());
        self.refresh_meta();
        verdict
    }
}

/// # Safety
/// Main owns a live session. Callbacks copy borrowed bytes without reentering.
/// The worker identifies gestures when the shown input actually commits.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_app_modules_take(
    raw: *mut c_void,
    owner: *mut c_void,
    _activated: bool,
    receive: Receive,
    cancel: Cancel,
) {
    let session = &*raw.cast::<WorkerSession>();
    let notices = std::mem::take(&mut session.meta.0.lock().unwrap().appkit.modules.notices);
    for notice in notices {
        notice.send(owner, receive, cancel);
    }
}

/// # Safety
/// Main owns this live worker session.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_app_modules_live(raw: *mut c_void, id: u64) -> bool {
    let session = &*raw.cast::<WorkerSession>();
    session
        .meta
        .0
        .lock()
        .unwrap()
        .appkit
        .modules
        .live
        .contains_key(&id)
}

impl WorkerSession {
    fn answer_module(&mut self, answer: Answer, body: Option<&[u8]>) -> bool {
        let info = {
            let mut meta = self.meta.0.lock().unwrap();
            let live = &mut meta.appkit.modules.live;
            match answer {
                Answer::Sample(id) => live.get(&id).cloned(),
                Answer::Finish(id) => live.remove(&id),
            }
        };
        let Some((info, _)) = info else {
            return false;
        };
        let capability = WorkerCapability {
            ticket: info.ticket,
            info,
            #[cfg(exact_mac_calls)]
            app_call: None,
            module: Some(answer),
        };
        let bytes = body
            .map(<[u8]>::to_vec)
            .ok_or_else(|| CallFailure::new(CallFailureKind::Unavailable, String::new()));
        self.pending_replies
            .push_back((capability, Reply::Called(bytes)));
        // Reuse the transport's ordered retry queue when all worker slots are occupied.
        self.retry_replies();
        self.error.is_empty()
    }
}

/// # Safety
/// Main owns this live session. The JSON value remains readable until return.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_app_modules_publish(
    raw: *mut c_void,
    id: u64,
    bytes: *const u8,
    length: usize,
) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    !bytes.is_null()
        && session.answer_module(
            Answer::Sample(id),
            Some(slice::from_raw_parts(bytes, length)),
        )
}

/// # Safety
/// Main owns this live session. On success the JSON result is readable until return.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_app_modules_reply(
    raw: *mut c_void,
    id: u64,
    success: bool,
    bytes: *const u8,
    length: usize,
) -> bool {
    let session = &mut *raw.cast::<WorkerSession>();
    let body = (success && !bytes.is_null()).then(|| slice::from_raw_parts(bytes, length));
    session.answer_module(Answer::Finish(id), body)
}
