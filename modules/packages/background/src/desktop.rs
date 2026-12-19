//! Windows and Linux power-aware `while-running` background scheduler (`LLP 1266.003`).
//!
//! Uses a single coalesced relative-delay timer while the desktop app is running (never
//! installing silent Windows Scheduled Tasks or Linux systemd user timers). Reconciles task
//! eligibility on power transitions and system resume, arms only future deadlines after a poll
//! (never spinning on constraint-gated or in-flight tasks), and supports snapshot persistence.

use crate::scheduler::{
    AppBackgroundScheduler, InvocationResult, ScheduleMutation, SchedulerSnapshot, WakeLease,
};
use crate::{
    availability_for_target, BackgroundAvailability, BackgroundError, BackgroundTaskDeclaration,
    NetworkConstraint, OneShotSyncRequest, SyncRegistration, TaskConstraints,
};
use exact_module_schema::Target;
use std::collections::BTreeSet;

/// Supported Rust desktop host platforms for the `while-running` background scheduler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopPlatform {
    Windows,
    Linux,
}

impl DesktopPlatform {
    pub fn target(self) -> Target {
        match self {
            Self::Windows => Target::Windows,
            Self::Linux => Target::Linux,
        }
    }
}

/// Live host power and connectivity snapshot polled or delivered by OS notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerState {
    pub on_battery: bool,
    pub low_power_mode: bool,
    pub connected: bool,
    pub metered_network: bool,
}

impl Default for PowerState {
    fn default() -> Self {
        Self {
            on_battery: false,
            low_power_mode: false,
            connected: true,
            metered_network: false,
        }
    }
}

/// Coalesced relative-delay timer contract implemented by desktop hosts and test doubles.
/// Passing relative `delay_ms` avoids any clock-domain mismatch between monotonic/boottime
/// and wall clocks.
pub trait DesktopWakeTimer {
    /// Arm a single coalesced wake `delay_ms` from now with OS tolerance `tolerance_ms`.
    fn arm(&mut self, delay_ms: u64, tolerance_ms: u64);
    /// Cancel any armed timer when no future background wake can be scheduled.
    fn disarm(&mut self);
}

/// App-owned desktop background scheduler (`while-running` lifetime).
pub struct DesktopBackgroundHost<T: DesktopWakeTimer> {
    platform: DesktopPlatform,
    scheduler: AppBackgroundScheduler,
    timer: T,
    power: PowerState,
    blocked_tasks: BTreeSet<String>,
    coalescing_tolerance_ms: u64,
    retry_backoff_ms: u64,
}

impl<T: DesktopWakeTimer> DesktopBackgroundHost<T> {
    pub const DEFAULT_COALESCING_TOLERANCE_MS: u64 = 15_000;
    pub const DEFAULT_RETRY_BACKOFF_MS: u64 = 30_000;

    pub fn new(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        timer: T,
    ) -> Self {
        Self {
            platform,
            scheduler: AppBackgroundScheduler::new(platform.target(), "", declarations),
            timer,
            power: PowerState::default(),
            blocked_tasks: BTreeSet::new(),
            coalescing_tolerance_ms: Self::DEFAULT_COALESCING_TOLERANCE_MS,
            retry_backoff_ms: Self::DEFAULT_RETRY_BACKOFF_MS,
        }
    }

    pub fn new_strict(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        timer: T,
    ) -> Self {
        Self {
            platform,
            scheduler: AppBackgroundScheduler::new_strict(platform.target(), "", declarations),
            timer,
            power: PowerState::default(),
            blocked_tasks: BTreeSet::new(),
            coalescing_tolerance_ms: Self::DEFAULT_COALESCING_TOLERANCE_MS,
            retry_backoff_ms: Self::DEFAULT_RETRY_BACKOFF_MS,
        }
    }

    pub fn from_snapshot(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
        timer: T,
        now_ms: u64,
    ) -> Self {
        Self::from_snapshot_at(platform, declarations, snapshot, timer, now_ms, None)
    }

    pub fn from_snapshot_at(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
        timer: T,
        now_ms: u64,
        now_wall_ms: Option<u64>,
    ) -> Self {
        let mut host = Self {
            platform,
            scheduler: AppBackgroundScheduler::from_snapshot_at(
                platform.target(),
                "",
                declarations,
                snapshot,
                Some(now_ms),
                now_wall_ms,
            ),
            timer,
            power: PowerState::default(),
            blocked_tasks: BTreeSet::new(),
            coalescing_tolerance_ms: Self::DEFAULT_COALESCING_TOLERANCE_MS,
            retry_backoff_ms: Self::DEFAULT_RETRY_BACKOFF_MS,
        };
        host.rearm_timer(now_ms);
        host
    }

