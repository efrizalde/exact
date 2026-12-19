//! App-owned cross-platform background scheduling core (`LLP 1266.003`).
//!
//! Pure, deterministic state machine with injected clocks (zero sleeps, zero global state):
//! - Separates logical task IDs from physical OS slots (e.g. iOS `BGTaskScheduler` slots).
//! - Persistent round-robin fairness cursor per physical slot in stable sorted task-ID order
//!   (immune to clock drift).
//! - Idempotent recurring `register_sync` (repeated calls do not postpone eligibility) and
//!   coalescing one-shot `request_sync` that preserves successor demand arriving during execution.
//! - Durable `account_partition_epoch` sign-out fencing so stale invocations are refused even
//!   after disk cleanup failures or process death.
//! - Store-commit revision invalidation with deferred suspended-scene reconciliation.

use crate::{
    availability_for_target, validate_one_shot_request, validate_sync_registration,
    BackgroundError, BackgroundTaskDeclaration, OneShotSyncRequest, SyncRegistration,
    TaskConstraints,
};
use exact_module_schema::Target;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Private in-process identity shared by one `AppBackgroundScheduler` and its `WakeLease`s
/// (zero process-wide mutable state per `P12`).
#[derive(Clone, Debug)]
struct SchedulerIncarnation(Arc<()>);

impl SchedulerIncarnation {
    fn fresh() -> Self {
        Self(Arc::new(()))
    }
}

impl PartialEq for SchedulerIncarnation {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SchedulerIncarnation {}

/// Terminal outcome returned by a background task handler (`'done' | 'retry'`, or host expiration).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvocationResult {
    Done,
    Retry,
    Expired,
}

/// Persisted schedule state for one logical task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskScheduleState {
    pub task_id: String,
    pub account_id: String,
    pub account_partition_epoch: u64,
    pub slot_id: String,
    pub constraints: TaskConstraints,
    pub recurring_interval_ms: Option<u64>,
    pub next_recurring_due_ms: Option<u64>,
    pub one_shot_due_ms: Option<u64>,
    pub successor_one_shot_due_ms: Option<u64>,
    pub registration_token: u64,
}

impl TaskScheduleState {
    /// Earliest due timestamp across recurring and one-shot demand.
    pub fn earliest_due_ms(&self) -> Option<u64> {
        match (self.one_shot_due_ms, self.next_recurring_due_ms) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

/// Durable snapshot persisted across launches (schedules, slot fairness cursors, account epochs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchedulerSnapshot {
    pub schedules: BTreeMap<String, TaskScheduleState>,
    pub slot_cursors: BTreeMap<String, String>,
    pub account_epochs: BTreeMap<String, u64>,
    pub next_token: u64,
    #[serde(default)]
    pub captured_at_ms: Option<u64>,
    #[serde(default)]
    pub captured_wall_ms: Option<u64>,
    #[serde(default)]
    pub boot_id: Option<String>,
}

/// Authority lease handed to an active background invocation and verified at owner boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WakeLease {
    incarnation: SchedulerIncarnation,
    pub invocation_id: u64,
    pub task_id: String,
    pub slot_id: String,
    pub account_id: String,
    pub account_partition_epoch: u64,
    pub registration_token: u64,
}

/// Summary returned after mutating a task schedule so host adapters know what slot to arm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleMutation {
    pub slot_id: String,
    pub effective_interval_ms: Option<u64>,
    pub next_due_ms: Option<u64>,
    pub changed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveInvocation {
    invocation_id: u64,
    account_id: String,
    account_partition_epoch: u64,
    registration_token: u64,
    started_ms: u64,
    expired: bool,
    revoked: bool,
}

/// Single app-owned background scheduling coordinator (never owned by a UI scene).
pub struct AppBackgroundScheduler {
    incarnation: SchedulerIncarnation,
    target: Target,
    bundle_id: String,
    strict_declarations: bool,
    declared: BTreeMap<String, BackgroundTaskDeclaration>,
    schedules: BTreeMap<String, TaskScheduleState>,
    slot_cursors: BTreeMap<String, String>,
    account_epochs: BTreeMap<String, u64>,
    in_flight: BTreeMap<String, ActiveInvocation>,
    next_token: u64,
    next_invocation_id: u64,
}

