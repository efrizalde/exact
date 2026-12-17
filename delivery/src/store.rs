use crate::assets::{
    hex, open_blob, pin, prepare_blob, prepare_release, publish_blob, read_receipt,
    recorded_length, release, write_new, Transfer,
};
use crate::boot::{Launch, LaunchOwner, PriorTermination};
use crate::directory::Directory;
use crate::record::{self, BootRecord, Release, SignedStage, Stage, TrustCheckpoint, TrustRecord};
use crate::{
    blob_index, check_envelope, verify_blob, verify_head, ActiveRelease, BinaryEnvelope, Blob,
    BlobDigest, BundleManifest, EmbeddedAssets, EmbeddedBundle, Error, Generation,
    QuarantinedRelease, ReleaseId, Result, Schema, SignedUpdate,
};
use exact_trust::{
    sha256_bytes, verify_release, verify_root_chain, FreshnessPolicy, RingEd25519Verifier,
    TrustState,
};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "collection.rs"]
mod collection;

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

pub(crate) enum BinarySelection {
    Current,
    Changed { _recovery_pin: Option<record::Lock> },
    EmbeddedOnly,
}

/// The selected release and the activation that selected it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub release: ActiveRelease,
    activation: u64,
}

pub struct Delivery {
    pub(crate) root: PathBuf,
    owner: BlobDigest,
    binary: BlobDigest,
    envelope: BinaryEnvelope,
    pub(crate) embedded: Schema,
    embedded_assets: Arc<dyn EmbeddedAssets>,
    embedded_directory: PathBuf,
    bootstrap: TrustState,
    pub(crate) launch_owner: Option<LaunchOwner>,
    #[cfg(test)]
    hooks: tests::Hooks,
}

impl Delivery {
    /// Opens the store for a signed application domain and stream.
    /// Hosts serialize durable schema changes with activation and launch.
    pub fn open(
        root: impl AsRef<Path>,
        envelope: BinaryEnvelope,
        embedded: EmbeddedBundle,
        bootstrap: TrustState,
    ) -> Result<Self> {
        let (store, _, _) = Self::open_locked(root.as_ref(), envelope, embedded, bootstrap)?;
        Ok(store)
    }

    /// Opens and selects a launch from the same boot record and transaction.
    pub fn open_and_begin_launch(
        root: impl AsRef<Path>,
        envelope: BinaryEnvelope,
        embedded: EmbeddedBundle,
        bootstrap: TrustState,
        schema_version: u32,
    ) -> Result<(Self, Launch)> {
        Self::open_and_begin_launch_with_termination(
            root,
            envelope,
            embedded,
            bootstrap,
            schema_version,
            PriorTermination::Unknown,
        )
    }

    /// Opens and selects a launch with the host's classification of the prior attempt.
    pub fn open_and_begin_launch_with_termination(
        root: impl AsRef<Path>,
        envelope: BinaryEnvelope,
        embedded: EmbeddedBundle,
        bootstrap: TrustState,
        schema_version: u32,
        prior: PriorTermination,
    ) -> Result<(Self, Launch)> {
        let (mut store, lock, boot) =
            Self::open_locked(root.as_ref(), envelope, embedded, bootstrap)?;
        let launch = store.begin_launch_locked(lock, boot, schema_version, prior)?;
        Ok((store, launch))
    }

    pub(crate) fn open_locked(
        root: &Path,
        envelope: BinaryEnvelope,
        embedded: EmbeddedBundle,
        bootstrap: TrustState,
    ) -> Result<(Self, record::Lock, BootRecord)> {
        if !embedded.schema.reads(envelope.min_schema_version)
            || !embedded.schema.reads(embedded.schema.writes)
            || embedded.schema.writes < envelope.min_schema_version
        {
            return Err(Error::Schema(
                "embedded receipt must cover the binary schema and its writes",
            ));
        }
        let owner = sha256_bytes(&serde_json::to_vec(&(
            &bootstrap.domain,
            &bootstrap.channel,
        ))?);
        let binary = sha256_bytes(&serde_json::to_vec(&(&envelope, bootstrap.root_version))?);
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let store = Self {
            root,
            owner,
            binary,
            envelope,
            embedded: embedded.schema,
            embedded_assets: embedded.assets,
            embedded_directory: embedded.directory.canonicalize()?,
            bootstrap,
            launch_owner: None,
            #[cfg(test)]
            hooks: tests::Hooks::default(),
        };
        store.check_embedded_path()?;
        let lock = store.transaction()?;
        let boot = match record::read_boot(&store.root, owner)? {
            Some(mut boot) => {
                let root_rises = boot.root_floor < store.bootstrap.root_version;
                if root_rises || boot.bootstrap_time_floor < store.bootstrap.time_floor {
                    // A clock floor alone reaches stored trust at the next online read.
                    if root_rises {
                        let root = match store.stored_trust()? {
                            Some(trust) => store.upgrade_trust(trust, &boot)?.root_version,
                            None => store.bootstrap.root_version,
                        };
                        boot.root_floor = boot.root_floor.max(root);
                    }
                    boot.bootstrap_time_floor =
                        boot.bootstrap_time_floor.max(store.bootstrap.time_floor);
                    store.write_boot(&boot)?;
                }
                boot
            }
            None => {
                let boot = store.embedded_boot();
                if store.can_bootstrap()? {
                    match store.stored_trust()? {
                        Some(trust) if trust != store.bootstrap => return Ok((store, lock, boot)),
                        Some(_) => {}
                        None => store.write_trust(&store.bootstrap)?,
                    }
                    store.write_boot(&boot)?;
                    store.commit_initialization()?;
                }
                boot
            }
        };
        Ok((store, lock, boot))
    }

