//! Android carrier for app-owned operations (LLP 1172.008.003 D3–D4).
//! Only the owner thread sees engine capabilities. Kotlin gets one-use session tickets.
use crate::Session;
#[cfg(feature = "ibex-carrier")]
use exact_core_engine::ibex_carrier::LocalCall;
use exact_core_engine::{Capability, DataPath};
use exact_engine_api::{CallFailure, CallFailureKind, Engine, Reply, Verdict};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct LocalCalls {
    serial: u64,
    activation: u64,
    active: BTreeMap<u64, Capability>,
    sequences: BTreeMap<u64, u64>,
    pending: Vec<(u64, Vec<u8>)>,
    #[cfg(feature = "ibex-carrier")]
    scripts: BTreeMap<u64, (Capability, LocalCall)>,
    #[cfg(feature = "ibex-carrier")]
    continuations: BTreeMap<u64, (u64, u64)>,
}

fn unavailable() -> Reply {
    Reply::Called(Err(CallFailure::new(
        CallFailureKind::Unavailable,
        "Android module operation failed",
    )))
}

impl LocalCalls {
    fn next(&mut self) -> u64 {
        self.serial = self
            .serial
            .checked_add(1)
            .filter(|s| *s <= i64::MAX as u64)
            .expect("call serial exhausted");
        self.serial
    }

    fn issue(
        &mut self,
        cap: Capability,
        package: &str,
        name: &str,
        args: &[u8],
        activation: u64,
    ) -> u64 {
        let id = self.next();
        let mut frame = id.to_le_bytes().to_vec();
        frame.extend_from_slice(&activation.to_le_bytes());
        for s in [package, name] {
            frame.extend_from_slice(&(s.len() as u32).to_le_bytes());
            frame.extend_from_slice(s.as_bytes());
        }
        frame.extend_from_slice(args);
        self.active.insert(id, cap);
        self.pending.push((id, frame));
        id
    }

    // Each Promise can issue several requests. A continuation belongs to that invocation,
    // even when another invocation is waiting on the same function and arguments.
    #[cfg(feature = "ibex-carrier")]
    fn advance(
        &mut self,
        id: u64,
        cap: &Capability,
        mut call: LocalCall,
        activation: u64,
    ) -> Option<Reply> {
        if let Some(reply) = call.take_reply() {
            return Some(reply);
        }
        for request in call.take_requests() {
            let ticket = self.issue(
                cap.clone(),
                &request.package,
                &request.operation,
                &request.args,
                activation,
            );
            self.continuations.insert(ticket, (id, request.id));
        }
        self.scripts.insert(id, (cap.clone(), call));
        None
    }
}

impl Session {
    /// A trusted input may activate only mutations issued during its first synchronous drain.
    pub(crate) fn pump_after_activation(&mut self, verdict: Verdict, now_ms: u64) {
        if verdict == Verdict::Accepted {
            self.local_calls.activation = self.local_calls.next();
        }
        self.pump_loader(now_ms);
    }

