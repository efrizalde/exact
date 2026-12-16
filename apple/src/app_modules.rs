//! Session-owned Swift calls. Only a copy of a call's data crosses the main-actor boundary.
//! The engine retains sole authority to admit a reply (LLP 1172.008.003 D4).
use super::{CoreEngine, Session};
use exact_engine_api::{
    Call, CallFailure, CallFailureKind, Calls, CapabilityInfo, Engine, Reply, Verdict,
};
use exact_js_value::Shape;
use exact_plan::{Plan, Value};
use std::collections::BTreeMap;
use std::ffi::c_void;

type Completion = Box<dyn FnOnce(Option<Result<Vec<u8>, String>>) + Send>;

#[cfg(feature = "ibex-carrier")]
pub(crate) struct Nested<C> {
    pub(crate) capability: C,
    pub(crate) request: exact_js_ibex::LocalRequest,
    pub(crate) complete: Completion,
}

struct Live<C> {
    capability: C,
    shape: Shape,
    sequence: u64,
    complete: Option<Completion>,
}

impl<C> Drop for Live<C> {
    fn drop(&mut self) {
        if let Some(finish) = self.complete.take() {
            finish(None);
        }
    }
}

pub struct Pending<C> {
    next: u64,
    #[cfg(feature = "ibex-carrier")]
    pub(crate) inbox: Vec<Nested<C>>,
    pub(crate) ordinary: Vec<Call<C>>,
    live: BTreeMap<u64, Live<C>>,
}

impl<C> Default for Pending<C> {
    fn default() -> Self {
        Self {
            next: 0,
            #[cfg(feature = "ibex-carrier")]
            inbox: Vec::new(),
            ordinary: Vec::new(),
            live: BTreeMap::new(),
        }
    }
}

pub type Receive =
    unsafe extern "C" fn(*mut c_void, u64, u64, u64, u64, bool, *const u8, usize, *const u8, usize);
pub type Cancel = unsafe extern "C" fn(*mut c_void, u64);

fn wire(
    plan: &Plan,
    row: &exact_plan::ModulesRow,
    args: &[u8],
) -> Result<(Vec<u8>, Shape), String> {
    let source = &plan.sources[row.source.0 as usize];
    let Value::List(values) = Value::from_bytes(args).map_err(|e| e.to_string())? else {
        return Err("native arguments must form a list".into());
    };
    let body = match (values.len(), source.params.len) {
        (0, 0) => b"{}".to_vec(),
        (1, 1) => {
            let ty = plan.source_param(source.params.iter().next().unwrap()).ty;
            let shape = Shape::from_plan(plan, ty)?;
            serde_json::to_vec(&exact_js_value::to_json(&values[0], &shape)?)
                .map_err(|e| e.to_string())?
        }
        _ => return Err("native arguments must match the declared options".into()),
    };
    Ok((body, Shape::from_plan(plan, source.ty)?))
}

fn rejected(kind: CallFailureKind, message: String) -> Reply {
    Reply::Called(Err(CallFailure::new(kind, message)))
}

type Ticket = <CoreEngine as Engine>::Capability;

/// Owned call data for a synchronous Swift callback, or for the AppKit worker mailbox.
pub enum Notice {
    Cancel(u64),
    Start {
        id: u64,
        stamp: CapabilityInfo,
        stream: bool,
        gesture: bool,
        target: String,
        args: Vec<u8>,
    },
}

impl Notice {
    /// # Safety
    /// The callbacks copy borrowed bytes synchronously and must not reenter the session.
    pub unsafe fn send(self, owner: *mut c_void, receive: Receive, cancel: Cancel) {
        match self {
            Self::Cancel(id) => cancel(owner, id),
            Self::Start {
                id,
                stamp,
                gesture,
                target,
                args,
                ..
            } => receive(
                owner,
                id,
                stamp.session,
                stamp.generation,
                stamp.owner,
                gesture,
                target.as_ptr(),
                target.len(),
                args.as_ptr(),
                args.len(),
            ),
        }
    }
}