    fn embedded_boot(&self) -> BootRecord {
        BootRecord {
            owner: self.owner,
            binary: self.binary,
            root_floor: self.bootstrap.root_version,
            targets_floor: self.bootstrap.targets_seq_floor,
            bootstrap_time_floor: self.bootstrap.time_floor,
            ..Default::default()
        }
    }

    fn check_embedded_path(&self) -> Result<()> {
        let root_depth = self.root.components().count();
        let bundle_depth = self.embedded_directory.components().count();
        let overlap = match bundle_depth.checked_sub(root_depth) {
            None => false,
            Some(0) => same_file::is_same_file(&self.root, &self.embedded_directory)?,
            Some(depth) => {
                let entry = self.embedded_directory.ancestors().nth(depth - 1).unwrap();
                let name = entry
                    .file_name()
                    .unwrap()
                    .as_encoded_bytes()
                    .to_ascii_lowercase();
                let reserved = matches!(
                    name.as_slice(),
                    b"releases"
                        | b"blobs"
                        | b"tmp"
                        | b"initialized"
                        | b"record.json"
                        | b"stage.json"
                        | b"crash"
                        | b"lock"
                        | b"trust.json"
                ) || name.starts_with(b".tmp")
                    || name.starts_with(b"launch-")
                    || name.starts_with(b"quarantine-");
                reserved && same_file::is_same_file(&self.root, entry.parent().unwrap())?
            }
        };
        if overlap {
            return Err(crate::directory::invalid(
                "embedded bundle overlaps a reserved delivery store path; move it outside the store",
            ));
        }
        Ok(())
    }

