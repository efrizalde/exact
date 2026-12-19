//! Transport for the Contract tests. One HTTP request can outlive the app call that started it.
use super::*;
use exact_core_plan::WorkTarget;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Requests {
    pending: Vec<PendingRequest>,
    live: BTreeMap<Ticket, InFlight>,
    overlays: BTreeMap<usize, Overlay>,
}

#[derive(Clone, Debug)]
pub struct PendingRequest {
    pub ticket: Ticket,
    pub target: String,
    pub request: Request,
    pub forced: bool,
}

struct SourceCall {
    owner: Option<WorkTarget>,
    forced: bool,
    target: String,
    source: String,
    args: Items,
}

struct InFlight {
    cap: EngineCapability,
    call: Option<(SourceCall, Request)>,
}

type Resource = (usize, Option<usize>);

impl SourceCall {
    fn resource(&self) -> Option<Resource> {
        match self.owner? {
            WorkTarget::Resource(index) => Some((index, None)),
            WorkTarget::Member { family, id } => Some((family, Some(id))),
            WorkTarget::Mutation { .. } => None,
        }
    }
}

#[derive(Clone)]
struct Sent {
    id: Ticket,
    mutation: usize,
    source: exact_plan::StrId,
    args: Items,
    reply: Option<Value>,
    answered: bool,
}

#[derive(Clone)]
struct Overlay {
    answer: Value,
    writes: Vec<Sent>,
    dirty: bool,
}

impl Overlay {
    fn new(engine: &CoreEngine, name: &str) -> Self {
        Self {
            answer: engine
                .resource_by_name(name)
                .expect("refresh target")
                .clone(),
            writes: Vec::new(),
            dirty: false,
        }
    }

    fn finish(&mut self, id: Ticket, reply: Option<&Value>) {
        let Some(pos) = self.writes.iter().position(|w| w.id == id) else {
            return;
        };
        let mut write = self.writes.remove(pos);
        if let Some(reply) = reply {
            // Landed writes in arrival order precede the sends still in flight.
            let next = self.writes.partition_point(|w| w.reply.is_some());
            write.reply = Some(reply.clone());
            self.writes.insert(next, write);
        }
        self.dirty = true;
    }

    fn shown(
        &mut self,
        plan: &Plan,
        index: usize,
        args: &[Value],
        data: &mut impl DataSource,
    ) -> Value {
        self.dirty = false;
        if self.writes.is_empty() {
            return self.answer.clone();
        }
        let row = &plan.resources[index];
        let writes: Vec<_> = self
            .writes
            .iter()
            .map(|w| Write {
                id: w.id,
                mutation: plan.str(plan.mutations[w.mutation].name),
                source: plan.str(w.source),
                args: &w.args,
                reply: w.reply.as_ref(),
                answered: w.answered,
            })
            .collect();
        let overlay = data
            .overlay(plan.str(row.source), args, &self.answer, &writes)
            .expect("source overlay");
        self.writes
            .retain(|w| !w.answered || overlay.as_ref().is_some_and(|o| o.keep.contains(&w.id)));
        overlay.map_or_else(|| self.answer.clone(), |o| o.value)
    }
}

impl Requests {
    // An argument change retires the old capability. Keep its transport available
    // for the same resource or member until this batch has asked its sources.
    fn cancel(&mut self, tickets: Vec<Ticket>) -> BTreeMap<Resource, (Ticket, Request)> {
        if tickets.is_empty() {
            return BTreeMap::new();
        }
        let cancelled: BTreeSet<_> = tickets.into_iter().collect();
        for overlay in self.overlays.values_mut() {
            let before = overlay.writes.len();
            overlay.writes.retain(|w| !cancelled.contains(&w.id));
            overlay.dirty |= before != overlay.writes.len();
        }
        self.live
            .extract_if(.., |_, old| cancelled.contains(&old.cap.ticket()))
            .filter_map(|(ticket, old)| {
                let (call, request) = old.call?;
                Some((call.resource()?, (ticket, request)))
            })
            .collect()
    }
}