impl AppBackgroundScheduler {
    pub fn new(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
    ) -> Self {
        let strict_declarations = !declarations.is_empty();
        Self::with_mode(target, bundle_id, declarations, strict_declarations)
    }

    /// Creates a scheduler that strictly refuses any task ID absent from `declarations`,
    /// including when `declarations` is empty (installed-app policy).
    pub fn new_strict(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
    ) -> Self {
        Self::with_mode(target, bundle_id, declarations, true)
    }

    fn with_mode(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        strict_declarations: bool,
    ) -> Self {
        let declared = declarations
            .into_iter()
            .map(|decl| (decl.id.clone(), decl))
            .collect();
        Self {
            incarnation: SchedulerIncarnation::fresh(),
            target,
            bundle_id: bundle_id.into(),
            strict_declarations,
            declared,
            schedules: BTreeMap::new(),
            slot_cursors: BTreeMap::new(),
            account_epochs: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            next_token: 1,
            next_invocation_id: 1,
        }
    }

    pub fn from_snapshot(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
    ) -> Self {
        let strict = !declarations.is_empty();
        Self::from_snapshot_with_mode(
            target,
            bundle_id,
            declarations,
            strict,
            snapshot,
            None,
            None,
            None,
        )
    }

    /// Restores a persisted snapshot, rebinding every schedule to current `declarations`
    /// (dropping retired tasks and recomputing physical slots/constraints), folding orphaned
    /// mid-wake successor demand into `one_shot_due_ms`, pruning retired account epochs, and
    /// rebasing deadlines only when the monotonic clock reset across a reboot (`now < captured_at`).
    pub fn from_snapshot_at(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
        now_ms: Option<u64>,
        now_wall_ms: Option<u64>,
    ) -> Self {
        let strict = !declarations.is_empty();
        Self::from_snapshot_with_mode(
            target,
            bundle_id,
            declarations,
            strict,
            snapshot,
            now_ms,
            now_wall_ms,
            None,
        )
    }

    /// Restores a persisted snapshot under strict manifest enforcement (even when `declarations`
    /// is empty, dropping all previously persisted tasks and refusing new undeclared ones).
    pub fn from_snapshot_strict_at(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
        now_ms: Option<u64>,
        now_wall_ms: Option<u64>,
    ) -> Self {
        Self::from_snapshot_with_mode(
            target,
            bundle_id,
            declarations,
            true,
            snapshot,
            now_ms,
            now_wall_ms,
            None,
        )
    }

