//! Session-scoped Rust door/host runtime for `@exact/background` (LLP 1209.003 D1/D2,
//! LLP 1192 D4, LLP 1172.008 E2/E3/E7/E9/E12, LLP 1266.003).
//!
//! Delegates all scheduling state, one-shot coalescing, and `account_partition_epoch` fencing
//! to `AppBackgroundScheduler` (single source of truth). Never writes application storage
//! directly; coordinates bounded headless wakes recording `WakeOutcome::Unknown` on expiration.

use crate::scheduler::{AppBackgroundScheduler, InvocationResult};
use crate::{
    availability_for_target, BackgroundAvailability, BackgroundError, BackgroundTaskDeclaration,
    OneShotSyncRequest, SyncRegistration, TaskConstraints, MIN_SYNC_INTERVAL_MS, PACKAGE_ID,
};
use exact_module_door::lease::{Admission, HostCoordinatorRegistry, LeaseId, WaiterId};
use exact_module_door::{CallOrigin, DoorError, ModuleDoor};
use exact_module_schema::Target;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

/// Outcome of calling an operation through `ModuleDoor` without discarding queued admissions.
#[derive(Clone, Debug, PartialEq)]
pub enum DoorCallOutcome {
    /// The call ran. The second field holds the calls its release woke that other hosts
    /// queued on the same door; each goes to its own host's `drain_woken`.
    Settled(Json, Woken),
    Queued {
        request_id: u64,
        waiter: WaiterId,
    },
}

/// Calls the door granted a lease to, by request ID, in wake order.
pub type Woken = Vec<(u64, LeaseId)>;

/// Schema-declared Web refusal reason matching `LLP 1209.003` D1 table row 7.
pub const WEB_DECLARED_REFUSAL: &str =
    "Web does not provide OS-scheduled headless background sync wakes (LLP 1209.003 D1)";

/// Bounded headless wake execution budget (LLP 1209.003 D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadlessWakeBudget {
    pub max_duration_ms: u64,
    pub max_items: usize,
}

impl Default for HeadlessWakeBudget {
    fn default() -> Self {
        Self {
            max_duration_ms: 25_000,
            max_items: 64,
        }
    }
}

/// Outcome recorded by the store owner when a headless background wake settles
/// (LLP 1192 D4, LLP 1209.003 D2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WakeOutcome {
    Drained {
        drained_count: usize,
    },
    /// OS expiration or teardown interrupted an in-flight send; store owner records `Unknown`.
    Unknown {
        reason: String,
        drained_before_stop: usize,
        interrupted_items: usize,
    },
    BudgetExhausted {
        drained_count: usize,
        remaining_items: usize,
    },
}

/// Account-scoped background sync registration metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSchedule {
    pub account_id: String,
    pub registration: SyncRegistration,
}

/// A call admitted as `Queued`: `(account_id, operation, args)`, run when its lease is granted.
type QueuedCall = (String, String, BTreeMap<String, Json>);

/// Session-scoped native background host (zero process-wide mutable state, P12) backed by
/// a shared app-owned `AppBackgroundScheduler`.
pub struct NativeBackgroundHost {
    session_id: u64,
    generation: u64,
    destroyed: bool,
    now_ms: u64,
    budget: HeadlessWakeBudget,
    scheduler: Arc<Mutex<AppBackgroundScheduler>>,
    wake_history: Vec<(String, WakeOutcome)>,
    queued: BTreeMap<u64, QueuedCall>,
    resumed: Vec<(u64, Result<Json, DoorError>)>,
}

impl NativeBackgroundHost {
    pub fn new(session_id: u64, generation: u64, budget: HeadlessWakeBudget) -> Self {
        Self::for_target(session_id, generation, Target::Ios, Vec::new(), budget)
    }

