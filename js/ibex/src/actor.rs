//! Mode 2 stateful data actor runtime over `ibex3` (`LLP 1209.001` D1/D2, `LLP 1192` D1/D4).
//!
//! Each actor runtime owns one isolated `IbexEngine`, binds strictly to an
//! `account_partition_epoch`, enforces grant-checked outbound origins, provides a
//! deterministic timer wheel for `DrivenVerify` (`--seed`), and obeys `LLP 1192` D4
//! orderly shutdown (`begin_shutdown` refuses new work and drops all VM state).

use crate::IbexEngine;
use exact_grants::{origin_of, Origin};
use exact_js_api::{
    CallOutcome, CallSignature, CompiledModule, EngineConfig, ExecutionMode, JsEngine, RuntimeFault,
};
use exact_plan::Value as PlanValue;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActorState {
    Running,
    ShuttingDown,
    Closed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledTimer {
    pub id: u64,
    pub fire_at_ms: i64,
    pub repeat_ms: Option<i64>,
    pub label: String,
}

/// Dedicated Mode 2 stateful actor runtime bound to one `account_partition_epoch`
/// (`LLP 1209.001` D1/D2).
pub struct IbexActorRuntime {
    mode: ExecutionMode,
    account_partition_epoch: u64,
    state: ActorState,
    engine: Option<IbexEngine>,
    allowed_origins: BTreeSet<Origin>,
    now_ms: i64,
    next_timer_id: u64,
    timers: BTreeMap<u64, ScheduledTimer>,
}

impl IbexActorRuntime {
    pub fn new(
        config: EngineConfig,
        account_partition_epoch: u64,
        mode: ExecutionMode,
        allowed_origins: impl IntoIterator<Item = String>,
    ) -> Result<Self, RuntimeFault> {
        let mut engine = IbexEngine::new(config)?;
        if matches!(mode, ExecutionMode::DrivenVerify | ExecutionMode::BuildBake) {
            engine.set_fixed_now_ms(Some(0));
        }
        let mut normalized_origins = BTreeSet::new();
        for raw in allowed_origins {
            let origin = parse_actor_origin(&raw).ok_or_else(|| RuntimeFault::BadArguments {
                detail: format!("invalid allowed origin: {raw}"),
            })?;
            normalized_origins.insert(origin);
        }
        Ok(Self {
            mode,
            account_partition_epoch,
            state: ActorState::Running,
            engine: Some(engine),
            allowed_origins: normalized_origins,
            now_ms: 0,
            next_timer_id: 1,
            timers: BTreeMap::new(),
        })
    }

    pub fn account_partition_epoch(&self) -> u64 {
        self.account_partition_epoch
    }

    pub fn state(&self) -> ActorState {
        self.state
    }

    pub fn mode(&self) -> ExecutionMode {
        self.mode
    }

    pub fn live_vm_count(&self) -> usize {
        self.engine.as_ref().map_or(0, JsEngine::live_vm_count)
    }

    /// Checks whether `origin` is permitted by this actor's declared network grants.
    pub fn check_origin_grant(&self, url: &str) -> Result<(), RuntimeFault> {
        if !matches!(
            self.mode,
            ExecutionMode::StatefulActor | ExecutionMode::DrivenVerify
        ) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "fetch".into(),
            });
        }
        let origin = parse_actor_origin(url).ok_or_else(|| RuntimeFault::BadArguments {
            detail: format!("invalid URL origin: {url}"),
        })?;
        if !self.allowed_origins.contains(&origin) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: format!("fetch({}://{}:{})", origin.scheme, origin.host, origin.port),
            });
        }
        Ok(())
    }

    /// Executes an actor turn fenced by `account_partition_epoch`.
    /// In `BuildBake` mode, any clock or entropy read taints and refuses the call (`LLP 1209.001` D1).
    pub fn call_turn(
        &mut self,
        epoch: u64,
        module: &CompiledModule,
        export: &str,
        args: &[PlanValue],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        if self.state != ActorState::Running {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: format!("actor is {:?} and refuses new turns", self.state),
            });
        }
        if epoch != self.account_partition_epoch {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: format!(
                    "stale account_partition_epoch {epoch} (active {})",
                    self.account_partition_epoch
                ),
            });
        }
        let engine = self
            .engine
            .as_mut()
            .ok_or_else(|| RuntimeFault::EngineRetired {
                prior_fault: "actor runtime closed".into(),
            })?;
        let outcome = engine.call_stateless(module, export, args, signature)?;
        if self.mode == ExecutionMode::BuildBake
            && (outcome.entropy_draws > 0 || outcome.clock_reads > 0)
        {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "render=build tainted by a clock or entropy read".into(),
            });
        }
        Ok(outcome)
    }

    /// Deterministic actor timer scheduling for `StatefulActor` / `DrivenVerify`.
    pub fn schedule_timer(
        &mut self,
        delay_ms: i64,
        repeat_ms: Option<i64>,
        label: impl Into<String>,
    ) -> Result<u64, RuntimeFault> {
        if self.state != ActorState::Running {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: "actor is shutting down".into(),
            });
        }
        if matches!(
            self.mode,
            ExecutionMode::StatelessCall | ExecutionMode::BuildBake
        ) {
            return Err(RuntimeFault::ForbiddenGlobal {
                name: "setTimeout".into(),
            });
        }
        let id = self.next_timer_id;
        self.next_timer_id = self.next_timer_id.saturating_add(1);
        let fire_at_ms = self.now_ms.saturating_add(delay_ms.max(0));
        self.timers.insert(
            id,
            ScheduledTimer {
                id,
                fire_at_ms,
                repeat_ms: repeat_ms.map(|r| r.max(1)),
                label: label.into(),
            },
        );
        Ok(id)
    }

    pub fn cancel_timer(&mut self, id: u64) -> bool {
        self.timers.remove(&id).is_some()
    }

    /// Advances the seekable actor clock and returns due timers in deterministic `(fire_at_ms, id)` order.
    pub fn advance_clock_ms(&mut self, delta_ms: i64) -> Vec<ScheduledTimer> {
        self.now_ms = self.now_ms.saturating_add(delta_ms.max(0));
        if let Some(engine) = &mut self.engine {
            engine.set_fixed_now_ms(Some(self.now_ms));
        }
        let mut due: Vec<ScheduledTimer> = self
            .timers
            .values()
            .filter(|t| t.fire_at_ms <= self.now_ms)
            .cloned()
            .collect();
        due.sort_by_key(|t| (t.fire_at_ms, t.id));
        for timer in &due {
            if let Some(period) = timer.repeat_ms {
                if let Some(entry) = self.timers.get_mut(&timer.id) {
                    entry.fire_at_ms = self.now_ms.saturating_add(period);
                }
            } else {
                self.timers.remove(&timer.id);
            }
        }
        due
    }

    /// Orderly `LLP 1192` D4 shutdown: refuses new turns, cancels pending timers, and drops the VM.
    pub fn begin_shutdown(&mut self) -> usize {
        self.state = ActorState::ShuttingDown;
        let cancelled = self.timers.len();
        self.timers.clear();
        self.engine = None;
        self.state = ActorState::Closed;
        cancelled
    }
}

fn parse_actor_origin(url: &str) -> Option<Origin> {
    let origin = origin_of(url).ok()?;
    matches!(origin.scheme.as_str(), "https" | "http" | "wss" | "ws").then_some(origin)
}