#[derive(Default)]
pub struct Inbox {
    #[cfg(feature = "ibex-carrier")]
    pub(crate) requests: Vec<Nested<Ticket>>,
}

impl Pending<Ticket> {
    pub fn append(&mut self, _inbox: &mut Inbox) {
        #[cfg(feature = "ibex-carrier")]
        self.inbox.append(&mut _inbox.requests);
    }

    pub fn take_ordinary(&mut self) -> Vec<Call<Ticket>> {
        std::mem::take(&mut self.ordinary)
    }

    pub fn collect(&mut self, engine: &mut CoreEngine, activated: bool) -> Vec<Notice> {
        let mut changes = Vec::new();
        self.live.retain(|ticket, request| {
            let live = engine.accepts_reply(&request.capability);
            if !live {
                changes.push(Notice::Cancel(*ticket));
            }
            live
        });
        let mut ready: Vec<(_, _, _, Option<Completion>, bool)> = Vec::new();
        for call in engine.take_calls() {
            let plan = engine.plan();
            let Some(row) = plan
                .module_named(&call.source)
                .filter(|m| plan.str(m.package).starts_with("local/"))
            else {
                self.ordinary.push(call);
                continue;
            };
            let gesture = activated
                && plan
                    .mutations
                    .iter()
                    .any(|m| plan.str(m.name) == call.target);
            ready.push((call.capability, row, call.args, None, gesture));
        }
        #[cfg(feature = "ibex-carrier")]
        for nested in self.inbox.drain(..) {
            let plan = engine.plan();
            let Some(row) = plan.modules.iter().find(|m| {
                plan.str(m.package) == nested.request.package
                    && plan.str(m.declared) == nested.request.operation
                    && nested.request.package.starts_with("local/")
            }) else {
                (nested.complete)(Some(Err("unlinked app operation".into())));
                continue;
            };
            ready.push((
                nested.capability,
                row,
                nested.request.args,
                Some(nested.complete),
                false,
            ));
        }
        let mut rejections = vec![];
        for (capability, row, bytes, complete, gesture) in ready {
            if !engine.accepts_reply(&capability) {
                if let Some(finish) = complete {
                    finish(None);
                }
                continue;
            }
            let plan = engine.plan();
            let target = format!("{}.{}", plan.str(row.package), plan.str(row.declared));
            let (args, shape) = match wire(plan, row, &bytes) {
                Ok(result) => result,
                Err(message) => {
                    if let Some(finish) = complete {
                        finish(Some(Err(message)));
                    } else {
                        rejections.push((capability, message));
                    }
                    continue;
                }
            };
            let stamp = CoreEngine::info(&capability);
            self.next += 1;
            let id = self.next;
            self.live.insert(
                id,
                Live {
                    capability,
                    shape,
                    complete,
                    sequence: 0,
                },
            );
            changes.push(Notice::Start {
                id,
                stamp,
                stream: row.live,
                gesture,
                target,
                args,
            });
        }
        for (capability, message) in rejections {
            let _ = engine.deliver(
                &capability,
                rejected(CallFailureKind::BadArguments, message),
            );
        }

        changes
    }

    pub fn publish(&mut self, engine: &mut CoreEngine, ticket: u64, body: &[u8]) -> Verdict {
        let Some(request) = self.live.get_mut(&ticket) else {
            return Verdict::Dropped;
        };
        if request.complete.is_some() {
            return Verdict::Dropped;
        }
        let Ok(value) = std::str::from_utf8(body)
            .map_err(|e| e.to_string())
            .and_then(|text| exact_js_value::from_json_text(text, &request.shape))
        else {
            return Verdict::Dropped;
        };
        let Some(sequence) = request.sequence.checked_add(1) else {
            return Verdict::Dropped;
        };
        let verdict = engine.publish_module_value(&request.capability, sequence, value);
        if verdict == Verdict::Accepted {
            request.sequence = sequence;
        }
        verdict
    }