    pub fn from_snapshot_strict_at(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        snapshot: SchedulerSnapshot,
        timer: T,
        now_ms: u64,
        now_wall_ms: Option<u64>,
    ) -> Self {
        let mut host = Self {
            platform,
            scheduler: AppBackgroundScheduler::from_snapshot_strict_at(
                platform.target(),
                "",
                declarations,
                snapshot,
                Some(now_ms),
                now_wall_ms,
            ),
            timer,
            power: PowerState::default(),
            blocked_tasks: BTreeSet::new(),
            coalescing_tolerance_ms: Self::DEFAULT_COALESCING_TOLERANCE_MS,
            retry_backoff_ms: Self::DEFAULT_RETRY_BACKOFF_MS,
        };
        host.rearm_timer(now_ms);
        host
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_snapshot_with_boot_at(
        platform: DesktopPlatform,
        declarations: Vec<BackgroundTaskDeclaration>,
        strict_declarations: bool,
        snapshot: SchedulerSnapshot,
        timer: T,
        now_ms: u64,
        now_wall_ms: Option<u64>,
        current_boot_id: Option<&str>,
    ) -> Self {
        let mut host = Self {
            platform,
            scheduler: AppBackgroundScheduler::from_snapshot_with_boot_at(
                platform.target(),
                "",
                declarations,
                strict_declarations,
                snapshot,
                Some(now_ms),
                now_wall_ms,
                current_boot_id,
            ),
            timer,
            power: PowerState::default(),
            blocked_tasks: BTreeSet::new(),
            coalescing_tolerance_ms: Self::DEFAULT_COALESCING_TOLERANCE_MS,
            retry_backoff_ms: Self::DEFAULT_RETRY_BACKOFF_MS,
        };
        host.rearm_timer(now_ms);
        host
    }

    pub fn snapshot(&self) -> SchedulerSnapshot {
        self.scheduler.snapshot()
    }

    pub fn snapshot_at(&self, now_ms: u64, now_wall_ms: Option<u64>) -> SchedulerSnapshot {
        self.scheduler.snapshot_at(Some(now_ms), now_wall_ms)
    }

    pub fn snapshot_with_boot(
        &self,
        now_ms: u64,
        now_wall_ms: Option<u64>,
        boot_id: Option<String>,
    ) -> SchedulerSnapshot {
        self.scheduler
            .snapshot_with_boot(Some(now_ms), now_wall_ms, boot_id)
    }

    pub fn query_availability(&self) -> BackgroundAvailability {
        availability_for_target(self.platform.target())
    }

    pub fn scheduler(&self) -> &AppBackgroundScheduler {
        &self.scheduler
    }

    pub fn timer(&self) -> &T {
        &self.timer
    }

    pub fn power_state(&self) -> PowerState {
        self.power
    }

    pub fn register_sync(
        &mut self,
        account_id: &str,
        registration: &SyncRegistration,
        now_ms: u64,
    ) -> Result<ScheduleMutation, BackgroundError> {
        let result = self
            .scheduler
            .register_sync(account_id, registration, now_ms)?;
        self.blocked_tasks.remove(&registration.task_id);
        self.rearm_timer(now_ms);
        Ok(result)
    }

    pub fn request_sync(
        &mut self,
        account_id: &str,
        request: &OneShotSyncRequest,
        now_ms: u64,
    ) -> Result<ScheduleMutation, BackgroundError> {
        let result = self.scheduler.request_sync(account_id, request, now_ms)?;
        self.blocked_tasks.remove(&request.task_id);
        self.rearm_timer(now_ms);
        Ok(result)
    }

    pub fn unregister_sync(&mut self, task_id: &str, now_ms: u64) -> bool {
        let existed = self.scheduler.unregister_sync(task_id);
        self.blocked_tasks.remove(task_id);
        self.rearm_timer(now_ms);
        existed
    }

    pub fn sign_out(&mut self, account_id: &str, now_ms: u64) -> (u64, Vec<String>) {
        let out = self.scheduler.sign_out(account_id);
        for id in &out.1 {
            self.blocked_tasks.remove(id);
        }
        self.rearm_timer(now_ms);
        out
    }

    /// Handles a coalesced timer fire or wake check at `now_ms`.
    /// Records tasks explicitly refused by power/network constraints in `blocked_tasks` so
    /// `rearm_timer` never spins on blocked work while still arming delay 0 for any unblocked
    /// due task or promoted in-flight successor.
    pub fn poll_due_wakes(&mut self, now_ms: u64) -> Vec<WakeLease> {
        let mut leases = Vec::new();
        let candidates: Vec<(String, String)> = self
            .scheduler
            .schedules()
            .values()
            .map(|s| (s.task_id.clone(), s.slot_id.clone()))
            .collect();
        let power = self.power;
        for (task_id, slot_id) in candidates {
            let mut refused_by_constraint = false;
            let lease =
                self.scheduler
                    .begin_slot_wake(&slot_id, now_ms, |constraints, is_one_shot| {
                        let ok = constraints_satisfied(constraints, power, is_one_shot);
                        if !ok {
                            refused_by_constraint = true;
                        }
                        ok
                    });
            if let Some(lease) = lease {
                self.blocked_tasks.remove(&lease.task_id);
                leases.push(lease);
            } else if refused_by_constraint {
                self.blocked_tasks.insert(task_id);
            }
        }
        self.rearm_timer(now_ms);
        leases
    }

    /// Updates host power/network state, clears blocked marks, and dispatches newly eligible tasks.
    pub fn on_power_change(&mut self, power: PowerState, now_ms: u64) -> Vec<WakeLease> {
        self.power = power;
        self.blocked_tasks.clear();
        self.poll_due_wakes(now_ms)
    }

    /// Reconciles task eligibility after host wake from sleep/suspend.
    pub fn on_system_resume(&mut self, now_ms: u64) -> Vec<WakeLease> {
        self.blocked_tasks.clear();
        self.poll_due_wakes(now_ms)
    }

    pub fn is_invocation_authorized(&self, lease: &WakeLease) -> bool {
        self.scheduler.is_invocation_authorized(lease)
    }

    pub fn finish_invocation(&mut self, lease: &WakeLease, result: InvocationResult, now_ms: u64) {
        self.scheduler
            .finish_invocation(lease, result, now_ms, self.retry_backoff_ms);
        self.blocked_tasks.remove(&lease.task_id);
        self.rearm_timer(now_ms);
    }

    fn rearm_timer(&mut self, now_ms: u64) {
        self.scheduler.clamp_backward_clock_drift(now_ms);
        if let Some(due_ms) = self
            .scheduler
            .next_armable_deadline_ms(now_ms, &self.blocked_tasks)
        {
            let delay_ms = due_ms.saturating_sub(now_ms);
            self.timer.arm(delay_ms, self.coalescing_tolerance_ms);
        } else {
            self.timer.disarm();
        }
    }
}

fn constraints_satisfied(
    constraints: &TaskConstraints,
    power: PowerState,
    is_one_shot: bool,
) -> bool {
    if constraints.requires_external_power() && power.on_battery {
        return false;
    }
    if power.low_power_mode && !is_one_shot {
        return false;
    }
    match constraints.network {
        NetworkConstraint::Any => true,
        NetworkConstraint::Connected => power.connected,
        NetworkConstraint::Unmetered => power.connected && !power.metered_network,
    }
}

/// Pure classifier matching Linux kernel `power_supply_is_system_supplied`: ignores
/// device-scoped supplies (`scope == "Device"`) and treats any online non-battery system
/// supply (e.g. `Mains`, `USB`, `USB_PD`, `USB_C`) as external AC power.
pub fn classify_linux_power_supplies<'a>(
    supplies: impl IntoIterator<Item = (&'a str, &'a str, bool)>,
) -> bool {
    let mut saw_system_battery = false;
    let mut external_online = false;
    for (scope, kind, online) in supplies {
        if scope.eq_ignore_ascii_case("Device") {
            continue;
        }
        if kind.eq_ignore_ascii_case("Battery") {
            saw_system_battery = true;
        } else if online {
            external_online = true;
        }
    }
    saw_system_battery && !external_online
}

