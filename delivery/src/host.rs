//! Session-scoped host delivery controller shared by native hosts
//! (LLP 1172.014 E1, E3, E4, E5; LLP 1193 D1; P11, P12).
#![forbid(unsafe_code)]

pub use crate::boot::STABILITY_MS;
use crate::{
    decode_hex, encode_hex, ActiveRelease, BinaryEnvelope, Blob, BlobDigest, BootId,
    BundleManifest, CrashMarker, Delivery, DeliveryBootstrap, EmbeddedBundle, Error, Generation,
    Launch, PriorTermination, ReleaseId, Result, Schema, SignedUpdate, SuspendedLaunch,
};
use exact_trust::{TrustError, TrustState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};

/// Converts a raw host-reported OS termination boot ID (`0` = unknown, `> 0` = OS kill of that boot).
pub fn prior_from_boot_id(prior_os_boot_id: u64) -> PriorTermination {
    if prior_os_boot_id > 0 {
        PriorTermination::OsTermination(BootId(prior_os_boot_id))
    } else {
        PriorTermination::Unknown
    }
}

/// Hard upper bound on serialized signed metadata JSON before parsing (16 roots + targets + timestamp + manifest + framing).
pub const METADATA_JSON_LIMIT: usize = 256 * 1024;
/// Hard upper bound on a single-document JSON [`SignedUpdateBundle`] before pre-signature parsing.
pub const BUNDLE_JSON_LIMIT: usize = 64 * 1024 * 1024;

/// JSON-serializable bootstrap root configuration carried in an opt-in app's `delivery.json`.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapTrust {
    pub domain: String,
    pub channel: String,
    pub root_version: u64,
    pub root_text: String,
    #[serde(default)]
    pub targets_seq_floor: u64,
    #[serde(default)]
    pub time_floor: u64,
}

impl BootstrapTrust {
    pub fn into_trust_state(self) -> TrustState {
        TrustState {
            domain: self.domain,
            channel: self.channel,
            root_version: self.root_version,
            root_bytes: self.root_text.into_bytes(),
            timestamp_seq_floor: 0,
            timestamp_sha256: None,
            timestamp_floor_keys: None,
            targets_seq_floor: self.targets_seq_floor,
            targets_sha256: [0; 32],
            time_floor: self.time_floor,
        }
    }
}

/// Complete per-session configuration supplied by an opted-in native host on launch.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostConfig {
    pub store_root: PathBuf,
    pub embedded_dir: PathBuf,
    pub envelope: BinaryEnvelope,
    pub embedded_schema: Schema,
    pub embedded_assets: BTreeMap<String, Blob>,
    pub bootstrap: BootstrapTrust,
    pub schema_version: u32,
}

/// Bounded signed metadata fetched and verified BEFORE downloading any content blobs.
/// Never carries a server-supplied clock (`now` is rejected by `deny_unknown_fields`).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedUpdateMetadata {
    #[serde(default)]
    pub root_chain: Vec<String>,
    pub timestamp: Option<String>,
    pub targets: String,
    pub manifest: String,
}

/// Single-document signed update payload (metadata + inline blobs).
/// Never carries a server-supplied clock (`now` is rejected by `deny_unknown_fields`).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignedUpdateBundle {
    #[serde(default)]
    pub root_chain: Vec<String>,
    pub timestamp: Option<String>,
    pub targets: String,
    pub manifest: String,
    #[serde(default)]
    pub blobs: BTreeMap<String, Vec<u8>>,
}

/// The crash marker a host's fault handler writes, shared with the session that arms it.
///
/// Every clone is the same slot. The session replaces or clears the marker under the slot's
/// lock and a writer holds that lock for its nine-byte write, so a descriptor is never closed
/// while it is written; the last clone, not the session, closes it. A fault handler keeps its
/// own clone until the handler is removed.
#[derive(Clone, Default)]
pub struct CrashMarkerSlot(Arc<Mutex<Option<CrashMarker>>>);