    fn can_bootstrap(&self) -> Result<bool> {
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == "lock"
                || name == "trust.json"
                || name.as_encoded_bytes().starts_with(b".tmp")
            {
                continue;
            }
            if !entry.file_type()?.is_dir()
                || entry.path().canonicalize()? != self.embedded_directory
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn commit_initialization(&self) -> Result<()> {
        let marker = self.root.join("initialized");
        match marker.symlink_metadata() {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                record::write_bytes(&marker, &[])
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn select_launch(&self) -> Result<ActiveRelease> {
        Ok(self.selection()?.release)
    }

    pub fn selection(&self) -> Result<Selection> {
        let (_lock, boot, binary) = self.lock_selection(None)?;
        Ok(Selection {
            release: self.launch_selection(&boot, &binary),
            activation: boot.activation,
        })
    }

    /// A static origin can repeat rotations already committed before an
    /// interrupted transfer. Resume only at the exact persisted root. Verify
    /// any preceding chain from the binary's root without changing the store.
    pub fn stage_published_update(
        &mut self,
        mut update: SignedUpdate<'_>,
        schema_version: u32,
    ) -> Result<ReleaseId> {
        let roots = update.root_chain;
        if !roots.is_empty() && roots.len() <= exact_trust::MAX_ROOT_STEPS {
            let trust = {
                let _lock = self.transaction()?;
                self.read_trust(&self.boot_record()?)?
            };
            if trust.root_version > self.bootstrap.root_version {
                if let Some(end) = roots.iter().position(|r| *r == trust.root_bytes) {
                    if end != 0 {
                        verify_root_chain(
                            &self.bootstrap,
                            update.now,
                            &roots[..=end],
                            &RingEd25519Verifier,
                            Default::default(),
                        )
                        .map_err(|e| Error::Trust(e.error))?;
                    }
                    update.root_chain = &roots[end + 1..];
                }
            }
        }
        self.stage_update(update, schema_version)
    }

    pub fn stage_update(
        &mut self,
        update: SignedUpdate<'_>,
        schema_version: u32,
    ) -> Result<ReleaseId> {
        #[cfg(test)]
        let verifier = tests::ObservedVerifier(self.hooks.during_signature.as_deref());
        #[cfg(not(test))]
        let verifier = RingEd25519Verifier;
        let trust = {
            let _lock = self.transaction()?;
            let trust = self.read_trust(&self.boot_record()?)?;
            self.commit_initialization()?;
            trust
        };
        let root = match verify_root_chain(
            &trust,
            update.now,
            update.root_chain,
            &verifier,
            Default::default(),
        ) {
            Ok(root) => root,
            Err(error) => {
                if let Some(prefix) = error.rotated_root {
                    self.accept_staging_trust(&trust, &prefix)?;
                }
                return Err(Error::Trust(error.error));
            }
        };
        if root.rotated {
            self.accept_staging_trust(&trust, &root.next_state)?;
        }
        let verified = verify_release(
            &root,
            update.now,
            update.timestamp,
            update.targets,
            &verifier,
            Default::default(),
        )
        .map_err(Error::Trust)?;
        self.accept_staging_trust(&root.next_state, &verified.next_state)?;
        let (id, mut manifest) = verify_head(&verified, update.manifest, &self.envelope)?;
        let schema = manifest.schema;
        let envelope = compact_receipt(&mut manifest)?;
        let envelope_sha256 = sha256_bytes(&envelope);
        let count = self.quarantine_count()?;
        self.check_quarantine(count, id)?;
        let existing = release(&self.root, id.manifest_sha256)?;
        let _existing_pin;
        let prepared = if let Some(existing) = &existing {
            _existing_pin = pin(existing)?;
            Self::manifest_in(
                existing,
                id.manifest_sha256,
                verified.targets.manifest_bytes,
            )?;
            self.compatibility_receipt(id, envelope_sha256, envelope.len() as u64)?;
            let index = blob_index(manifest.assets.entries())?;
            let repairs: Vec<_> = index
                .into_values()
                .filter(|blob| {
                    !matches!(recorded_length(existing, &hex(blob.sha256)), Ok(Some(bytes)) if bytes == blob.bytes)
                })
                .collect();
            if repairs.is_empty() {
                None
            } else {
                let transfer = Transfer::new(&self.root)?;
                for blob in &repairs {
                    write_new(&transfer.dir, &hex(blob.sha256), &blob.bytes.to_le_bytes())?;
                }
                Some((transfer, repairs))
            }
        } else {
            let transfer = prepare_release(&self.root, &manifest, update.manifest, &envelope)?;
            Some((transfer, Vec::new()))
        };
        let (lock, before, _) = self.lock_boot(Some(schema_version))?;
        drop(lock);
        let _fallback = if before.selection() == ActiveRelease::Staged(id) {
            if existing.is_none() {
                return Err(Error::StaleRelease);
            }
            None
        } else {
            self.check_migration(&before, schema, schema_version)?
        };
        let (_lock, boot, _) = self.lock_boot(Some(schema_version))?;
        if boot.quarantine != count || !boot.same_recovery(&before) {
            return Err(Error::StaleRelease);
        }
        if self.read_trust(&boot)? != verified.next_state {
            return Err(Error::StaleTrust);
        }
        let epoch = self
            .read_stage_file()?
            .map_or(boot.installed_stage, |(stage, _)| {
                stage.epoch.max(boot.installed_stage)
            })
            .checked_add(1)
            .ok_or(Error::LaunchRecord)?;
        if let Some((prepared, repairs)) = &prepared {
            if let Some(existing) = &existing {
                for blob in repairs {
                    let name = hex(blob.sha256);
                    prepared.dir.rename(&name, existing, &name)?;
                }
                existing.sync()?;
            } else {
                let root = Directory::open(&self.root)?;
                let releases = root.ensure("releases")?;
                let name = hex(id.manifest_sha256);
                if releases.child(&name)?.is_some() {
                    return Err(Error::StaleRelease);
                }
                prepared.dir.rename("release", &releases, &name)?;
                releases.sync()?;
                root.sync()?;
            }
        }
        let stage = Stage {
            epoch,
            id,
            root_version: verified.next_state.root_version,
            manifest_bytes: verified.targets.manifest_bytes,
            trust_sha256: self.trust_checkpoint(&verified.next_state)?.digest,
        };
        let signed = SignedStage {
            timestamp: match verified.root.freshness {
                FreshnessPolicy::Automated { .. } => update.timestamp.map(<[u8]>::to_vec),
                FreshnessPolicy::SignedHead { .. } => None,
            },
            targets: update.targets.to_vec(),
        };
        record::write_checkpoint(
            &self.root.join("stage.json"),
            &stage,
            &serde_json::to_vec(&signed)?,
        )?;
        Ok(id)
    }

    /// Read verified bytes for host-specific admission before selecting a release.
    pub fn staged_asset(&self, id: ReleaseId, name: &str) -> Result<crate::Asset> {
        let (stage, _, _, _) = self.blob_checkpoint(id)?;
        let dir = self.release_directory(id.manifest_sha256)?;
        let pin = pin(&dir)?;
        let manifest = Self::manifest_in(&dir, id.manifest_sha256, stage.manifest_bytes)?;
        let asset = Generation::installed(&self.root, manifest.assets, pin).open_asset(name)?;
        if self.blob_checkpoint(id)?.0 != stage {
            return Err(Error::StaleRelease);
        }
        Ok(asset)
    }

    pub fn missing_blobs(&self, id: ReleaseId) -> Result<Vec<Blob>> {
        let (stage, _, _, _) = self.blob_checkpoint(id)?;
        let missing =
            self.inspect_blobs(&self.manifest(id.manifest_sha256, stage.manifest_bytes)?)?;
        if self.blob_checkpoint(id)?.0 != stage {
            return Err(Error::StaleRelease);
        }
        Ok(missing)
    }

    pub fn stage_blob(
        &mut self,
        id: ReleaseId,
        digest: BlobDigest,
        input: impl Read,
    ) -> Result<()> {
        let (stage, stage_file, trust, trust_file) = self.blob_checkpoint(id)?;
        let release = self.release_directory(id.manifest_sha256)?;
        let bytes = recorded_length(&release, &hex(digest))?.ok_or(Error::UnexpectedBlob)?;
        let blob = Blob {
            sha256: digest,
            bytes,
        };
        let temp = prepare_blob(&self.root, blob, input)?;
        let valid = self.blob_present(blob)?;
        let _lock = self.transaction()?;
        let boot = self.boot_record()?;
        if boot.installed_stage == stage.epoch
            || !stage_file.is_current(&self.root.join("stage.json"))?
        {
            return Err(Error::StaleRelease);
        }
        if !trust_file.is_current(&self.root.join("trust.json"))? {
            return Err(Error::StaleTrust);
        }
        self.check_stage_trust(&boot, &trust, &stage)?;
        if !valid {
            publish_blob(&self.root, blob, &temp)?;
        }
        Ok(())
    }

    pub fn import_embedded_blob(&mut self, digest: BlobDigest, input: impl Read) -> Result<()> {
        let blob = self
            .embedded_assets
            .entries()
            .map(|(_, blob)| blob)
            .find(|blob| blob.sha256 == digest)
            .ok_or(Error::UnexpectedBlob)?;
        let temp = prepare_blob(&self.root, blob, input)?;
        if !self.blob_present(blob)? {
            let _lock = self.transaction()?;
            publish_blob(&self.root, blob, &temp)?;
        }
        Ok(())
    }

    pub fn activate(&mut self, id: ReleaseId, schema_version: u32) -> Result<()> {
        self.activate_at(id, schema_version, || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .map(|time| time.as_secs())
        })
    }

    /// Publish only if the selection observed before the transfer is still current.
    pub fn activate_if_current_at(
        &mut self,
        id: ReleaseId,
        schema_version: u32,
        expected: Selection,
        now: impl FnOnce() -> Option<u64>,
    ) -> Result<()> {
        self.activate_checked(id, schema_version, Some(expected), now)
    }

    /// Samples Unix time after verifying the candidate and its recovery.
    pub fn activate_at(
        &mut self,
        id: ReleaseId,
        schema_version: u32,
        now: impl FnOnce() -> Option<u64>,
    ) -> Result<()> {
        self.activate_checked(id, schema_version, None, now)
    }

    fn activate_checked(
        &mut self,
        id: ReleaseId,
        schema_version: u32,
        expected: Option<Selection>,
        now: impl FnOnce() -> Option<u64>,
    ) -> Result<()> {
        let count = self.quarantine_count()?;
        self.check_quarantine(count, id)?;
        let (stage, signed, before) = {
            let (_lock, boot, _) = self.lock_boot(Some(schema_version))?;
            // The final same_recovery check includes the activation counter,
            // so the comparison also holds when we publish under the second lock.
            if expected
                .is_some_and(|s| s.activation != boot.activation || s.release != boot.selection())
            {
                return Err(Error::StaleRelease);
            }
            if boot.quarantine != count {
                return Err(Error::StaleRelease);
            }
            match self
                .read_stage_for(&boot)?
                .filter(|(stage, _)| stage.id == id)
            {
                Some((stage, signed)) => (stage, signed, boot),
                None if boot.selection() == ActiveRelease::Staged(id) => return Ok(()),
                None => return Err(Error::StaleRelease),
            }
        };
        let directory = self.release_directory(id.manifest_sha256)?;
        let _candidate_pin = pin(&directory)?;
        let mut manifest = Self::manifest_in(&directory, id.manifest_sha256, stage.manifest_bytes)?;
        check_envelope(&manifest, &self.envelope)?;
        let envelope = compact_receipt(&mut manifest)?;
        let envelope_sha256 = sha256_bytes(&envelope);
        let envelope_bytes = envelope.len() as u64;
        self.compatibility_receipt(id, envelope_sha256, envelope_bytes)?;
        if !self.inspect_blobs(&manifest)?.is_empty() {
            return Err(Error::MissingBlobs);
        }
        let repair = before.selection() == ActiveRelease::Staged(id);
        let fallback = if repair {
            None
        } else {
            self.check_migration(&before, manifest.schema, schema_version)?
        };
        let (_lock, mut boot, _) = self.lock_boot(Some(schema_version))?;
        if boot.quarantine != count || !boot.same_recovery(&before) {
            return Err(Error::StaleRelease);
        }
        if self
            .read_stage_for(&boot)?
            .is_none_or(|(current, metadata)| current != stage || metadata != signed)
        {
            return Err(Error::StaleRelease);
        }
        let trust = self.read_trust(&boot)?;
        if trust.root_version != stage.root_version {
            return Err(Error::StaleTrust);
        }
        if let Some(blobs) = Directory::open(&self.root)?.child("blobs")? {
            blobs.sync()?;
        }
        let now = now();
        let root = verify_root_chain(&trust, now, &[], &RingEd25519Verifier, Default::default())
            .map_err(|error| Error::Trust(error.error))?;
        let verified = verify_release(
            &root,
            now,
            signed.timestamp.as_deref(),
            &signed.targets,
            &RingEd25519Verifier,
            Default::default(),
        )
        .map_err(Error::Trust)?;
        if verified.next_state != trust {
            self.accept_trust(&mut boot, &trust, &verified.next_state)?;
        }
        if verified.targets.sequence != id.sequence
            || verified.targets.manifest_sha256 != id.manifest_sha256
            || verified.targets.manifest_bytes != stage.manifest_bytes
        {
            return Err(Error::StaleTrust);
        }
        boot.installed_stage = stage.epoch;
        if repair {
            return self.write_boot(&boot);
        }
        boot.healthy = fallback.as_ref().map(|(release, _)| *release);
        boot.active = Some(Release {
            id,
            schema: manifest.schema,
            envelope_sha256,
            envelope_bytes,
            manifest_bytes: stage.manifest_bytes,
        });
        boot.stable = false;
        boot.next_activation()?;
        self.write_boot(&boot)
    }

    pub(crate) fn transaction(&self) -> Result<record::Lock> {
        record::transaction(&self.root)
    }

    pub(crate) fn lock_boot(
        &self,
        schema: Option<u32>,
    ) -> Result<(record::Lock, BootRecord, BinarySelection)> {
        let lock = self.transaction()?;
        let before = self.boot_record()?;
        let checked = self.check_binary(lock, before, schema)?;
        if matches!(checked.2, BinarySelection::EmbeddedOnly) {
            return Err(Error::StaleRelease);
        }
        Ok(checked)
    }

    pub(crate) fn lock_selection(
        &self,
        schema: Option<u32>,
    ) -> Result<(record::Lock, BootRecord, BinarySelection)> {
        let (lock, before) = self.lock_open_boot()?;
        self.check_binary(lock, before, schema)
    }

    pub(crate) fn lock_open_boot(&self) -> Result<(record::Lock, BootRecord)> {
        let lock = self.transaction()?;
        let before =
            record::read_boot(&self.root, self.owner)?.unwrap_or_else(|| self.embedded_boot());
        Ok((lock, before))
    }

    pub(crate) fn launch_selection(
        &self,
        boot: &BootRecord,
        binary: &BinarySelection,
    ) -> ActiveRelease {
        match binary {
            BinarySelection::EmbeddedOnly => ActiveRelease::Embedded,
            _ => boot.selection(),
        }
    }

    pub(crate) fn check_binary(
        &self,
        lock: record::Lock,
        before: BootRecord,
        schema: Option<u32>,
    ) -> Result<(record::Lock, BootRecord, BinarySelection)> {
        if before.binary == self.binary {
            return Ok((lock, before, BinarySelection::Current));
        }
        if before.active.is_none() && before.healthy.is_none() {
            let boot = BootRecord {
                binary: self.binary,
                ..before
            };
            return Ok((
                lock,
                boot,
                BinarySelection::Changed {
                    _recovery_pin: None,
                },
            ));
        }
        drop(lock);
        let mut boot = before.clone();
        let active_receipt = boot
            .active
            .map(|release| self.release_receipt(release))
            .transpose()?;
        let older = active_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.runtime_abi > self.envelope.runtime_abi);
        let mut recovery_pin = None;
        if !older {
            boot.healthy = boot.healthy.filter(|healthy| {
                self.release_receipt(*healthy)
                    .is_ok_and(|receipt| self.compatible(*healthy, &receipt, schema))
            });
            if let Some((active, receipt)) = boot.active.zip(active_receipt) {
                if !self.compatible(active, &receipt, schema) {
                    boot.active = boot.healthy.take().filter(|healthy| {
                        recovery_pin = self.verify_recovery(*healthy).ok();
                        recovery_pin.is_some()
                    });
                    if boot.active.is_none()
                        && schema.is_some_and(|schema| !self.embedded.reads(schema))
                    {
                        return Err(Error::Schema("embedded bundle cannot read on-disk state"));
                    }
                    boot.stable = boot.active.is_some();
                    boot.next_activation()?;
                }
            }
        }
        let lock = self.transaction()?;
        if self.boot_record()? != before {
            return Err(Error::StaleRelease);
        }
        if older {
            return Ok((lock, before, BinarySelection::EmbeddedOnly));
        }
        boot.binary = self.binary;
        Ok((
            lock,
            boot,
            BinarySelection::Changed {
                _recovery_pin: recovery_pin,
            },
        ))
    }

    fn boot_record(&self) -> Result<BootRecord> {
        record::read_boot(&self.root, self.owner)?.ok_or(Error::LaunchRecord)
    }

    pub(crate) fn write_boot(&self, boot: &BootRecord) -> Result<()> {
        let mut bytes = serde_json::to_vec(boot)?;
        if bytes.len() > record::BOOT_BYTES {
            return Err(Error::LaunchRecord);
        }
        bytes.resize(record::BOOT_BYTES, b' ');
        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_boot_write {
            hook();
        }
        record::write_bytes(&self.root.join("record.json"), &bytes)
    }

    fn read_trust(&self, boot: &BootRecord) -> Result<TrustState> {
        let trust = self.stored_trust()?.ok_or(Error::MissingTrust)?;
        if trust.targets_seq_floor < boot.targets_floor() {
            return Err(Error::StaleTrust);
        }
        self.upgrade_trust(trust, boot)
    }

    fn upgrade_trust(&self, mut trust: TrustState, boot: &BootRecord) -> Result<TrustState> {
        if trust.root_version < boot.root_floor && self.bootstrap.root_version < boot.root_floor {
            return Err(Error::StaleTrust);
        }
        let upgrade_root = trust.root_version < self.bootstrap.root_version;
        if upgrade_root {
            let (_, root) =
                exact_trust::parse_root(&self.bootstrap.root_bytes).map_err(Error::Trust)?;
            if root.domain != trust.domain || root.channel != trust.channel {
                return Err(Error::StoreOwner);
            }
            if root.version != self.bootstrap.root_version {
                return Err(Error::Trust(exact_trust::TrustError::VersionJump {
                    expected: self.bootstrap.root_version,
                    got: root.version,
                }));
            }
            // A binary upgrade carries the timestamp floor into the embedded root's epoch.
            if let Some(keys) = &mut trust.timestamp_floor_keys {
                keys.extend(root.timestamp.keys.into_iter().map(|key| key.key_id));
                keys.sort_unstable();
                keys.dedup();
                if keys.len() > 4 * exact_trust::MAX_ROLE_KEYS {
                    trust.timestamp_floor_keys = None;
                }
            }
            trust.root_version = self.bootstrap.root_version;
            trust.root_bytes.clone_from(&self.bootstrap.root_bytes);
        }
        let time_floor = boot.bootstrap_time_floor.max(self.bootstrap.time_floor);
        if upgrade_root || trust.time_floor < time_floor {
            trust.time_floor = trust.time_floor.max(time_floor);
            self.write_trust(&trust)?;
        }
        Ok(trust)
    }

    fn stored_trust(&self) -> Result<Option<TrustState>> {
        let path = self.root.join("trust.json");
        let Some((checkpoint, TrustRecord(trust))) =
            record::read_bounded::<(TrustCheckpoint, TrustRecord)>(&path, record::TRUST_BYTES)?
        else {
            return Ok(None);
        };
        if trust.domain != self.bootstrap.domain || trust.channel != self.bootstrap.channel {
            return Err(Error::StoreOwner);
        }
        if checkpoint != self.trust_checkpoint(&trust)? {
            return Err(Error::StaleTrust);
        }
        Ok(Some(trust))
    }

    fn trust_checkpoint(&self, trust: &TrustState) -> Result<TrustCheckpoint> {
        let body = serde_json::to_vec(&TrustRecord(trust.clone()))?;
        Ok(self.describe_trust(trust, &body))
    }

    fn describe_trust(&self, trust: &TrustState, body: &[u8]) -> TrustCheckpoint {
        TrustCheckpoint {
            owner: self.owner,
            digest: sha256_bytes(body),
            root_version: trust.root_version,
            targets_floor: trust.targets_seq_floor,
            time_floor: trust.time_floor,
        }
    }

    fn write_trust(&self, trust: &TrustState) -> Result<()> {
        let body = serde_json::to_vec(&TrustRecord(trust.clone()))?;
        record::write_checkpoint(
            &self.root.join("trust.json"),
            &self.describe_trust(trust, &body),
            &body,
        )
    }

    fn accept_staging_trust(&self, before: &TrustState, next: &TrustState) -> Result<()> {
        let _lock = self.transaction()?;
        let mut boot = self.boot_record()?;
        if self.read_trust(&boot)? != *before {
            return Err(Error::StaleTrust);
        }
        self.accept_trust(&mut boot, before, next)
    }

    fn accept_trust(
        &self,
        boot: &mut BootRecord,
        before: &TrustState,
        next: &TrustState,
    ) -> Result<()> {
        if before != next {
            self.write_trust(next)?;
        }
        if boot.root_floor < next.root_version || boot.targets_floor < next.targets_seq_floor {
            boot.root_floor = boot.root_floor.max(next.root_version);
            boot.targets_floor = boot.targets_floor.max(next.targets_seq_floor);
            self.write_boot(boot)?;
        }
        Ok(())
    }

    fn blob_checkpoint(
        &self,
        id: ReleaseId,
    ) -> Result<(
        Stage,
        record::Checkpoint,
        TrustCheckpoint,
        record::Checkpoint,
    )> {
        let boot = self.boot_record()?;
        let (trust, trust_file) =
            record::Checkpoint::read(&self.root.join("trust.json"), record::TRUST_BYTES)?
                .ok_or(Error::MissingTrust)?;
        let (stage, stage_file): (Stage, _) =
            record::Checkpoint::read(&self.root.join("stage.json"), record::STAGE_BYTES)?
                .ok_or(Error::StaleRelease)?;
        if stage.id != id || stage.epoch == boot.installed_stage {
            return Err(Error::StaleRelease);
        }
        self.check_stage_trust(&boot, &trust, &stage)?;
        Ok((stage, stage_file, trust, trust_file))
    }

    fn check_stage_trust(
        &self,
        boot: &BootRecord,
        trust: &TrustCheckpoint,
        stage: &Stage,
    ) -> Result<()> {
        if trust.owner != self.owner {
            return Err(Error::StoreOwner);
        }
        if trust.digest != stage.trust_sha256
            || trust.root_version < boot.root_floor.max(self.bootstrap.root_version)
            || trust.targets_floor < boot.targets_floor()
            || trust.time_floor < boot.bootstrap_time_floor.max(self.bootstrap.time_floor)
        {
            return Err(Error::StaleTrust);
        }
        Ok(())
    }

    fn read_stage_for(&self, boot: &BootRecord) -> Result<Option<(Stage, SignedStage)>> {
        Ok(self
            .read_stage_file()?
            .filter(|(stage, _)| stage.epoch != boot.installed_stage))
    }

    fn read_stage_file(&self) -> Result<Option<(Stage, SignedStage)>> {
        record::read_bounded(&self.root.join("stage.json"), record::STAGE_BYTES)
    }

    fn release_directory(&self, digest: BlobDigest) -> Result<Directory> {
        release(&self.root, digest)?.ok_or(Error::StaleRelease)
    }

    fn manifest(&self, digest: BlobDigest, bytes: u64) -> Result<BundleManifest> {
        Self::manifest_in(&self.release_directory(digest)?, digest, bytes)
    }

    fn manifest_in(dir: &Directory, digest: BlobDigest, bytes: u64) -> Result<BundleManifest> {
        let bytes = read_receipt(
            dir,
            "manifest.json",
            Blob {
                sha256: digest,
                bytes,
            },
        )
        .map_err(|error| match error {
            Error::BlobLength => Error::ManifestLength,
            Error::BlobDigest => Error::ManifestDigest,
            error => error,
        })?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn compatible(&self, release: Release, receipt: &BundleManifest, schema: Option<u32>) -> bool {
        schema.is_none_or(|schema| release.schema.reads(schema))
            && check_envelope(receipt, &self.envelope).is_ok()
    }

    fn release_receipt(&self, release: Release) -> Result<BundleManifest> {
        self.compatibility_receipt(release.id, release.envelope_sha256, release.envelope_bytes)
    }

    fn compatibility_receipt(
        &self,
        id: ReleaseId,
        digest: BlobDigest,
        bytes: u64,
    ) -> Result<BundleManifest> {
        let dir = self.release_directory(id.manifest_sha256)?;
        let bytes = read_receipt(
            &dir,
            "envelope.json",
            Blob {
                sha256: digest,
                bytes,
            },
        )
        .map_err(|error| match error {
            Error::BlobDigest | Error::BlobLength => Error::CompatibilityReceipt,
            error => error,
        })?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn inspect_blobs(&self, manifest: &BundleManifest) -> Result<Vec<Blob>> {
        let mut missing = Vec::new();
        for blob in blob_index(manifest.assets.entries())?.into_values() {
            if !self.blob_present(blob)? {
                missing.push(blob);
            }
        }
        Ok(missing)
    }

    fn blob_present(&self, blob: Blob) -> Result<bool> {
        let Some(file) = open_blob(&self.root, blob.sha256)? else {
            return Ok(false);
        };
        match verify_blob(file, blob) {
            Ok(()) => Ok(true),
            Err(Error::BlobDigest | Error::BlobLength) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn verify_recovery(&self, release: Release) -> Result<record::Lock> {
        let directory = self.release_directory(release.id.manifest_sha256)?;
        let pin = pin(&directory)?;
        let manifest = Self::manifest_in(
            &directory,
            release.id.manifest_sha256,
            release.manifest_bytes,
        )?;
        #[cfg(test)]
        if let Some(hook) = &self.hooks.before_recovery_blobs {
            hook();
        }
        if !self.inspect_blobs(&manifest)?.is_empty() {
            return Err(Error::MissingBlobs);
        }
        #[cfg(test)]
        if let Some(hook) = &self.hooks.after_recovery_blobs {
            hook();
        }
        Ok(pin)
    }

    fn check_migration(
        &self,
        boot: &BootRecord,
        candidate: Schema,
        current: u32,
    ) -> Result<Option<(Release, record::Lock)>> {
        if current < self.envelope.min_schema_version
            || !candidate.reads(current)
            || candidate.writes < current
        {
            return Err(Error::Schema(
                "candidate must read current state and may not regress its schema",
            ));
        }
        let active = boot.active.filter(|_| boot.stable);
        for release in active.iter().chain(&boot.healthy) {
            if reads_both(release.schema, current, candidate.writes) {
                if let Ok(pin) = self.verify_recovery(*release) {
                    return Ok(Some((*release, pin)));
                }
            }
        }
        if reads_both(self.embedded, current, candidate.writes) {
            Ok(None)
        } else {
            Err(Error::Schema(
                "install intact recovery that reads the current and migrated state",
            ))
        }
    }

    pub fn quarantined(&self) -> Result<Vec<QuarantinedRelease>> {
        (1..=self.quarantine_count()?)
            .map(|entry| self.read_quarantine(entry))
            .collect()
    }

    fn quarantine_count(&self) -> Result<u64> {
        Ok(self.boot_record()?.quarantine)
    }

    fn check_quarantine(&self, count: u64, id: ReleaseId) -> Result<()> {
        for entry in 1..=count {
            if self.read_quarantine(entry)?.release == id {
                return Err(Error::Quarantined);
            }
        }
        Ok(())
    }

    fn read_quarantine(&self, entry: u64) -> Result<QuarantinedRelease> {
        record::read_quarantine(&self.quarantine_path(entry))?.ok_or(Error::LaunchRecord)
    }

    pub(crate) fn quarantine_path(&self, entry: u64) -> PathBuf {
        self.root.join(format!("quarantine-{entry}.json"))
    }

    /// Opens the immutable embedded bundle directly, or verifies and pins an installed selection.
    pub fn open_generation(&mut self, selection: ActiveRelease) -> Result<Generation> {
        if selection == ActiveRelease::Embedded {
            return Ok(Generation::embedded(
                self.embedded_assets.clone(),
                self.embedded_directory.clone(),
            ));
        }
        let (lock, boot, binary) = self.lock_selection(None)?;
        if self.launch_selection(&boot, &binary) != selection {
            return Err(Error::StaleRelease);
        }
        let release = boot.active.ok_or(Error::StaleRelease)?;
        let (directory, pin) = self.pin_release(release)?;
        drop(lock);
        let generation = self.load_pinned(release, directory, pin)?;
        let (_lock, current, binary) = self.lock_selection(None)?;
        if current.activation != boot.activation
            || self.launch_selection(&current, &binary) != selection
        {
            return Err(Error::StaleRelease);
        }
        Ok(generation)
    }

    fn pin_release(&self, release: Release) -> Result<(Directory, record::Lock)> {
        let directory = self.release_directory(release.id.manifest_sha256)?;
        let pin = pin(&directory)?;
        Ok((directory, pin))
    }

    fn load_pinned(
        &self,
        release: Release,
        directory: Directory,
        pin: record::Lock,
    ) -> Result<Generation> {
        let manifest = Self::manifest_in(
            &directory,
            release.id.manifest_sha256,
            release.manifest_bytes,
        )?;
        Ok(Generation::installed(&self.root, manifest.assets, pin))
    }

    pub(crate) fn preview(&self, selected: Option<Release>) -> Result<Generation> {
        if let Some(release) = selected {
            let (directory, pin) = self.pin_release(release)?;
            self.load_pinned(release, directory, pin)
        } else {
            Ok(Generation::embedded(
                self.embedded_assets.clone(),
                self.embedded_directory.clone(),
            ))
        }
    }

    pub(crate) fn missing_blobs_importing_embedded(&mut self, id: ReleaseId) -> Result<Vec<Blob>> {
        let missing = self.missing_blobs(id)?;
        let mut remaining = Vec::with_capacity(missing.len());
        let embedded = Generation::embedded(
            self.embedded_assets.clone(),
            self.embedded_directory.clone(),
        );
        for blob in missing {
            let asset = self
                .embedded_assets
                .entries()
                .find(|(_, candidate)| *candidate == blob)
                .map(|(name, _)| name.to_owned())
                .and_then(|name| embedded.open_asset(&name).ok());
            if !asset.is_some_and(|asset| self.import_embedded_blob(blob.sha256, asset).is_ok()) {
                remaining.push(blob);
            }
        }
        Ok(remaining)
    }
}

fn compact_receipt(manifest: &mut BundleManifest) -> Result<Vec<u8>> {
    let assets = std::mem::take(&mut manifest.assets);
    let receipt = serde_json::to_vec(manifest);
    manifest.assets = assets;
    Ok(receipt?)
}

fn reads_both(schema: Schema, current: u32, migrated: u32) -> bool {
    schema.reads(current) && schema.reads(migrated)
}