fn refresh_targets(plan: &Plan, index: usize) -> impl Iterator<Item = usize> + '_ {
    plan.mutations[index]
        .refreshes
        .iter()
        .map(|refresh| plan.mutation_refreshe(refresh).resource.0 as usize)
}

impl<D: DataSource> Runner<D> {
    fn start_call(&mut self, id: Ticket, call: &SourceCall) {
        match call.owner {
            Some(WorkTarget::Mutation { index, source, .. }) => {
                let plan = self.engine.plan();
                for resource in refresh_targets(plan, index) {
                    let name = plan.str(plan.resources[resource].name);
                    let overlay = self
                        .requests
                        .overlays
                        .entry(resource)
                        .or_insert_with(|| Overlay::new(&self.engine, name));
                    overlay.writes.push(Sent {
                        id,
                        mutation: index,
                        source,
                        args: call.args.clone(),
                        reply: None,
                        answered: false,
                    });
                    overlay.dirty = true;
                }
            }
            Some(WorkTarget::Resource(index)) => {
                if let Some(overlay) = self.requests.overlays.get_mut(&index) {
                    overlay.dirty = true;
                }
            }
            _ => {}
        }
    }

    // Cover a new answer before delivery. Even one intermediate raw value could
    // open a gate. Commit the overlay's bookkeeping only if the engine accepts it.
    fn cover_answer(&mut self, call: &SourceCall, value: &mut Value) -> Option<(usize, Overlay)> {
        let WorkTarget::Resource(index) = call.owner? else {
            return None;
        };
        let plan = self.engine.plan();
        let mut next = self.requests.overlays.get(&index)?.clone();
        if !value.conforms(plan, plan.resources[index].ty) {
            return None;
        }
        next.answer = value.clone();
        for write in &mut next.writes {
            write.answered = write.reply.is_some();
        }
        *value = next.shown(plan, index, &call.args, &mut self.data);
        Some((index, next))
    }

    fn publish_overlays(&mut self) -> bool {
        let mut changes = Vec::new();
        let plan = self.engine.plan();
        self.requests.overlays.retain(|&index, overlay| {
            if overlay.dirty {
                let name = plan.str(plan.resources[index].name);
                if let Some(args) = self.engine.resource_args_by_name(name) {
                    let value = overlay.shown(plan, index, args, &mut self.data);
                    if self.engine.resource_by_name(name) != Some(&value) {
                        changes.push((index, value));
                    }
                }
            }
            !overlay.writes.is_empty()
        });
        if changes.is_empty() {
            return false;
        }
        self.engine
            .overlay_resources(changes)
            .expect("publish source overlays");
        true
    }

    pub(super) fn pump_data(&mut self) {
        for _ in 0..32 {
            self.engine
                .visit_baked(|source, args, value| self.data.adopt(source, args, value));
            let mut replaced = self.requests.cancel(self.engine.take_cancelled());
            for work in self.engine.take_work() {
                let ticket = work.capability.ticket();
                self.requests.live.insert(
                    ticket,
                    InFlight {
                        cap: work.capability,
                        call: None,
                    },
                );
                let mut req = Request::get(&work.url);
                req.method = work.method;
                req.headers = work.headers;
                req.body = work.body;
                self.requests.pending.push(PendingRequest {
                    ticket,
                    target: work.target,
                    request: req,
                    forced: work.forced,
                });
            }
            let calls = self.engine.take_source_calls();
            if calls.is_empty() && !self.publish_overlays() {
                return;
            }
            for (call, forced, owner) in calls {
                let Ok(Value::List(items)) = Value::from_bytes(&call.args) else {
                    panic!("invalid arguments for {}", call.source);
                };
                let answer = self.data.answer(&mut self.store, &call.source, &items);
                let source = SourceCall {
                    owner,
                    forced,
                    target: call.target,
                    source: call.source,
                    args: items,
                };
                self.start_call(call.capability.ticket(), &source);
                let prior = source.resource().and_then(|row| replaced.remove(&row));
                self.answer_call(call.capability, source, answer, prior);
            }
        }
    }