impl CrashMarkerSlot {
    /// Writes the armed marker without blocking or allocating. Returns `false` when no marker
    /// is armed, the stability window has passed, or the session holds the slot at this instant.
    pub fn mark(&self, now_ms: u64) -> bool {
        let marker = match self.0.try_lock() {
            Ok(marker) => marker,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        marker.as_ref().is_some_and(|marker| marker.mark(now_ms))
    }

    /// Whether a marker is armed for the current boot attempt.
    pub fn is_armed(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn set(&self, marker: Option<CrashMarker>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = marker;
    }
}

/// Session-owned OTA delivery and boot-health lifecycle controller (zero process-global state).
pub struct HostSession {
    store: Delivery,
    launch: Launch,
    generation: Option<Generation>,
    suspended: Option<SuspendedLaunch>,
    marker: CrashMarkerSlot,
    schema_version: u32,
    first_pixel_ms: Option<u64>,
    healthy: bool,
    live_attempt: Option<BootId>,
}

fn require_clock(now_secs: Option<u64>) -> Result<u64> {
    match now_secs {
        Some(secs) if secs > 0 => Ok(secs),
        _ => Err(Error::Trust(TrustError::ClockUnavailable)),
    }
}

impl HostSession {
    /// Opens the delivery store, resolves the active release (demoting after crash loops),
    /// and pins the active generation for verified on-demand asset reads.
    pub fn launch(config: HostConfig, prior: PriorTermination) -> Result<Self> {
        Self::launch_inner(config, prior, None)
    }

    /// Check caller input on the pinned selection before recording a boot
    /// attempt. Reject only caller mistakes. A broken asset or invalid app
    /// still needs ordinary startup failure accounting.
    pub fn launch_admitting(
        config: HostConfig,
        prior: PriorTermination,
        mut accepts: impl FnMut(&Generation) -> bool,
    ) -> Result<Self> {
        Self::launch_inner(config, prior, Some(&mut accepts))
    }

    fn launch_inner(
        config: HostConfig,
        prior: PriorTermination,
        accepts: Option<&mut dyn FnMut(&Generation) -> bool>,
    ) -> Result<Self> {
        let embedded = EmbeddedBundle {
            directory: config.embedded_dir,
            schema: config.embedded_schema,
            assets: Arc::new(config.embedded_assets),
        };
        let (mut store, lock, before) = Delivery::open_locked(
            &config.store_root,
            config.envelope,
            embedded,
            config.bootstrap.into_trust_state(),
        )?;
        let version = config.schema_version;
        let mut pinned = None;
        let launch = match accepts {
            None => store.begin_launch_locked(lock, before, version, prior)?,
            Some(check) => {
                let mut inspect = |candidate: Result<Generation>| {
                    let accepted = candidate.as_ref().map_or(true, &mut *check);
                    pinned = Some(candidate);
                    accepted
                };
                let launch =
                    store.begin_checked(lock, before, version, prior, Some(&mut inspect))?;
                // A different process can already own the selected boot.
                if pinned.is_none() {
                    let selected = store.open_generation(launch.active)?;
                    if !check(&selected) {
                        return Err(Error::LaunchRefused);
                    }
                    pinned = Some(Ok(selected));
                }
                launch
            }
        };
        let generation = pinned.unwrap_or_else(|| store.open_generation(launch.active))?;
        let marker = CrashMarkerSlot::default();
        if let Some(id) = launch.boot_id {
            marker.set(Some(store.crash_marker(id)?));
        }
        Ok(Self {
            store,
            launch,
            generation: Some(generation),
            suspended: None,
            marker,
            schema_version: version,
            first_pixel_ms: None,
            healthy: false,
            live_attempt: None,
        })
    }

    /// Parses a JSON [`HostConfig`] and opens a [`HostSession`].
    pub fn launch_json(config_json: &[u8], prior: PriorTermination) -> Result<Self> {
        let config: HostConfig = serde_json::from_slice(config_json)?;
        Self::launch(config, prior)
    }

    /// Parses a JSON [`HostConfig`], resolves a relative `store_root` under `base_dir`,
    /// and opens a [`HostSession`].
    pub fn launch_json_in(
        config_json: &[u8],
        base_dir: &Path,
        prior: PriorTermination,
    ) -> Result<Self> {
        let mut config: HostConfig = serde_json::from_slice(config_json)?;
        if config.store_root.is_relative() {
            config.store_root = base_dir.join(&config.store_root);
        }
        Self::launch(config, prior)
    }

    /// Expands the unified author-facing [`DeliveryBootstrap`] (`delivery.json`) with
    /// JSON-serialized `embedded_assets` map (`{ "<name>": { "sha256": [...], "bytes": N } }`)
    /// and host-specific container paths. The bootstrap is checked without the device clock
    /// ([`DeliveryBootstrap::parse_for_launch`]), so an expired embedded root still launches.
    pub fn launch_bootstrap_assets_json(
        bootstrap_json: &[u8],
        store_root: PathBuf,
        embedded_dir: PathBuf,
        embedded_assets_json: &[u8],
        prior: PriorTermination,
    ) -> Result<Self> {
        let assets: BTreeMap<String, Blob> =
            serde_json::from_slice(if embedded_assets_json.is_empty() {
                b"{}"
            } else {
                embedded_assets_json
            })?;
        let (bootstrap, _) = DeliveryBootstrap::parse_for_launch(bootstrap_json)?;
        let sv = bootstrap.schema_version;
        let schema = Schema {
            min_read: bootstrap.min_schema_version.unwrap_or(sv),
            max_read: sv,
            writes: sv,
        };
        let config = bootstrap.into_host_config(store_root, embedded_dir, schema, assets);
        Self::launch(config, prior)
    }

    /// Formats `stage_metadata_json` output as compact JSON for platform bridges.
    pub fn stage_metadata_reply_json(
        &mut self,
        metadata_json: &[u8],
        now_secs: u64,
    ) -> Result<String> {
        let (id, missing) = self.stage_metadata_json(metadata_json, now_secs)?;
        let blobs: Vec<_> = missing
            .into_iter()
            .map(|b| serde_json::json!({ "sha256": encode_hex(b.sha256), "bytes": b.bytes }))
            .collect();
        Ok(serde_json::json!({
            "sequence": id.sequence,
            "manifest_sha256": encode_hex(id.manifest_sha256),
            "missing_blobs": blobs,
        })
        .to_string())
    }

    /// Serializes an [`ActiveRelease`] as compact JSON for platform bridges.
    pub fn active_release_json(release: ActiveRelease) -> String {
        match release {
            ActiveRelease::Embedded => serde_json::json!({ "kind": "embedded" }).to_string(),
            ActiveRelease::Staged(id) => serde_json::json!({
                "kind": "staged",
                "sequence": id.sequence,
                "manifest_sha256": encode_hex(id.manifest_sha256),
            })
            .to_string(),
        }
    }

    pub fn active_release(&self) -> ActiveRelease {
        self.launch.active
    }

    pub fn boot_id(&self) -> Option<BootId> {
        self.launch.boot_id
    }

    /// A clone of the crash-marker slot for a fault handler or another thread. It stays valid
    /// after this session is dropped; the session keeps arming and clearing the same slot.
    pub fn crash_marker_slot(&self) -> CrashMarkerSlot {
        self.marker.clone()
    }

    /// Writes the pre-opened crash marker for the current boot attempt; returns `true`
    /// when written inside the stability window.
    pub fn mark_crash_marker(&self, now_ms: u64) -> bool {
        self.marker.mark(now_ms)
    }

    /// Reads and verifies `name` from the pinned active generation.
    pub fn open_asset(&self, name: &str) -> Result<Vec<u8>> {
        let generation = self.generation.as_ref().ok_or(Error::StaleRelease)?;
        let mut reader = generation.open_asset(name)?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Records the first healthy rendered frame on the monotonic host clock (ms)
    /// and refreshes the pre-opened signal crash marker for the 30-second stability window.
    pub fn mark_first_pixel(&mut self, now_ms: u64) -> Result<()> {
        if let Some(id) = self.launch.boot_id {
            self.store.mark_first_pixel(id, now_ms)?;
            self.marker.set(Some(self.store.crash_marker(id)?));
        }
        self.first_pixel_ms = Some(now_ms);
        Ok(())
    }

    /// Marks the active staged boot attempt healthy once the stability window has elapsed.
    pub fn mark_healthy(&mut self, now_ms: u64) -> Result<()> {
        if let Some(id) = self.launch.boot_id {
            self.store.mark_healthy(id, now_ms)?;
        }
        self.healthy = true;
        self.marker.set(None);
        Ok(())
    }

    /// Records a synchronous abnormal exit classification for this boot attempt.
    pub fn mark_abnormal_exit(&mut self, now_ms: u64) -> Result<()> {
        if let Some(id) = self.launch.boot_id {
            self.store.mark_abnormal_exit(id, now_ms)?;
        }
        Ok(())
    }

    /// Marks this boot attempt cleanly exited (resets abnormal streak).
    pub fn mark_clean_exit(&mut self) -> Result<()> {
        if let Some(id) = self.launch.boot_id {
            self.store.mark_clean_exit(id)?;
        }
        self.marker.set(None);
        Ok(())
    }

    /// Quarantine an owned launch whose session constructor refused the plan.
    /// A staged fallback gets its own attempt so the host can check it too.
    pub fn reject_launch(&mut self) -> Result<ActiveRelease> {
        self.recover("session-creation", None)
    }

    /// Demotes a live replacement that cannot draw its first frame, or an
    /// unhealthy staged release inside the post-first-pixel stability window,
    /// and re-pins the recovered release so subsequent reads reflect it immediately. The launch
    /// takes the boot record's new activation epoch, so a later suspension resumes against it.
    pub fn report_unhealthy(&mut self, reason: &str, now_ms: u64) -> Result<ActiveRelease> {
        if self.launch.active == ActiveRelease::Embedded {
            return Ok(ActiveRelease::Embedded);
        }
        self.recover(reason, Some(now_ms))
    }

    fn recover(&mut self, reason: &str, now_ms: Option<u64>) -> Result<ActiveRelease> {
        let id = self.launch.boot_id.ok_or(Error::StaleBoot)?;
        let next = self.store.report_unhealthy_launch(
            id,
            reason,
            self.schema_version,
            now_ms,
            self.live_attempt == Some(id),
        )?;
        self.live_attempt = None;
        self.first_pixel_ms = None;
        let active = next.active;
        self.launch = next;
        self.marker.set(None);
        self.healthy = false;
        // The demoted generation is released first: if the recovered one cannot be opened,
        // reads fail instead of serving the demoted release.
        self.generation = None;
        self.generation = Some(self.store.open_generation(active)?);
        if let Some(id) = self.launch.boot_id {
            self.marker.set(Some(self.store.crash_marker(id)?));
        }
        Ok(active)
    }

    /// Suspends the launch and releases generation/lease locks before backgrounding (LLP 1192 D4.2).
    pub fn suspend(&mut self) -> Result<()> {
        let generation = self.generation.take().ok_or(Error::StaleRelease)?;
        match self.store.suspend(&self.launch, generation) {
            Ok(suspended) => {
                self.marker.set(None);
                self.suspended = Some(suspended);
                Ok(())
            }
            Err(err) => {
                self.generation = Some(err.generation);
                Err(err.error)
            }
        }
    }

    /// Resumes a suspended launch and reacquires its verified generation pin.
    pub fn resume(&mut self) -> Result<()> {
        let suspended = self.suspended.take().ok_or(Error::StaleRelease)?;
        match self.store.resume(&suspended, self.schema_version) {
            Ok(generation) => {
                let marker = match self.launch.boot_id {
                    Some(id) if !self.healthy => match self.store.open_crash_marker_if_open(id) {
                        Ok(marker) => marker,
                        Err(err) => {
                            // Restore suspended state if arming the marker fails before committing.
                            match self.store.suspend(&self.launch, generation) {
                                Ok(resuspended) => self.suspended = Some(resuspended),
                                Err(suspend_err) => {
                                    self.store
                                        .abandon_launch(&self.launch, suspend_err.generation);
                                    self.suspended = Some(suspended);
                                }
                            }
                            return Err(err);
                        }
                    },
                    _ => None,
                };
                self.generation = Some(generation);
                self.marker.set(marker);
                Ok(())
            }
            Err(err) => {
                self.suspended = Some(suspended);
                Err(err)
            }
        }
    }

    /// Releases locks immediately without marking clean exit, leaving the durable attempt
    /// armed for the next launch to classify (e.g. after writing the crash marker).
    pub fn abandon(&mut self) {
        if let Some(generation) = self.generation.take() {
            self.store.abandon_launch(&self.launch, generation);
        }
        self.marker.set(None);
    }

    /// Phase 1 of streaming staging: enforces [`METADATA_JSON_LIMIT`], verifies the root chain,
    /// timestamp, targets, and manifest against the host clock, and returns the release identity
    /// plus only the missing blobs still needed by the store.
    pub fn stage_metadata_json(
        &mut self,
        metadata_json: &[u8],
        now_secs: u64,
    ) -> Result<(ReleaseId, Vec<Blob>)> {
        let now = require_clock(Some(now_secs))?;
        if metadata_json.len() > METADATA_JSON_LIMIT {
            return Err(Error::OversizedMetadata {
                bytes: metadata_json.len(),
                limit: METADATA_JSON_LIMIT,
            });
        }
        let meta: SignedUpdateMetadata = serde_json::from_slice(metadata_json)?;
        let root_chain: Vec<&[u8]> = meta.root_chain.iter().map(String::as_bytes).collect();
        let update = SignedUpdate {
            now: Some(now),
            root_chain: &root_chain,
            timestamp: meta.timestamp.as_deref().map(str::as_bytes),
            targets: meta.targets.as_bytes(),
            manifest: meta.manifest.as_bytes(),
        };
        let id = self.store.stage_update(update, self.schema_version)?;
        let missing = self.store.missing_blobs_importing_embedded(id)?;
        Ok((id, missing))
    }

    /// Phase 2 of streaming staging: streams one missing blob directly from `reader`,
    /// verifying its exact signed byte length and SHA-256 digest without pre-buffering.
    pub fn stage_blob_reader(
        &mut self,
        id: ReleaseId,
        digest: BlobDigest,
        reader: impl Read,
    ) -> Result<()> {
        self.store.stage_blob(id, digest, reader)
    }

    /// Inspect a possible handoff without claiming its boot. Activation must
    /// still name this exact release and revalidate it in `adopt_live`.
    pub fn live_offer(&mut self) -> Result<Option<(ReleaseId, Generation)>> {
        if !self.healthy || self.first_pixel_ms.is_none() {
            return Ok(None);
        }
        let selected = self.store.select_launch()?;
        let ActiveRelease::Staged(id) = selected else {
            return Ok(None);
        };
        match self
            .store
            .live_selection(self.launch.active, selected, self.schema_version)
        {
            Ok(_) => {}
            Err(Error::StaleRelease) => return Ok(None),
            Err(e) => return Err(e),
        }
        let old = self.generation.as_ref().ok_or(Error::StaleRelease)?;
        let generation = self.store.open_generation(selected)?;
        if old.live_contract()? != generation.live_contract()? {
            return Ok(None);
        }
        Ok(Some((id, generation)))
    }

    /// At a serialized host boundary, prepare a replacement without side effects.
    /// Returns the retired value. Refusals preserve the running mount.
    /// Keep that value through the health window. Bind the new crash slot and
    /// discard callbacks from previous boot IDs (LLP 1265.006.000 D2–D3).
    pub fn adopt_live<T>(
        &mut self,
        expected: ReleaseId,
        mounted: &mut T,
        prepare: impl FnOnce(&Generation, &T) -> Result<T>,
    ) -> Result<T> {
        self.adopt_live_pinned(expected, mounted, prepare)
            .map(|(retired, _)| retired)
    }

    /// Retain the old file pin with the retired value. Once the selection
    /// advances, a second open of the old release would be stale.
    pub fn adopt_live_pinned<T>(
        &mut self,
        expected: ReleaseId,
        mounted: &mut T,
        prepare: impl FnOnce(&Generation, &T) -> Result<T>,
    ) -> Result<(T, Generation)> {
        if self.first_pixel_ms.is_none() || !self.healthy {
            return Err(Error::BootStage);
        }
        let running = self.launch.active;
        let selected = ActiveRelease::Staged(expected);
        let old = self.generation.as_ref().ok_or(Error::StaleRelease)?;
        let epoch = self
            .store
            .live_selection(running, selected, self.schema_version)?
            .1
            .activation;
        let generation = self.store.open_generation(selected)?;
        if old.live_contract()? != generation.live_contract()? {
            return Err(Error::Schema("live replacement changes persistent state"));
        }
        let replacement = prepare(&generation, mounted)?;
        let (launch, marker) =
            self.store
                .begin_live(running, selected, self.schema_version, epoch)?;
        self.marker.set(None);
        self.marker = CrashMarkerSlot::default();
        self.marker.set(Some(marker));
        self.live_attempt = launch.boot_id;
        self.launch = launch;
        let pin = self
            .generation
            .replace(generation)
            .expect("checked mounted generation");
        self.first_pixel_ms = None;
        self.healthy = false;
        Ok((std::mem::replace(mounted, replacement), pin))
    }

    /// Phase 3 of streaming staging: promotes the fully staged release for the next launch.
    /// The store samples `now_secs` after it has verified the candidate and its recovery, and
    /// re-verifies the signed metadata at that instant; a missing or zero clock refuses.
    pub fn activate(
        &mut self,
        id: ReleaseId,
        now_secs: impl FnOnce() -> Option<u64>,
    ) -> Result<()> {
        self.store.activate_at(id, self.schema_version, || {
            now_secs().filter(|&secs| secs > 0)
        })
    }

    /// Verifies, stages missing blobs, and activates a signed update for the next launch.
    /// `update.now` must carry a positive host clock; `activate_now` is re-sampled on activation.
    pub fn stage_and_activate(
        &mut self,
        update: SignedUpdate<'_>,
        blobs: &BTreeMap<BlobDigest, Vec<u8>>,
        activate_now: impl FnOnce() -> Option<u64>,
    ) -> Result<ReleaseId> {
        require_clock(update.now)?;
        let manifest_bytes = update.manifest;
        let id = self.store.stage_update(update, self.schema_version)?;
        let manifest: BundleManifest = serde_json::from_slice(manifest_bytes)?;
        let declared: BTreeSet<BlobDigest> = manifest.assets.values().map(|b| b.sha256).collect();
        for digest in blobs.keys() {
            if !declared.contains(digest) {
                return Err(Error::UnexpectedBlob);
            }
        }
        let missing = self.store.missing_blobs_importing_embedded(id)?;
        for blob in missing {
            let bytes = blobs.get(&blob.sha256).ok_or(Error::MissingBlobs)?;
            self.store.stage_blob(id, blob.sha256, bytes.as_slice())?;
        }
        self.activate(id, activate_now)?;
        Ok(id)
    }

    /// Verifies, stages, and activates a single-document JSON [`SignedUpdateBundle`].
    /// Always uses the host-supplied clocks (never any server-supplied `now` field).
    pub fn stage_and_activate_json(
        &mut self,
        bundle_json: &[u8],
        stage_now_secs: u64,
        activate_now_secs: impl FnOnce() -> Option<u64>,
    ) -> Result<ReleaseId> {
        let stage_now = require_clock(Some(stage_now_secs))?;
        if bundle_json.len() > BUNDLE_JSON_LIMIT {
            return Err(Error::OversizedMetadata {
                bytes: bundle_json.len(),
                limit: BUNDLE_JSON_LIMIT,
            });
        }
        let bundle: SignedUpdateBundle = serde_json::from_slice(bundle_json)?;
        let root_chain: Vec<&[u8]> = bundle.root_chain.iter().map(String::as_bytes).collect();
        let mut blobs = BTreeMap::new();
        for (digest_hex, bytes) in bundle.blobs {
            let digest = decode_hex(&digest_hex).ok_or(Error::BlobDigest)?;
            if blobs.insert(digest, bytes).is_some() {
                return Err(Error::BlobDigest);
            }
        }
        let update = SignedUpdate {
            now: Some(stage_now),
            root_chain: &root_chain,
            timestamp: bundle.timestamp.as_deref().map(str::as_bytes),
            targets: bundle.targets.as_bytes(),
            manifest: bundle.manifest.as_bytes(),
        };
        self.stage_and_activate(update, &blobs, activate_now_secs)
    }

    /// Serializes the active launch state as a compact JSON object for platform bridges.
    pub fn status_json(&self) -> String {
        let (kind, sequence, manifest_sha256) = match self.launch.active {
            ActiveRelease::Embedded => ("embedded", None, None),
            ActiveRelease::Staged(id) => (
                "staged",
                Some(id.sequence),
                Some(encode_hex(id.manifest_sha256)),
            ),
        };
        serde_json::json!({
            "kind": kind,
            "sequence": sequence,
            "manifest_sha256": manifest_sha256,
            "boot_id": self.launch.boot_id.map(|b| b.0),
            "first_pixel_ms": self.first_pixel_ms,
            "healthy": self.healthy,
        })
        .to_string()
    }
}