    pub fn for_target(
        session_id: u64,
        generation: u64,
        target: Target,
        declarations: Vec<BackgroundTaskDeclaration>,
        budget: HeadlessWakeBudget,
    ) -> Self {
        let scheduler = Arc::new(Mutex::new(AppBackgroundScheduler::new(
            target,
            "",
            declarations,
        )));
        Self::with_shared_scheduler(session_id, generation, scheduler, budget)
    }

    pub fn with_shared_scheduler(
        session_id: u64,
        generation: u64,
        scheduler: Arc<Mutex<AppBackgroundScheduler>>,
        budget: HeadlessWakeBudget,
    ) -> Self {
        Self {
            session_id,
            generation,
            destroyed: false,
            now_ms: 0,
            budget,
            scheduler,
            wake_history: Vec::new(),
            queued: BTreeMap::new(),
            resumed: Vec::new(),
        }
    }

    pub fn set_now_ms(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
    }

    pub fn now_ms(&self) -> u64 {
        self.now_ms
    }

    /// Explicitly advances this handle's simulated clock to `task_id`'s earliest due timestamp
    /// (never called implicitly inside `run_headless_wake`).
    pub fn advance_clock_to_due(&mut self, task_id: &str) -> Option<u64> {
        let due = self
            .scheduler
            .lock()
            .unwrap()
            .schedules()
            .get(task_id)
            .and_then(|s| s.earliest_due_ms())?;
        if due > self.now_ms {
            self.now_ms = due;
        }
        Some(self.now_ms)
    }

    pub fn shared_scheduler(&self) -> Arc<Mutex<AppBackgroundScheduler>> {
        Arc::clone(&self.scheduler)
    }

    pub fn query_availability(&self) -> BackgroundAvailability {
        let target = self.scheduler.lock().unwrap().target();
        availability_for_target(target)
    }