    // A source may ask for more than one request before returning its typed reply.
    fn answer_call(
        &mut self,
        cap: EngineCapability,
        call: SourceCall,
        answer: Result<Answer, DataError>,
        prior: Option<(Ticket, Request)>,
    ) -> Option<Verdict> {
        let mut result = match answer {
            Ok(Answer::Now(value)) => Ok(value),
            Ok(Answer::Later(request)) => {
                let ticket = match prior {
                    Some((ticket, old)) if !call.forced && old == request => {
                        self.engine
                            .push_log(format!("keep request {ticket} ({})", call.target));
                        ticket
                    }
                    _ => {
                        self.requests.pending.push(PendingRequest {
                            ticket: cap.ticket(),
                            target: call.target.clone(),
                            request: request.clone(),
                            forced: call.forced,
                        });
                        cap.ticket()
                    }
                };
                self.requests.live.insert(
                    ticket,
                    InFlight {
                        cap,
                        call: Some((call, request)),
                    },
                );
                return None;
            }
            Err(error) => {
                let kind = match error {
                    DataError::UnknownSource(_) => CallFailureKind::UnknownSource,
                    DataError::BadArguments(_) => CallFailureKind::BadArguments,
                    _ => CallFailureKind::Unavailable,
                };
                Err(CallFailure::new(kind, format!("{error:?}")))
            }
        };
        let covered = result
            .as_mut()
            .ok()
            .and_then(|value| self.cover_answer(&call, value));
        let reply = result.as_ref().map(Value::to_bytes).map_err(Clone::clone);
        let verdict = self.engine.deliver(&cap, EngineReply::Called(reply));
        if let Some(WorkTarget::Mutation { index, .. }) = call.owner {
            let plan = self.engine.plan();
            let value = result
                .as_ref()
                .ok()
                .filter(|_| verdict == Verdict::Accepted);
            for row in refresh_targets(plan, index) {
                if let Some(overlay) = self.requests.overlays.get_mut(&row) {
                    overlay.finish(cap.ticket(), value);
                }
            }
        } else if let (Verdict::Accepted, Some((index, next))) = (verdict, covered) {
            self.requests.overlays.insert(index, next);
        }
        Some(verdict)
    }

    pub fn take_requests(&mut self) -> Vec<PendingRequest> {
        self.pump_data();
        std::mem::take(&mut self.requests.pending)
    }

    pub fn pending(&self) -> Vec<(String, Ticket)> {
        self.requests
            .pending
            .iter()
            .map(|r| (r.request.url.clone(), r.ticket))
            .collect()
    }

    pub fn holds(&self, ticket: Ticket) -> bool {
        self.requests
            .live
            .get(&ticket)
            .is_some_and(|pending| self.engine.admits_reply(&pending.cap).is_ok())
    }

    pub fn fulfill(&mut self, ticket: Ticket, outcome: Outcome) -> Result<Option<()>, String> {
        let Some(InFlight { cap, call }) = self.requests.live.remove(&ticket) else {
            return Ok(None);
        };
        let verdict = if let Some((call, _)) = call {
            if self.engine.admits_reply(&cap).is_err() {
                return Ok(None);
            }
            let answer = self
                .data
                .parse(&mut self.store, &call.source, &call.args, outcome);
            let Some(verdict) = self.answer_call(cap, call, answer, None) else {
                return Ok(None);
            };
            verdict
        } else {
            let reply = match outcome {
                Outcome::Response(Response {
                    status,
                    headers,
                    body,
                }) => EngineReply::Response {
                    status,
                    headers,
                    body,
                },
                Outcome::Failed { kind, message } => EngineReply::Failed {
                    kind: match kind {
                        FailureKind::Network => exact_engine_api::FailureKind::Network,
                        FailureKind::Timeout => exact_engine_api::FailureKind::Timeout,
                        FailureKind::Refused => exact_engine_api::FailureKind::Refused,
                        _ => exact_engine_api::FailureKind::Status,
                    },
                    message,
                },
                other => return Err(format!("unsupported outcome: {other:?}")),
            };
            self.engine.deliver(&cap, reply)
        };
        self.refresh();
        if verdict == Verdict::Accepted {
            Ok(Some(()))
        } else {
            Err(format!("{verdict:?}"))
        }
    }
}