    // A single drain owns both carriers. Giving either carrier the whole queue would
    // consume the other carrier's replies in apps using both Kotlin and TypeScript.
    pub(crate) fn pump_with_local_calls(&mut self, now_ms: u64) {
        for _ in 0..16 {
            self.engine.sync_auth_fence();
            let _ = self
                .loader
                .pump(&mut self.engine, &mut self.transport, now_ms);
            let calls = self.engine.released_calls();
            let activation = std::mem::take(&mut self.local_calls.activation);
            let mut progressed = false;
            for call in calls {
                if self.engine.sync_auth_fence() {
                    progressed = true;
                    break;
                }
                if self.engine.check_reply_admitted(&call.capability).is_err() {
                    continue;
                }
                let plan = self.engine.plan();
                let activated = if activation != 0
                    && plan
                        .mutations
                        .iter()
                        .any(|m| plan.str(m.name) == call.target)
                {
                    activation
                } else {
                    0
                };
                if let Some(row) = plan.module_named(&call.source) {
                    let package = plan.str(row.package);
                    if package.starts_with("local/") {
                        let id = self.local_calls.issue(
                            call.capability,
                            package,
                            plan.str(row.declared),
                            &call.args,
                            activated,
                        );
                        if row.live {
                            self.local_calls.sequences.insert(id, 0);
                        }
                        continue;
                    }
                }
                #[cfg(feature = "ibex-carrier")]
                let reply = if let Some(carrier) = self.ibex.as_mut() {
                    if plan.modules.is_empty() {
                        carrier.answer(&call)
                    } else {
                        let script = carrier.start_local_call(&call.source, &call.args);
                        let id = self.local_calls.next();
                        let Some(reply) =
                            self.local_calls
                                .advance(id, &call.capability, script, activated)
                        else {
                            continue;
                        };
                        reply
                    }
                } else {
                    unavailable()
                };
                #[cfg(not(feature = "ibex-carrier"))]
                let reply = unavailable();
                if !self.engine.sync_auth_fence() {
                    let _ = self.engine.deliver(&call.capability, reply);
                }
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
    }

    /// Pending local work, omitting calls whose owner retired before dispatch.
    pub fn take_local_calls(&mut self) -> Vec<u8> {
        self.engine.sync_auth_fence();
        let calls = &mut self.local_calls;
        let mut bytes = Vec::new();
        calls.active.retain(|&id, cap| {
            if self.engine.check_reply_admitted(cap).is_ok() {
                return true;
            }
            // Negative tickets revoke an already dispatched Kotlin context.
            bytes.extend_from_slice(&8u32.to_le_bytes());
            bytes.extend_from_slice(&(-(id as i64)).to_le_bytes());
            false
        });
        calls
            .sequences
            .retain(|id, _| calls.active.contains_key(id));
        #[cfg(feature = "ibex-carrier")]
        {
            calls
                .scripts
                .retain(|_, (cap, _)| self.engine.check_reply_admitted(cap).is_ok());
            calls
                .continuations
                .retain(|ticket, _| calls.active.contains_key(ticket));
        }
        for (id, frame) in calls.pending.drain(..) {
            if calls.active.contains_key(&id) {
                bytes.extend_from_slice(&(frame.len() as u32).to_le_bytes());
                bytes.extend_from_slice(&frame);
            }
        }
        bytes
    }

    /// One sample may be outstanding. Refusals leave the expected sequence unchanged.
    #[cfg(feature = "app-modules")]
    pub fn publish_local_sample(&mut self, id: u64, sequence: u64, bytes: &[u8]) -> bool {
        self.engine.sync_auth_fence();
        let calls = &mut self.local_calls;
        let Some(cap) = calls.active.get(&id) else {
            return false;
        };
        let Some(previous) = calls.sequences.get_mut(&id) else {
            return false;
        };
        if previous.checked_add(1) != Some(sequence) {
            return false;
        }
        let Ok(value) = exact_plan::Value::from_bytes(bytes) else {
            return false;
        };
        if self.engine.publish_module_value(cap, sequence, value) != Verdict::Accepted {
            return false;
        }
        *previous = sequence;
        true
    }

    /// Consume the ticket before delivering, including cancellation and decoding failures.
    pub fn complete_local_call(&mut self, id: u64, bytes: Option<Vec<u8>>, now_ms: u64) -> bool {
        let Some(cap) = self.local_calls.active.remove(&id) else {
            return false;
        };
        self.local_calls.sequences.remove(&id);
        self.engine.sync_auth_fence();
        if self.engine.check_reply_admitted(&cap).is_err() {
            return false;
        }
        let reply = bytes.map_or_else(unavailable, |b| Reply::Called(Ok(b)));
        #[cfg(feature = "ibex-carrier")]
        let reply = if let Some((script, request)) = self.local_calls.continuations.remove(&id) {
            let Some((_, mut call)) = self.local_calls.scripts.remove(&script) else {
                return false;
            };
            let result = match reply {
                Reply::Called(Ok(bytes)) => Ok(bytes),
                _ => Err("Android module operation failed".to_owned()),
            };
            if call.complete(request, result).is_err() {
                unavailable()
            } else if let Some(reply) = self.local_calls.advance(script, &cap, call, 0) {
                reply
            } else {
                return true;
            }
        } else {
            reply
        };
        let verdict = self.engine.deliver(&cap, reply);
        self.pump_loader(now_ms);
        matches!(verdict, Verdict::Queued | Verdict::Accepted)
    }
}