/// Read sleep-aware `CLOCK_BOOTTIME` milliseconds from Linux `/proc/uptime` without `unsafe`.
#[cfg(target_os = "linux")]
pub fn linux_boottime_ms() -> Option<u64> {
    let raw = std::fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = raw.split_whitespace().next()?.parse().ok()?;
    if secs.is_finite() && secs >= 0.0 {
        Some((secs * 1000.0) as u64)
    } else {
        None
    }
}

/// Probe Linux system AC power status from `/sys/class/power_supply` without `unsafe`.
#[cfg(target_os = "linux")]
pub fn linux_probe_power_state(
    connected: bool,
    metered_network: bool,
    low_power_mode: bool,
) -> PowerState {
    let mut entries_buf: Vec<(String, String, bool)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let path = entry.path();
            let scope = std::fs::read_to_string(path.join("scope"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            let kind = std::fs::read_to_string(path.join("type"))
                .unwrap_or_default()
                .trim()
                .to_owned();
            let online = std::fs::read_to_string(path.join("online"))
                .unwrap_or_default()
                .trim()
                == "1";
            entries_buf.push((scope, kind, online));
        }
    }
    let on_battery = classify_linux_power_supplies(
        entries_buf
            .iter()
            .map(|(s, k, o)| (s.as_str(), k.as_str(), *o)),
    );
    PowerState {
        on_battery,
        low_power_mode,
        connected,
        metered_network,
    }
}