    pub fn complete(
        &mut self,
        engine: &mut CoreEngine,
        ticket: u64,
        success: bool,
        body: &[u8],
    ) -> Verdict {
        let Some(mut request) = self.live.remove(&ticket) else {
            return Verdict::Dropped;
        };
        if !engine.accepts_reply(&request.capability) {
            return Verdict::Dropped;
        }
        let reply = if !success {
            rejected(
                CallFailureKind::Unavailable,
                "native provider declined the request".into(),
            )
        } else {
            match std::str::from_utf8(body)
                .map_err(|e| e.to_string())
                .and_then(|text| exact_js_value::from_json_text(text, &request.shape))
            {
                Ok(value) => Reply::Called(Ok(value.to_bytes())),
                Err(message) => rejected(CallFailureKind::BadArguments, message),
            }
        };
        if let Some(finish) = request.complete.take() {
            if let Reply::Called(value) = reply {
                finish(Some(value.map_err(|e| e.message)));
            }
            return Verdict::Idle;
        }

        engine.deliver(&request.capability, reply)
    }
}

/// # Safety
/// The pointer is a live, exclusive Core session. The callbacks copy borrowed
/// bytes synchronously and must not reenter the session.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_take(
    raw: *mut c_void,
    owner: *mut c_void,
    activated: bool,
    receive: Receive,
    cancel: Cancel,
) {
    let Some(session) = raw.cast::<Session>().as_mut() else {
        return;
    };
    let settle = session.settler();
    let Some(loaded) = session.engine.as_mut() else {
        return;
    };

    let pending = session.modules.get_or_insert_with(Pending::default);
    let before = loaded.engine.next_turn_index();
    for notice in pending.collect(&mut loaded.engine, activated) {
        notice.send(owner, receive, cancel);
    }
    if before != loaded.engine.next_turn_index() {
        settle(loaded);
    }
}

/// # Safety
/// The pointer is an exclusively borrowed Core session.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_live(raw: *mut c_void, ticket: u64) -> bool {
    let Some(session) = raw.cast::<Session>().as_ref() else {
        return false;
    };
    let Some(request) = session.modules.as_ref().and_then(|p| p.live.get(&ticket)) else {
        return false;
    };
    session
        .engine
        .as_ref()
        .is_some_and(|loaded| loaded.engine.accepts_reply(&request.capability))
}

/// # Safety
/// The caller exclusively owns this live session. The sample bytes remain
/// readable until return and the provider does not reenter the engine.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_publish(
    raw: *mut c_void,
    ticket: u64,
    bytes: *const u8,
    length: usize,
) -> bool {
    let Some(session) = raw.cast::<Session>().as_mut() else {
        return false;
    };
    let settle = session.settler();

    let (Some(pending), Some(loaded)) = (session.modules.as_mut(), session.engine.as_mut()) else {
        return false;
    };
    if bytes.is_null()
        || pending.publish(
            &mut loaded.engine,
            ticket,
            std::slice::from_raw_parts(bytes, length),
        ) != Verdict::Accepted
    {
        return false;
    }
    settle(loaded);
    true
}

/// # Safety
/// The caller exclusively owns this live Core session. The byte range remains
/// readable until return. Each ticket may be redeemed at most once.
#[no_mangle]
pub unsafe extern "C" fn exact_app_modules_reply(
    raw: *mut c_void,
    ticket: u64,
    success: bool,
    bytes: *const u8,
    length: usize,
) -> bool {
    let Some(session) = raw.cast::<Session>().as_mut() else {
        return false;
    };

    let settle = session.settler();
    let (Some(pending), Some(loaded)) = (session.modules.as_mut(), session.engine.as_mut()) else {
        return false;
    };
    let body = if bytes.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(bytes, length)
    };
    let before = loaded.engine.next_turn_index();
    let _ = pending.complete(&mut loaded.engine, ticket, success, body);
    if before == loaded.engine.next_turn_index() {
        return false;
    }
    settle(loaded);
    true
}