    /// Restores a persisted snapshot with an explicit host boot-domain identifier (`current_boot_id`).
    /// When `snapshot.boot_id` and `current_boot_id` differ, deadlines are rebased via wall elapsed
    /// time even if the new boot's uptime is larger than `snapshot.captured_at_ms`.
    #[allow(clippy::too_many_arguments)]
    pub fn from_snapshot_with_boot_at(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        strict_declarations: bool,
        snapshot: SchedulerSnapshot,
        now_ms: Option<u64>,
        now_wall_ms: Option<u64>,
        current_boot_id: Option<&str>,
    ) -> Self {
        Self::from_snapshot_with_mode(
            target,
            bundle_id,
            declarations,
            strict_declarations,
            snapshot,
            now_ms,
            now_wall_ms,
            current_boot_id,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_snapshot_with_mode(
        target: Target,
        bundle_id: impl Into<String>,
        declarations: Vec<BackgroundTaskDeclaration>,
        strict_declarations: bool,
        snapshot: SchedulerSnapshot,
        now_ms: Option<u64>,
        now_wall_ms: Option<u64>,
        current_boot_id: Option<&str>,
    ) -> Self {
        let mut sched = Self::with_mode(target, bundle_id, declarations, strict_declarations);
        sched.account_epochs = snapshot.account_epochs;
        let wall_elapsed = match (snapshot.captured_wall_ms, now_wall_ms) {
            (Some(saved_wall), Some(cur_wall)) => cur_wall.saturating_sub(saved_wall),
            _ => 0,
        };
        let boot_changed = matches!(
            (snapshot.boot_id.as_deref(), current_boot_id),
            (Some(saved), Some(cur)) if saved != cur
        );
        // Rebase deadlines when monotonic time reset (`now < captured_at`) or the host reports a
        // different boot domain (`boot_changed`); preserve exact monotonic deadlines on the same boot.
        let rebase_due = |due: u64| -> u64 {
            match (snapshot.captured_at_ms, now_ms) {
                (Some(captured_at), Some(now)) if now < captured_at || boot_changed => {
                    let remaining = due.saturating_sub(captured_at);
                    now.saturating_add(remaining.saturating_sub(wall_elapsed))
                }
                _ => due,
            }
        };
        for (task_id, mut state) in snapshot.schedules {
            let current_epoch = sched
                .account_epochs
                .get(&state.account_id)
                .copied()
                .unwrap_or(0);
            if state.account_partition_epoch != current_epoch {
                continue;
            }
            let Ok((slot_id, constraints)) =
                sched.resolve_declaration(&task_id, Some(state.constraints.clone()))
            else {
                // Retired task ID no longer declared in the installed manifest.
                continue;
            };
            state.slot_id = slot_id;
            state.constraints = constraints;
            state.next_recurring_due_ms = state.next_recurring_due_ms.map(&rebase_due);
            state.one_shot_due_ms = state.one_shot_due_ms.map(&rebase_due);
            // `in_flight` is empty after restore, so fold any orphaned mid-wake successor into
            // `one_shot_due_ms` immediately so urgent demand is never delayed or lost.
            if let Some(successor) = state.successor_one_shot_due_ms.take().map(&rebase_due) {
                state.one_shot_due_ms = Some(
                    state
                        .one_shot_due_ms
                        .map_or(successor, |prev| prev.min(successor)),
                );
            }
            if state.earliest_due_ms().is_none() {
                continue;
            }
            sched.schedules.insert(task_id, state);
        }
        sched.slot_cursors = snapshot.slot_cursors;
        sched.next_token = snapshot.next_token.max(1);
        if let Some(now) = now_ms {
            sched.clamp_backward_clock_drift(now);
        }
        sched
    }

    pub fn snapshot(&self) -> SchedulerSnapshot {
        self.snapshot_with_boot(None, None, None)
    }

    pub fn snapshot_at(
        &self,
        captured_at_ms: Option<u64>,
        captured_wall_ms: Option<u64>,
    ) -> SchedulerSnapshot {
        self.snapshot_with_boot(captured_at_ms, captured_wall_ms, None)
    }

    pub fn snapshot_with_boot(
        &self,
        captured_at_ms: Option<u64>,
        captured_wall_ms: Option<u64>,
        boot_id: Option<String>,
    ) -> SchedulerSnapshot {
        SchedulerSnapshot {
            schedules: self.schedules.clone(),
            slot_cursors: self.slot_cursors.clone(),
            account_epochs: self.account_epochs.clone(),
            next_token: self.next_token,
            captured_at_ms,
            captured_wall_ms,
            boot_id,
        }
    }

    pub fn target(&self) -> Target {
        self.target
    }

    pub fn account_partition_epoch(&self, account_id: &str) -> u64 {
        self.account_epochs.get(account_id).copied().unwrap_or(0)
    }

    pub fn schedules(&self) -> &BTreeMap<String, TaskScheduleState> {
        &self.schedules
    }

    pub fn slot_cursor(&self, slot_id: &str) -> Option<&str> {
        self.slot_cursors.get(slot_id).map(String::as_str)
    }

    fn resolve_declaration(
        &self,
        task_id: &str,
        fallback_constraints: Option<TaskConstraints>,
    ) -> Result<(String, TaskConstraints), BackgroundError> {
        if let Some(decl) = self.declared.get(task_id) {
            let slot_id = if self.target == Target::Ios {
                decl.ios_physical_slot(&self.bundle_id).identifier
            } else {
                decl.id.clone()
            };
            return Ok((slot_id, decl.constraints.clone()));
        }
        if self.strict_declarations {
            return Err(BackgroundError::UnknownTask(task_id.to_owned()));
        }
        Ok((task_id.to_owned(), fallback_constraints.unwrap_or_default()))
    }

    fn bump_token(&mut self) -> u64 {
        let token = self.next_token;
        self.next_token = self.next_token.saturating_add(1);
        token
    }

    /// Idempotent recurring registration: repeating the same account and interval does NOT
    /// postpone `next_recurring_due_ms`. Enforces the host-specific recurring interval floor.
    pub fn register_sync(
        &mut self,
        account_id: &str,
        registration: &SyncRegistration,
        now_ms: u64,
    ) -> Result<ScheduleMutation, BackgroundError> {
        if account_id.trim().is_empty() {
            return Err(BackgroundError::InvalidConstraint(
                "account_id must be non-empty".into(),
            ));
        }
        validate_sync_registration(registration)?;
        let (slot_id, constraints) = self.resolve_declaration(
            &registration.task_id,
            Some(registration.constraints.clone()),
        )?;

        let floor = availability_for_target(self.target)
            .min_recurring_interval_ms
            .unwrap_or(0);
        let effective_interval_ms = registration.min_interval_ms.max(floor);
        let epoch = self.account_partition_epoch(account_id);

        if let Some(existing) = self.schedules.get(&registration.task_id) {
            if existing.account_id == account_id
                && existing.account_partition_epoch == epoch
                && existing.slot_id == slot_id
                && existing.constraints == constraints
                && existing.recurring_interval_ms == Some(effective_interval_ms)
                && existing.next_recurring_due_ms.is_some()
            {
                return Ok(ScheduleMutation {
                    slot_id: existing.slot_id.clone(),
                    effective_interval_ms: Some(effective_interval_ms),
                    next_due_ms: existing.earliest_due_ms(),
                    changed: false,
                });
            }
        }

        let existing_same_owner_token = self.schedules.get(&registration.task_id).and_then(|s| {
            (s.account_id == account_id && s.account_partition_epoch == epoch)
                .then_some(s.registration_token)
        });
        let token = existing_same_owner_token.unwrap_or_else(|| self.bump_token());
        let next_due = now_ms.saturating_add(effective_interval_ms);
        let entry = self
            .schedules
            .entry(registration.task_id.clone())
            .or_insert_with(|| TaskScheduleState {
                task_id: registration.task_id.clone(),
                account_id: account_id.to_owned(),
                account_partition_epoch: epoch,
                slot_id: slot_id.clone(),
                constraints: constraints.clone(),
                recurring_interval_ms: None,
                next_recurring_due_ms: None,
                one_shot_due_ms: None,
                successor_one_shot_due_ms: None,
                registration_token: token,
            });

        let account_changed =
            entry.account_id != account_id || entry.account_partition_epoch != epoch;
        entry.account_id = account_id.to_owned();
        entry.account_partition_epoch = epoch;
        entry.slot_id = slot_id.clone();
        entry.constraints = constraints;
        entry.recurring_interval_ms = Some(effective_interval_ms);
        entry.next_recurring_due_ms = Some(next_due);
        entry.registration_token = token;
        if account_changed {
            entry.one_shot_due_ms = None;
            entry.successor_one_shot_due_ms = None;
            if let Some(active) = self.in_flight.get_mut(&registration.task_id) {
                active.revoked = true;
            }
        }

        Ok(ScheduleMutation {
            slot_id,
            effective_interval_ms: Some(effective_interval_ms),
            next_due_ms: entry.earliest_due_ms(),
            changed: true,
        })
    }

    /// Coalescing one-shot demand. If `task_id` is currently executing for the same account
    /// and epoch, records successor demand so it is never lost when the active wake finishes.
    pub fn request_sync(
        &mut self,
        account_id: &str,
        request: &OneShotSyncRequest,
        now_ms: u64,
    ) -> Result<ScheduleMutation, BackgroundError> {
        if account_id.trim().is_empty() {
            return Err(BackgroundError::InvalidConstraint(
                "account_id must be non-empty".into(),
            ));
        }
        validate_one_shot_request(request)?;
        let (slot_id, constraints) = self.resolve_declaration(&request.task_id, None)?;
        let epoch = self.account_partition_epoch(account_id);
        let due_ms = now_ms.saturating_add(request.min_delay_ms);

        let same_active = self.in_flight.get(&request.task_id).is_some_and(|a| {
            !a.revoked && a.account_id == account_id && a.account_partition_epoch == epoch
        });

        let existing_token = if same_active {
            self.schedules
                .get(&request.task_id)
                .map(|s| s.registration_token)
        } else {
            None
        };
        let token = existing_token.unwrap_or_else(|| self.bump_token());

        let entry = self
            .schedules
            .entry(request.task_id.clone())
            .or_insert_with(|| TaskScheduleState {
                task_id: request.task_id.clone(),
                account_id: account_id.to_owned(),
                account_partition_epoch: epoch,
                slot_id: slot_id.clone(),
                constraints: constraints.clone(),
                recurring_interval_ms: None,
                next_recurring_due_ms: None,
                one_shot_due_ms: None,
                successor_one_shot_due_ms: None,
                registration_token: token,
            });

        let account_changed =
            entry.account_id != account_id || entry.account_partition_epoch != epoch;
        entry.account_id = account_id.to_owned();
        entry.account_partition_epoch = epoch;
        entry.slot_id = slot_id.clone();
        entry.constraints = constraints;
        if account_changed {
            entry.recurring_interval_ms = None;
            entry.next_recurring_due_ms = None;
            entry.one_shot_due_ms = Some(due_ms);
            entry.successor_one_shot_due_ms = None;
            entry.registration_token = token;
            if let Some(active) = self.in_flight.get_mut(&request.task_id) {
                active.revoked = true;
            }
        } else if same_active {
            entry.successor_one_shot_due_ms = Some(
                entry
                    .successor_one_shot_due_ms
                    .map_or(due_ms, |prev| prev.min(due_ms)),
            );
        } else {
            entry.one_shot_due_ms = Some(
                entry
                    .one_shot_due_ms
                    .map_or(due_ms, |prev| prev.min(due_ms)),
            );
            entry.registration_token = token;
        }

        Ok(ScheduleMutation {
            slot_id,
            effective_interval_ms: entry.recurring_interval_ms,
            next_due_ms: entry.earliest_due_ms().or(entry.successor_one_shot_due_ms),
            changed: true,
        })
    }

    /// Withdraws all demand (recurring and one-shot) for `task_id` and revokes active work.
    pub fn unregister_sync(&mut self, task_id: &str) -> bool {
        if let Some(active) = self.in_flight.get_mut(task_id) {
            active.revoked = true;
        }
        self.schedules.remove(task_id).is_some()
    }

    /// Sign-out fencing: increments durable `account_partition_epoch` BEFORE canceling active
    /// invocations and removing schedules for `account_id`. Returns `(new_epoch, removed_ids)`.
    pub fn sign_out(&mut self, account_id: &str) -> (u64, Vec<String>) {
        let next_epoch = self.account_partition_epoch(account_id).saturating_add(1);
        self.account_epochs
            .insert(account_id.to_owned(), next_epoch);
        for active in self.in_flight.values_mut() {
            if active.account_id == account_id {
                active.revoked = true;
            }
        }
        let removed: Vec<String> = self
            .schedules
            .iter()
            .filter(|(_, s)| s.account_id == account_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &removed {
            self.schedules.remove(id);
        }
        (next_epoch, removed)
    }

    /// Earliest due timestamp across all tasks sharing `slot_id`.
    pub fn next_slot_deadline_ms(&self, slot_id: &str) -> Option<u64> {
        self.schedules
            .values()
            .filter(|s| s.slot_id == slot_id)
            .filter_map(TaskScheduleState::earliest_due_ms)
            .min()
    }

    /// Earliest due timestamp across all registered tasks (for inspection).
    pub fn next_overall_deadline_ms(&self) -> Option<u64> {
        self.schedules
            .values()
            .filter_map(TaskScheduleState::earliest_due_ms)
            .min()
    }

    /// Earliest due timestamp safe to arm on an OS timer at `now_ms`.
    /// - Excludes in-flight tasks and retired-epoch schedules.
    /// - For tasks NOT in `blocked_tasks`, considers their `earliest_due_ms()` (so newly due or
    ///   promoted successor work arms immediately with delay 0).
    /// - For tasks IN `blocked_tasks` (due tasks explicitly refused by power/network constraints),
    ///   skips past-due timestamps (`<= now_ms`) so the timer never spins, while still considering
    ///   any strictly-future deadline (`> now_ms`) on that task.
    pub fn next_armable_deadline_ms(
        &self,
        now_ms: u64,
        blocked_tasks: &BTreeSet<String>,
    ) -> Option<u64> {
        self.schedules
            .values()
            .filter(|s| !self.in_flight.contains_key(&s.task_id))
            .filter(|s| self.account_partition_epoch(&s.account_id) == s.account_partition_epoch)
            .filter_map(|s| {
                if !blocked_tasks.contains(&s.task_id) {
                    s.earliest_due_ms()
                } else {
                    [s.one_shot_due_ms, s.next_recurring_due_ms]
                        .into_iter()
                        .flatten()
                        .filter(|&due| due > now_ms)
                        .min()
                }
            })
            .min()
    }

    /// Clamps stored recurring due times that are more than one interval ahead of `now_ms`
    /// (preventing indefinite delay after a backward wall-clock jump).
    pub fn clamp_backward_clock_drift(&mut self, now_ms: u64) {
        for sched in self.schedules.values_mut() {
            if let (Some(interval), Some(due)) =
                (sched.recurring_interval_ms, sched.next_recurring_due_ms)
            {
                let max_due = now_ms.saturating_add(interval);
                if due > max_due {
                    sched.next_recurring_due_ms = Some(max_due);
                }
            }
        }
    }

    /// Selects the next due, eligible task for `slot_id` using the persistent round-robin cursor
    /// in stable sorted logical-ID order, marks it in-flight, and returns its `WakeLease`.
    /// Only tasks with `earliest_due_ms() <= Some(now_ms)` are eligible so `minIntervalMs` is
    /// always respected even when multiple tasks with different intervals share one physical slot.
    pub fn begin_slot_wake<F>(
        &mut self,
        slot_id: &str,
        now_ms: u64,
        mut can_run: F,
    ) -> Option<WakeLease>
    where
        F: FnMut(&TaskConstraints, bool) -> bool,
    {
        self.clamp_backward_clock_drift(now_ms);
        let eligible: Vec<String> = self
            .schedules
            .values()
            .filter(|s| s.slot_id == slot_id)
            .filter(|s| !self.in_flight.contains_key(&s.task_id))
            .filter(|s| self.account_partition_epoch(&s.account_id) == s.account_partition_epoch)
            .filter(|s| {
                let Some(due) = s.earliest_due_ms() else {
                    return false;
                };
                if due > now_ms {
                    return false;
                }
                let is_one_shot = s.one_shot_due_ms.is_some_and(|d| d <= now_ms);
                can_run(&s.constraints, is_one_shot)
            })
            .map(|s| s.task_id.clone())
            .collect();
        if eligible.is_empty() {
            return None;
        }

        let chosen_id = match self.slot_cursors.get(slot_id) {
            Some(cursor) => eligible
                .iter()
                .find(|id| id.as_str() > cursor.as_str())
                .unwrap_or(&eligible[0])
                .clone(),
            None => eligible[0].clone(),
        };

        let lease = self.admit_chosen_task(chosen_id.clone(), now_ms)?;
        self.slot_cursors.insert(slot_id.to_owned(), chosen_id);
        Some(lease)
    }

    /// Admits one exact logical `task_id` if it is due, current-epoch, and not already in flight,
    /// without mutating slot cursors or settling any sibling sharing the same physical slot.
    pub fn begin_task_wake(&mut self, task_id: &str, now_ms: u64) -> Option<WakeLease> {
        self.clamp_backward_clock_drift(now_ms);
        if self.in_flight.contains_key(task_id) {
            return None;
        }
        {
            let sched = self.schedules.get(task_id)?;
            if self.account_partition_epoch(&sched.account_id) != sched.account_partition_epoch {
                return None;
            }
            let due = sched.earliest_due_ms()?;
            if due > now_ms {
                return None;
            }
        }
        self.admit_chosen_task(task_id.to_owned(), now_ms)
    }

    fn admit_chosen_task(&mut self, chosen_id: String, now_ms: u64) -> Option<WakeLease> {
        let sched = self.schedules.get(&chosen_id)?;
        let invocation_id = self.next_invocation_id;
        self.next_invocation_id = self.next_invocation_id.saturating_add(1);
        let lease = WakeLease {
            incarnation: self.incarnation.clone(),
            invocation_id,
            task_id: sched.task_id.clone(),
            slot_id: sched.slot_id.clone(),
            account_id: sched.account_id.clone(),
            account_partition_epoch: sched.account_partition_epoch,
            registration_token: sched.registration_token,
        };
        self.in_flight.insert(
            chosen_id,
            ActiveInvocation {
                invocation_id,
                account_id: lease.account_id.clone(),
                account_partition_epoch: lease.account_partition_epoch,
                registration_token: lease.registration_token,
                started_ms: now_ms,
                expired: false,
                revoked: false,
            },
        );
        Some(lease)
    }

    fn matches_active(&self, active: &ActiveInvocation, lease: &WakeLease) -> bool {
        lease.incarnation == self.incarnation
            && active.invocation_id == lease.invocation_id
            && active.account_id == lease.account_id
            && active.account_partition_epoch == lease.account_partition_epoch
            && active.registration_token == lease.registration_token
    }

    /// Implicit invocation authority check performed at every owner admission boundary.
    pub fn is_invocation_authorized(&self, lease: &WakeLease) -> bool {
        let Some(active) = self.in_flight.get(&lease.task_id) else {
            return false;
        };
        if active.revoked || active.expired || !self.matches_active(active, lease) {
            return false;
        }
        if self.account_partition_epoch(&lease.account_id) != lease.account_partition_epoch {
            return false;
        }
        let Some(sched) = self.schedules.get(&lease.task_id) else {
            return false;
        };
        sched.account_id == lease.account_id
            && sched.account_partition_epoch == lease.account_partition_epoch
            && sched.registration_token == lease.registration_token
    }

    /// Marks an active invocation expired immediately so no further commits can be admitted
    /// while still allowing `finish_invocation` to settle it with retry backoff.
    pub fn expire_invocation(&mut self, lease: &WakeLease) -> bool {
        if lease.incarnation != self.incarnation {
            return false;
        }
        let Some(active) = self.in_flight.get_mut(&lease.task_id) else {
            return false;
        };
        if active.invocation_id != lease.invocation_id
            || active.account_id != lease.account_id
            || active.account_partition_epoch != lease.account_partition_epoch
            || active.registration_token != lease.registration_token
            || active.revoked
            || active.expired
        {
            return false;
        }
        active.expired = true;
        true
    }

    /// Settles an active invocation, advancing recurring eligibility, promoting any successor
    /// one-shot demand that arrived during execution, and cleaning up completed one-shot tasks.
    /// Ignores stale or already-settled leases so an old wake can never mutate a newer schedule.
    pub fn finish_invocation(
        &mut self,
        lease: &WakeLease,
        result: InvocationResult,
        now_ms: u64,
        retry_backoff_ms: u64,
    ) -> Option<u64> {
        let is_active = self
            .in_flight
            .get(&lease.task_id)
            .is_some_and(|a| self.matches_active(a, lease));
        if !is_active {
            return self.next_slot_deadline_ms(&lease.slot_id);
        }
        let active = self.in_flight.remove(&lease.task_id).unwrap();
        if active.revoked {
            return self.next_slot_deadline_ms(&lease.slot_id);
        }

        let current_epoch = self.account_partition_epoch(&lease.account_id);
        let started_ms = active.started_ms;
        let effective_result = if active.expired {
            InvocationResult::Expired
        } else {
            result
        };
        let should_keep = self.schedules.get_mut(&lease.task_id).map(|sched| {
            let still_same_owner = sched.account_id == lease.account_id
                && sched.account_partition_epoch == lease.account_partition_epoch
                && current_epoch == lease.account_partition_epoch
                && sched.registration_token == lease.registration_token;
            if !still_same_owner {
                return true;
            }
            let had_due_one_shot = sched.one_shot_due_ms.is_some_and(|d| d <= started_ms);
            match effective_result {
                InvocationResult::Done => {
                    if had_due_one_shot {
                        sched.one_shot_due_ms = None;
                    }
                    if let Some(interval) = sched.recurring_interval_ms {
                        sched.next_recurring_due_ms = Some(now_ms.saturating_add(interval));
                    }
                }
                InvocationResult::Retry | InvocationResult::Expired => {
                    let retry_at = now_ms.saturating_add(retry_backoff_ms);
                    if had_due_one_shot || sched.recurring_interval_ms.is_none() {
                        sched.one_shot_due_ms = Some(retry_at);
                    }
                    if let Some(interval) = sched.recurring_interval_ms {
                        sched.next_recurring_due_ms =
                            Some(now_ms.saturating_add(retry_backoff_ms.min(interval)));
                    }
                }
            }
            if let Some(successor) = sched.successor_one_shot_due_ms.take() {
                sched.one_shot_due_ms = Some(
                    sched
                        .one_shot_due_ms
                        .map_or(successor, |prev| prev.min(successor)),
                );
            }
            sched.earliest_due_ms().is_some()
        });

        if should_keep == Some(false) {
            self.schedules.remove(&lease.task_id);
        }
        self.next_slot_deadline_ms(&lease.slot_id)
    }
}

/// Monotonic store-commit revision tracker driving foreground freshness (`LLP 1266.003`).
/// Only committed store writes advance the revision; background wake outcomes never do.
#[derive(Clone, Debug, Default)]
pub struct StoreRevisionTracker {
    revision: u64,
}

impl StoreRevisionTracker {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn record_commit(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }
}

/// Per-scene foreground freshness cursor.
/// Suspended scenes defer presentation until entering foreground, then advance their cursor
/// atomically with `(snapshot, revision)` so concurrent commits during reads are never missed.
#[derive(Clone, Debug, Default)]
pub struct SceneForegroundCursor {
    active: bool,
    seen_revision: u64,
}

impl SceneForegroundCursor {
    pub fn new(active: bool) -> Self {
        Self {
            active,
            seen_revision: 0,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn seen_revision(&self) -> u64 {
        self.seen_revision
    }

    pub fn suspend(&mut self) {
        self.active = false;
    }

    /// Returns `true` if this scene should immediately reconcile against `latest_revision`.
    /// Suspended scenes always defer presentation (`false`).
    pub fn should_reconcile(&self, latest_revision: u64) -> bool {
        self.active && latest_revision > self.seen_revision
    }

    /// Transitions the scene to foreground/active and reconciles if `latest_revision` is newer.
    /// `read_atomic` must read `(snapshot, committed_revision)` inside the store's read section;
    /// the cursor advances only to `committed_revision`, never past concurrent commits.
    pub fn enter_foreground<T, F>(
        &mut self,
        latest_revision: u64,
        read_atomic: F,
    ) -> Option<(T, u64)>
    where
        F: FnOnce() -> (T, u64),
    {
        self.active = true;
        if latest_revision <= self.seen_revision {
            return None;
        }
        let (snapshot, read_revision) = read_atomic();
        self.seen_revision = self.seen_revision.max(read_revision);
        Some((snapshot, read_revision))
    }

    /// Advances the cursor for an already-active scene using an atomic `(snapshot, revision)` read.
    pub fn reconcile_if_stale<T, F>(
        &mut self,
        latest_revision: u64,
        read_atomic: F,
    ) -> Option<(T, u64)>
    where
        F: FnOnce() -> (T, u64),
    {
        if !self.should_reconcile(latest_revision) {
            return None;
        }
        let (snapshot, read_revision) = read_atomic();
        self.seen_revision = self.seen_revision.max(read_revision);
        Some((snapshot, read_revision))
    }
}