    pub fn account_partition_epoch(&self, account_id: &str) -> u64 {
        self.scheduler
            .lock()
            .unwrap()
            .account_partition_epoch(account_id)
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_destroyed(&self) -> bool {
        self.destroyed
    }

    pub fn scoped_task_id(&self, task_id: &str) -> String {
        format!("exact.{}.{}.{task_id}", self.session_id, self.generation)
    }

    pub fn register_sync(
        &mut self,
        account_id: &str,
        registration: SyncRegistration,
    ) -> Result<(), BackgroundError> {
        if self.destroyed {
            return Err(BackgroundError::Destroyed);
        }
        self.scheduler
            .lock()
            .unwrap()
            .register_sync(account_id, &registration, self.now_ms)?;
        Ok(())
    }

    pub fn request_sync(
        &mut self,
        account_id: &str,
        request: OneShotSyncRequest,
    ) -> Result<(), BackgroundError> {
        if self.destroyed {
            return Err(BackgroundError::Destroyed);
        }
        self.scheduler
            .lock()
            .unwrap()
            .request_sync(account_id, &request, self.now_ms)?;
        Ok(())
    }

    pub fn unregister_sync(&mut self, task_id: &str) -> Result<bool, BackgroundError> {
        if self.destroyed {
            return Err(BackgroundError::Destroyed);
        }
        Ok(self.scheduler.lock().unwrap().unregister_sync(task_id))
    }

    /// Sign-out fencing (LLP 1209.003 D2): increments `account_partition_epoch` and cancels
    /// active wake schedules belonging strictly to `account_id`, retaining pending outbox
    /// partitions on disk and other accounts' tasks.
    pub fn cancel_account_schedules(&mut self, account_id: &str) -> Result<usize, BackgroundError> {
        if self.destroyed {
            return Err(BackgroundError::Destroyed);
        }
        let (_epoch, removed) = self.scheduler.lock().unwrap().sign_out(account_id);
        Ok(removed.len())
    }

    pub fn active_task_ids(&self) -> Vec<String> {
        self.scheduler
            .lock()
            .unwrap()
            .schedules()
            .keys()
            .cloned()
            .collect()
    }

    pub fn wake_history(&self) -> &[(String, WakeOutcome)] {
        &self.wake_history
    }

    /// Runs a bounded headless outbox drain wake re-entering the LLP 1192 D4 store owner.
    /// Admits and settles strictly `task_id` at the explicit clock `self.now_ms` (including zero)
    /// so sibling tasks on a shared slot are never consumed and delayed one-shots never run early.
    pub fn run_headless_wake(
        &mut self,
        task_id: &str,
        pending_outbox_items: usize,
        ms_per_item: u64,
        os_expired_after_items: Option<usize>,
    ) -> Result<WakeOutcome, BackgroundError> {
        if self.destroyed {
            return Err(BackgroundError::Destroyed);
        }
        let wake_now = self.now_ms;
        let lease = {
            let mut sched = self.scheduler.lock().unwrap();
            if !sched.schedules().contains_key(task_id) {
                return Err(BackgroundError::UnknownTask(task_id.into()));
            }
            sched
                .begin_task_wake(task_id, wake_now)
                .ok_or_else(|| BackgroundError::InvalidConstraint("task is not yet due".into()))?
        };
        let mut drained = 0usize;
        let mut elapsed_ms = 0u64;

        let outcome = loop {
            if drained >= pending_outbox_items {
                break WakeOutcome::Drained {
                    drained_count: drained,
                };
            }
            if os_expired_after_items.is_some_and(|stop_at| drained >= stop_at) {
                self.scheduler.lock().unwrap().expire_invocation(&lease);
                break WakeOutcome::Unknown {
                    reason: "os-expiration".into(),
                    drained_before_stop: drained,
                    interrupted_items: pending_outbox_items - drained,
                };
            }
            let next_elapsed = elapsed_ms.saturating_add(ms_per_item);
            if drained >= self.budget.max_items || next_elapsed > self.budget.max_duration_ms {
                break WakeOutcome::BudgetExhausted {
                    drained_count: drained,
                    remaining_items: pending_outbox_items - drained,
                };
            }
            elapsed_ms = next_elapsed;
            drained += 1;
        };

        let inv_result = match &outcome {
            WakeOutcome::Drained { .. } => InvocationResult::Done,
            WakeOutcome::Unknown { .. } => InvocationResult::Expired,
            WakeOutcome::BudgetExhausted { .. } => InvocationResult::Retry,
        };
        self.scheduler.lock().unwrap().finish_invocation(
            &lease,
            inv_result,
            wake_now.saturating_add(elapsed_ms),
            30_000,
        );
        self.wake_history.push((task_id.into(), outcome.clone()));
        Ok(outcome)
    }

    /// Executes an operation through `ModuleDoor` under `Binding::Real`, matching
    /// `BackgroundReducer`'s door trace alphabet (LLP 1172.008 E12).
    #[allow(clippy::too_many_arguments)]
    pub fn call_through_door(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        account_id: &str,
        operation: &str,
        args: BTreeMap<String, Json>,
        owner: u64,
        origin: CallOrigin,
    ) -> Result<DoorCallOutcome, DoorError> {
        if self.destroyed {
            return Err(DoorError::SessionDestroyed {
                session_id: self.session_id,
            });
        }
        let (ctx, admission) = door.admit_call(
            coords, PACKAGE_ID, operation, &args, owner, origin, false, true, false, None, None,
        )?;
        match admission {
            Admission::Acquired(_) | Admission::Inherited(_) => {}
            Admission::Queued(waiter) => {
                self.queued
                    .insert(ctx.request_id, (account_id.into(), operation.into(), args));
                return Ok(DoorCallOutcome::Queued {
                    request_id: ctx.request_id,
                    waiter,
                });
            }
        }
        let outcome = self.run_operation(account_id, operation, &args);
        let woken = door.deliver_reply(coords, ctx.request_id, &settled_reply(&outcome))?;
        let elsewhere = self.drain_woken(door, coords, woken);
        outcome.map(|value| DoorCallOutcome::Settled(value, elsewhere))
    }

    fn run_operation(
        &mut self,
        account_id: &str,
        operation: &str,
        args: &BTreeMap<String, Json>,
    ) -> Result<Json, DoorError> {
        let map_err = |err: BackgroundError| {
            let code = match &err {
                BackgroundError::UnknownTask(_) => "UNKNOWN_TASK",
                _ => "INVALID_CONSTRAINT",
            };
            DoorError::Custom {
                code: code.into(),
                message: format!("{err:?}"),
            }
        };
        match operation {
            "queryAvailability" => Ok(self.query_availability().to_json()),
            "requestSync" => {
                let request = OneShotSyncRequest {
                    task_id: args
                        .get("taskId")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string(),
                    min_delay_ms: args.get("minDelayMs").and_then(Json::as_u64).unwrap_or(0),
                };
                self.request_sync(account_id, request)
                    .map(|()| json!(true))
                    .map_err(map_err)
            }
            "registerSync" => {
                let registration = SyncRegistration {
                    task_id: args
                        .get("taskId")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                        .to_string(),
                    min_interval_ms: args
                        .get("minIntervalMs")
                        .and_then(Json::as_u64)
                        .unwrap_or(MIN_SYNC_INTERVAL_MS as u64),
                    constraints: TaskConstraints::default(),
                };
                self.register_sync(account_id, registration)
                    .map(|()| json!(true))
                    .map_err(map_err)
            }
            "unregisterSync" => {
                let task_id = args.get("taskId").and_then(Json::as_str).unwrap_or("");
                self.unregister_sync(task_id)
                    .map(|existed| json!(existed))
                    .map_err(map_err)
            }
            other => Err(DoorError::Custom {
                code: "UnknownOperation".into(),
                message: format!("unsupported background operation `{other}`"),
            }),
        }
    }

    pub fn drain_woken(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        woken: Woken,
    ) -> Woken {
        let mut elsewhere = Vec::new();
        let mut pending: VecDeque<(u64, LeaseId)> = woken.into();
        while let Some((request_id, lease)) = pending.pop_front() {
            let Some((account_id, operation, args)) = self.queued.remove(&request_id) else {
                if door.holds_grant(request_id, lease) {
                    elsewhere.push((request_id, lease));
                }
                continue;
            };
            let outcome = if self.destroyed {
                Err(DoorError::SessionDestroyed {
                    session_id: self.session_id,
                })
            } else {
                self.run_operation(&account_id, &operation, &args)
            };
            match door.deliver_reply(coords, request_id, &settled_reply(&outcome)) {
                Ok(more) => {
                    pending.extend(more);
                    self.resumed.push((request_id, outcome));
                }
                Err(err) => self.resumed.push((request_id, Err(err))),
            }
        }
        elsewhere
    }

    pub fn take_resumed(&mut self) -> Vec<(u64, Result<Json, DoorError>)> {
        std::mem::take(&mut self.resumed)
    }

    pub fn cancel_queued(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
        request_id: u64,
    ) -> Option<Woken> {
        self.queued.remove(&request_id)?;
        let woken = door.cancel_call(coords, request_id);
        Some(self.drain_woken(door, coords, woken))
    }

    pub fn destroy_through_door(
        &mut self,
        door: &mut ModuleDoor,
        coords: &mut HostCoordinatorRegistry,
    ) -> Woken {
        let mut woken = Vec::new();
        for request_id in std::mem::take(&mut self.queued).into_keys() {
            woken.extend(door.cancel_call(coords, request_id));
        }
        self.destroy();
        woken.retain(|&(id, lease)| door.holds_grant(id, lease));
        woken
    }

    /// Releases this session handle (refusing further calls on it) while keeping app-owned
    /// schedules intact (`LLP 1266.003` D4).
    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.wake_history.clear();
    }
}

fn settled_reply(outcome: &Result<Json, DoorError>) -> Result<Json, String> {
    match outcome {
        Ok(v) => Ok(v.clone()),
        Err(e) => Err(format!("{e:?}")),
    }
}
