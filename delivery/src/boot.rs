#[cfg(test)]
#[path = "boot_tests.rs"]
mod tests;

use crate::record::{self, BootRecord};
use crate::store::BinarySelection;
use crate::{ActiveRelease, Delivery, Error, Generation, QuarantinedRelease, Result};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

pub const STABILITY_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BootId(pub(crate) u64);

/// The host's classification of the matching prior boot attempt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PriorTermination {
    #[default]
    Unknown,
    OsTermination(BootId),
}

#[derive(Debug, Eq, PartialEq)]
pub struct Launch {
    pub active: ActiveRelease,
    pub boot_id: Option<BootId>,
    activation_epoch: u64,
}

/// A suspended launch can resume only against the store that issued it.
pub struct SuspendedLaunch {
    root: PathBuf,
    active: ActiveRelease,
    boot_id: Option<BootId>,
    activation_epoch: u64,
}

/// A refused suspension returns the generation with its pin still held.
#[derive(thiserror::Error)]
#[error("could not suspend delivery launch: {error}")]
pub struct SuspendError {
    #[source]
    pub error: Error,
    pub generation: Generation,
}

impl std::fmt::Debug for SuspendError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("SuspendError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

pub(crate) struct LaunchOwner {
    activation: u64,
    id: BootId,
    _lease: record::Lock,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Attempt {
    id: BootId,
    stage: BootStage,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
enum BootStage {
    PreFirstPixel { armed: bool, crashed: bool },
    PostFirstPixel { first_pixel_ms: u64, crashed: bool },
    Closed,
}

/// A pre-opened marker for a single boot. The host retains it through the signal handler.
pub struct CrashMarker {
    file: File,
    first_pixel_ms: Option<u64>,
}

impl CrashMarker {
    /// Writes a one-byte flag and an eight-byte little-endian timestamp using
    /// the pre-opened descriptor on Unix. Supply the same
    /// monotonic clock as first pixel. The host keeps this handle alive throughout the call.
    /// A marker opened before first pixel is classified against the durable pixel time on read.
    pub fn mark(&self, now_ms: u64) -> bool {
        if self
            .first_pixel_ms
            .is_some_and(|first| !inside_window(first, now_ms))
        {
            return false;
        }
        let mut stamp = [1; 9];
        stamp[1..].copy_from_slice(&now_ms.to_le_bytes());
        #[cfg(unix)]
        loop {
            match rustix::io::pwrite(&self.file, &stamp, 8) {
                Err(rustix::io::Errno::INTR) => continue,
                result => return result == Ok(stamp.len()),
            }
        }
        #[cfg(windows)]
        return std::os::windows::fs::FileExt::seek_write(&self.file, &stamp, 8)
            .is_ok_and(|n| n == stamp.len());
    }
}

fn inside_window(first_pixel_ms: u64, now_ms: u64) -> bool {
    now_ms
        .checked_sub(first_pixel_ms)
        .is_some_and(|elapsed| elapsed < STABILITY_MS)
}

impl Delivery {
    /// Writes the boot attempt before returning the generation that may run.
    pub fn begin_launch(&mut self, schema_version: u32) -> Result<Launch> {
        self.begin_launch_with_termination(schema_version, PriorTermination::Unknown)
    }

    /// Begins a launch with the host's classification of the prior attempt.
    pub fn begin_launch_with_termination(
        &mut self,
        schema_version: u32,
        prior: PriorTermination,
    ) -> Result<Launch> {
        let (lock, boot) = self.lock_open_boot()?;
        self.begin_launch_locked(lock, boot, schema_version, prior)
    }

    pub(crate) fn begin_launch_locked(
        &mut self,
        lock: record::Lock,
        before: BootRecord,
        schema_version: u32,
        prior: PriorTermination,
    ) -> Result<Launch> {
        self.begin_checked(lock, before, schema_version, prior, None)
    }

    pub(crate) fn begin_checked(
        &mut self,
        lock: record::Lock,
        before: BootRecord,
        schema_version: u32,
        prior: PriorTermination,
        mut admit: Option<&mut dyn FnMut(Result<Generation>) -> bool>,
    ) -> Result<Launch> {
        let original = admit.is_some().then(|| before.clone());
        let (mut lock, mut boot, binary) = self.check_binary(lock, before, Some(schema_version))?;
        if matches!(binary, BinarySelection::EmbeddedOnly) {
            if !self.embedded.reads(schema_version) {
                return Err(Error::Schema("embedded bundle cannot read on-disk state"));
            }
            if let Some(check) = admit.take() {
                drop(lock);
                if !check(self.preview(None)) {
                    return Err(Error::LaunchRefused);
                }
            }
            self.launch_owner = None;
            return Ok(Launch {
                active: ActiveRelease::Embedded,
                boot_id: None,
                activation_epoch: boot.activation,
            });
        }
        let upgraded = matches!(binary, BinarySelection::Changed { .. });
        let was_active = boot.active.is_some();
        let mut lease = None;
        let mut owner = self
            .launch_owner
            .as_ref()
            .filter(|owner| owner.activation == boot.activation);
        if let Some(active) = boot.active {
            if let Some(current) = owner {
                if boot.pending.as_ref().is_some_and(|attempt| {
                    attempt.id == current.id && !matches!(attempt.stage, BootStage::Closed)
                }) {
                    if !active.schema.reads(schema_version) {
                        return Err(Error::Schema("selected release cannot read on-disk state"));
                    }
                    if upgraded {
                        self.write_boot(&boot)?;
                    }
                    return Ok(Launch {
                        active: boot.selection(),
                        boot_id: Some(current.id),
                        activation_epoch: boot.activation,
                    });
                }
            } else {
                lease = self.launch_lease(boot.activation)?;
                if lease.is_none() {
                    if !active.schema.reads(schema_version) {
                        return Err(Error::Schema("selected release cannot read on-disk state"));
                    }
                    if upgraded {
                        self.write_boot(&boot)?;
                    }
                    self.launch_owner = None;
                    return Ok(Launch {
                        active: boot.selection(),
                        boot_id: None,
                        activation_epoch: boot.activation,
                    });
                }
            }
        }
        if let Some(attempt) = &boot.pending {
            boot.abnormal = if self.abnormal(attempt, prior)? {
                boot.abnormal.saturating_add(1)
            } else {
                0
            };
        }
        let mut quarantine = None;
        if boot.abnormal >= 2 {
            quarantine = self.demote(&mut boot, "abnormal-exits", schema_version)?;
            if quarantine.is_some() {
                owner = None;
                lease = if boot.active.is_some() {
                    Some(
                        self.launch_lease(boot.activation)?
                            .ok_or(Error::StaleBoot)?,
                    )
                } else {
                    None
                };
            }
        }
        // Keep the provisional activation lease but never hold the store
        // transaction while the host reads assets or resolves a destination.
        if let (Some(check), Some(original)) = (admit, original) {
            drop(lock);
            let accepted = check(self.preview(boot.active));
            let (again, current) = self.lock_open_boot()?;
            if current != original {
                return Err(Error::StaleRelease);
            }
            if !accepted {
                return Err(Error::LaunchRefused);
            }
            lock = again;
        }
        let _transaction = lock;
        let boot_id = if let Some(active) = &boot.active {
            if !active.schema.reads(schema_version) {
                return Err(Error::Schema("selected release cannot read on-disk state"));
            }
            boot.last_boot_id = boot
                .last_boot_id
                .checked_add(1)
                .ok_or(Error::BootIdExhausted)?;
            let id = BootId(boot.last_boot_id);
            if boot.abnormal >= 2 {
                boot.failed_recovery = Some(id);
                boot.abnormal = 0;
            }
            boot.pending = Some(Attempt {
                id,
                stage: BootStage::PreFirstPixel {
                    armed: true,
                    crashed: false,
                },
            });
            Some(id)
        } else {
            if !self.embedded.reads(schema_version) {
                return Err(Error::Schema("embedded bundle cannot read on-disk state"));
            }
            None
        };
        if let Some(quarantine) = quarantine {
            record::write(&self.quarantine_path(boot.quarantine), &quarantine)?;
        }
        if was_active || upgraded {
            self.write_boot(&boot)?;
        }
        if let Some(id) = boot_id {
            if let Some(lease) = lease {
                self.launch_owner = Some(LaunchOwner {
                    activation: boot.activation,
                    id,
                    _lease: lease,
                });
            } else if owner.is_some() {
                self.launch_owner
                    .as_mut()
                    .expect("launch owner holds the lease")
                    .id = id;
            }
        } else {
            self.launch_owner = None;
        }
        Ok(Launch {
            active: boot.selection(),
            boot_id,
            activation_epoch: boot.activation,
        })
    }

    /// Prepare outside this lock. Only an unclaimed activation with the running
    /// mount as its actual recovery can be adopted (LLP 1265.006.000 D2).
    pub(crate) fn live_selection(
        &self,
        running: ActiveRelease,
        expected: ActiveRelease,
        version: u32,
    ) -> Result<(record::Lock, BootRecord)> {
        let (lock, boot, binary) = self.lock_boot(Some(version))?;
        let selected = boot.active.ok_or(Error::StaleRelease)?;
        let (fallback, schema) = boot
            .healthy
            .map_or((ActiveRelease::Embedded, self.embedded), |r| {
                (ActiveRelease::Staged(r.id), r.schema)
            });
        if !matches!(binary, BinarySelection::Current)
            || boot.selection() != expected
            || running == expected
            || fallback != running
            || boot.stable
            || boot.pending.is_some()
            || boot.abnormal != 0
        {
            return Err(Error::StaleRelease);
        }
        if schema != selected.schema || schema.writes != version {
            return Err(Error::Schema(
                "live replacement requires the same on-disk schema",
            ));
        }
        Ok((lock, boot))
    }

    pub(crate) fn begin_live(
        &mut self,
        running: ActiveRelease,
        expected: ActiveRelease,
        version: u32,
        epoch: u64,
    ) -> Result<(Launch, CrashMarker)> {
        let (lock, boot) = self.live_selection(running, expected, version)?;
        if boot.activation != epoch {
            return Err(Error::StaleRelease);
        }
        // Open the marker before committing so a failed open cannot strand
        // the new launch. This activation has no outstanding boot attempt.
        let id = BootId(
            boot.last_boot_id
                .checked_add(1)
                .ok_or(Error::BootIdExhausted)?,
        );
        let marker = self.open_crash_marker_file(id, None)?;
        let launch = self.begin_launch_locked(lock, boot, version, PriorTermination::Unknown)?;
        if launch.boot_id != Some(id) || launch.active != expected {
            return Err(Error::StaleBoot);
        }
        Ok((launch, marker))
    }

    fn launch_lease(&self, activation: u64) -> Result<Option<record::Lock>> {
        let path = self.root.join(format!("launch-{activation}.lock"));
        record::try_lock(record::lock_file(&path)?, false)
    }

    fn owned_attempt<'a>(&self, boot: &'a mut BootRecord, id: BootId) -> Result<&'a mut Attempt> {
        if self
            .launch_owner
            .as_ref()
            .is_none_or(|owner| owner.activation != boot.activation || owner.id != id)
        {
            return Err(Error::StaleBoot);
        }
        pending(boot, id)
    }

    pub fn mark_first_pixel(&mut self, id: BootId, now_ms: u64) -> Result<()> {
        self.change_boot(id, |_, attempt| {
            let BootStage::PreFirstPixel { crashed, .. } = attempt.stage else {
                return Err(Error::BootStage);
            };
            attempt.stage = BootStage::PostFirstPixel {
                first_pixel_ms: now_ms,
                crashed,
            };
            Ok(())
        })
    }

    pub fn crash_marker(&self, id: BootId) -> Result<CrashMarker> {
        self.open_crash_marker_if_open(id)?.ok_or(Error::BootStage)
    }

    pub(crate) fn open_crash_marker_if_open(&self, id: BootId) -> Result<Option<CrashMarker>> {
        let (_lock, mut boot, _) = self.lock_boot(None)?;
        let first_pixel_ms = match self.owned_attempt(&mut boot, id)?.stage {
            BootStage::PreFirstPixel { .. } => None,
            BootStage::PostFirstPixel { first_pixel_ms, .. } => Some(first_pixel_ms),
            BootStage::Closed => return Ok(None),
        };
        self.open_crash_marker_file(id, first_pixel_ms).map(Some)
    }

    fn open_crash_marker_file(
        &self,
        id: BootId,
        first_pixel_ms: Option<u64>,
    ) -> Result<CrashMarker> {
        let path = self.root.join("crash");
        if self.marker(id)?.is_none() {
            let mut bytes = [0; 17];
            bytes[..8].copy_from_slice(&id.0.to_le_bytes());
            record::write_bytes(&path, &bytes)?;
        }
        Ok(CrashMarker {
            file: record::open_existing(&path, true)?.ok_or(Error::StaleBoot)?,
            first_pixel_ms,
        })
    }

    /// Records a synchronous crash classification supplied by the host.
    pub fn mark_abnormal_exit(&mut self, id: BootId, now_ms: u64) -> Result<()> {
        self.change_boot(id, |_, attempt| {
            match &mut attempt.stage {
                BootStage::PreFirstPixel { crashed, .. } => *crashed = true,
                BootStage::PostFirstPixel {
                    first_pixel_ms,
                    crashed,
                } => {
                    let elapsed = now_ms.checked_sub(*first_pixel_ms).ok_or(Error::BootTime)?;
                    *crashed |= elapsed < STABILITY_MS;
                }
                BootStage::Closed => {}
            }
            Ok(())
        })
    }

    pub fn mark_clean_exit(&mut self, id: BootId) -> Result<()> {
        self.change_boot(id, |boot, attempt| {
            attempt.stage = BootStage::Closed;
            boot.abnormal = 0;
            Ok(())
        })?;
        self.launch_owner = None;
        Ok(())
    }

    pub fn mark_backgrounded(&mut self, id: BootId) -> Result<()> {
        self.change_boot(id, |_, attempt| {
            if let BootStage::PreFirstPixel { armed, .. } = &mut attempt.stage {
                *armed = false;
            }
            Ok(())
        })?;
        self.launch_owner = None;
        Ok(())
    }

    /// Persists background state and relinquishes the launch and generation locks.
    pub fn suspend(
        &mut self,
        launch: &Launch,
        generation: Generation,
    ) -> std::result::Result<SuspendedLaunch, SuspendError> {
        if let Some(id) = launch.boot_id {
            if let Err(error) = self.mark_backgrounded(id) {
                return Err(SuspendError { error, generation });
            }
        }
        drop(generation);
        Ok(SuspendedLaunch {
            root: self.root.clone(),
            active: launch.active,
            boot_id: launch.boot_id,
            activation_epoch: launch.activation_epoch,
        })
    }

    /// Releases the locks immediately and leaves the durable attempt for the next launch to classify.
    pub fn abandon_launch(&mut self, launch: &Launch, generation: Generation) {
        if self.launch_owner.as_ref().is_some_and(|owner| {
            Some(owner.id) == launch.boot_id && owner.activation == launch.activation_epoch
        }) {
            self.launch_owner = None;
        }
        drop(generation);
    }

    /// Reopens the verified generation and re-arms a still-current boot attempt.
    pub fn resume(
        &mut self,
        suspended: &SuspendedLaunch,
        schema_version: u32,
    ) -> Result<Generation> {
        if suspended.root != self.root {
            return Err(Error::StoreOwner);
        }
        let generation = self.open_generation(suspended.active)?;
        let (_lock, mut boot, binary) = self.lock_selection(None)?;
        if boot.activation != suspended.activation_epoch
            || self.launch_selection(&boot, &binary) != suspended.active
        {
            return Err(Error::StaleRelease);
        }
        let schema = match suspended.active {
            ActiveRelease::Embedded => self.embedded,
            ActiveRelease::Staged(_) => boot.active.ok_or(Error::StaleRelease)?.schema,
        };
        if !schema.reads(schema_version) {
            return Err(Error::Schema("resumed release cannot read on-disk state"));
        }
        if let Some(id) = suspended.boot_id {
            let activation = boot.activation;
            let attempt = pending(&mut boot, id)?;
            let lease = self.launch_lease(activation)?.ok_or(Error::StaleBoot)?;
            if let BootStage::PreFirstPixel { armed, .. } = &mut attempt.stage {
                *armed = true;
                self.write_boot(&boot)?;
            }
            self.launch_owner = Some(LaunchOwner {
                activation,
                id,
                _lease: lease,
            });
        }
        Ok(generation)
    }

    pub fn mark_healthy(&mut self, id: BootId, now_ms: u64) -> Result<()> {
        self.change_boot(id, |boot, attempt| {
            let BootStage::PostFirstPixel {
                first_pixel_ms,
                crashed: false,
            } = attempt.stage
            else {
                return Err(Error::BootStage);
            };
            if self.marker_crashed(id, first_pixel_ms)? {
                return Err(Error::BootStage);
            }
            if now_ms.checked_sub(first_pixel_ms).ok_or(Error::BootTime)? < STABILITY_MS {
                return Err(Error::BootTime);
            }
            boot.stable = true;
            boot.abnormal = 0;
            attempt.stage = BootStage::Closed;
            Ok(())
        })
    }

    pub fn report_unhealthy(
        &mut self,
        id: BootId,
        reason: &str,
        schema_version: u32,
        now_ms: u64,
    ) -> Result<ActiveRelease> {
        self.report_unhealthy_launch(id, reason, schema_version, Some(now_ms), false)
            .map(|launch| launch.active)
    }

    /// A constructor refusal has no pixel clock. Only the owner of an armed
    /// attempt can report it. Timed reports retain the live mount and health rules.
    pub(crate) fn report_unhealthy_launch(
        &mut self,
        id: BootId,
        reason: &str,
        schema_version: u32,
        now_ms: Option<u64>,
        live: bool,
    ) -> Result<Launch> {
        let (lock, mut boot, _) = self.lock_boot(None)?;
        match self.owned_attempt(&mut boot, id)?.stage {
            BootStage::PreFirstPixel { armed: true, .. } if live || now_ms.is_none() => {}
            BootStage::PostFirstPixel { first_pixel_ms, .. } => {
                let now_ms = now_ms.ok_or(Error::BootStage)?;
                if !inside_window(first_pixel_ms, now_ms) {
                    return Err(Error::BootTime);
                }
            }
            _ => return Err(Error::BootStage),
        }
        let quarantine = self
            .demote(&mut boot, reason, schema_version)?
            .ok_or(Error::Schema("recovery cannot read on-disk state"))?;
        record::write(&self.quarantine_path(boot.quarantine), &quarantine)?;
        // A refused session never opened. The fallback must pass the same check
        // under its own lease before the host can present a frame.
        if now_ms.is_none() && boot.active.is_some() {
            return self.begin_launch_locked(lock, boot, schema_version, PriorTermination::Unknown);
        }
        self.write_boot(&boot)?;
        self.launch_owner = None;
        Ok(Launch {
            active: boot.selection(),
            boot_id: None,
            activation_epoch: boot.activation,
        })
    }

    fn change_boot(
        &self,
        id: BootId,
        change: impl FnOnce(&mut BootRecord, &mut Attempt) -> Result<()>,
    ) -> Result<()> {
        let (_lock, mut boot, _) = self.lock_boot(None)?;
        self.owned_attempt(&mut boot, id)?;
        let mut attempt = boot.pending.take().ok_or(Error::StaleBoot)?;
        change(&mut boot, &mut attempt)?;
        boot.pending = Some(attempt);
        self.write_boot(&boot)
    }

    fn demote(
        &self,
        boot: &mut BootRecord,
        reason: &str,
        schema_version: u32,
    ) -> Result<Option<QuarantinedRelease>> {
        let release = boot.active.ok_or(Error::BootStage)?.id;
        let fallback = boot.healthy.and_then(|previous| {
            if previous.id != release && previous.schema.reads(schema_version) {
                self.verify_recovery(previous)
                    .ok()
                    .map(|pin| (previous, pin))
            } else {
                None
            }
        });
        if fallback.is_none() && !self.embedded.reads(schema_version) {
            return Ok(None);
        }
        boot.quarantine = boot.quarantine.checked_add(1).ok_or(Error::LaunchRecord)?;
        boot.healthy = None;
        boot.active = fallback.as_ref().map(|(release, _)| *release);
        boot.stable = fallback.is_some();
        boot.next_activation()?;
        Ok(Some(QuarantinedRelease {
            release,
            reason: reason.into(),
        }))
    }

    fn abnormal(&self, attempt: &Attempt, prior: PriorTermination) -> Result<bool> {
        Ok(match attempt.stage {
            BootStage::PreFirstPixel { armed, crashed } => {
                crashed
                    || (armed && prior != PriorTermination::OsTermination(attempt.id))
                    || self.marker(attempt.id)?.flatten().is_some()
            }
            BootStage::PostFirstPixel {
                first_pixel_ms,
                crashed,
            } => crashed || self.marker_crashed(attempt.id, first_pixel_ms)?,
            BootStage::Closed => false,
        })
    }

    fn marker_crashed(&self, id: BootId, first_pixel_ms: u64) -> Result<bool> {
        Ok(self
            .marker(id)?
            .flatten()
            .is_some_and(|now| now < first_pixel_ms || inside_window(first_pixel_ms, now)))
    }

    fn marker(&self, id: BootId) -> Result<Option<Option<u64>>> {
        let Some(mut file) = record::open(&self.root.join("crash"))? else {
            return Ok(None);
        };
        let mut bytes = [0; 17];
        file.read_exact(&mut bytes)?;
        Ok((bytes[..8] == id.0.to_le_bytes())
            .then(|| (bytes[8] == 1).then(|| u64::from_le_bytes(bytes[9..].try_into().unwrap()))))
    }
}

fn pending(boot: &mut BootRecord, id: BootId) -> Result<&mut Attempt> {
    boot.pending
        .as_mut()
        .filter(|attempt| attempt.id == id)
        .ok_or(Error::StaleBoot)
}
