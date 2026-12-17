//! Signed content for Linux GTK (LLP 1231.000 D30).
use super::*;
use exact_core_plan::host_facts::DeliveryFacts;
use exact_delivery::{
    encode_hex,
    host::{HostConfig, HostSession, SignedUpdateMetadata, BUNDLE_JSON_LIMIT, METADATA_JSON_LIMIT},
    ActiveRelease, Blob, BundleManifest, Delivery, DeliveryBootstrap, EmbeddedBundle,
    PriorTermination, ReleaseId, Schema, SignedUpdate,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::Arc,
    time::{Instant, SystemTime},
};

mod health;
#[cfg(feature = "signed-live")]
pub(in crate::desktop) mod live;
pub(super) use health::Witness;
#[cfg(feature = "signed-live")]
pub use live::EVOLUTION;

const ASSET: &str = "app.exact";
const SCHEMA: Schema = Schema {
    min_read: 1,
    max_read: 1,
    writes: 1,
};

/// A launcher supplies its own baked bootstrap and embedded file receipt.
/// An update changes neither the presenter nor the installed binary identity.
pub struct Installation {
    config: HostConfig,
    presenter: api::Provider,
    installed: DeliveryFacts,
    #[cfg(feature = "signed-live")]
    name: String,
}

struct Content {
    app: api::App,
    plan: exact_plan::Plan,
    catalogue: vector::Catalogue,
    facts: DeliveryFacts,
}

fn decode(bytes: &[u8], presenter: api::Provider, id: &str) -> Result<Content, String> {
    let (app, plan) = match presenter {
        api::Provider::Plain => api::decode_desktop::<false, false>(bytes)?,
        #[cfg(feature = "signed-live")]
        api::Provider::Live => api::delivery::decode_live(bytes)?,
        _ => api::delivery::decode_for(bytes, presenter)?,
    };
    if app.id != id || app.dev || app.provider(&plan) != presenter {
        return Err("Rebuild a Linux release for the installed application and presenter.".into());
    }
    let catalogue = vector::decode(&app)?;
    vector::symbols(&app.images)?;
    let facts = api::delivery::installed(&app)
        .map(|v| v.facts())
        .unwrap_or_default();
    Ok(Content {
        app,
        plan,
        catalogue,
        facts,
    })
}

fn detail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Installation {
    /// Call before starting GTK. Use a private directory owned by this user.
    pub fn open(
        bootstrap: &[u8],
        embedded: Blob,
        directory: &Path,
        private: &Path,
    ) -> Result<Self, String> {
        let (boot, _) = DeliveryBootstrap::parse_for_launch(bootstrap).map_err(detail)?;
        let presenter = [
            api::Provider::Plain,
            api::Provider::Facts,
            #[cfg(feature = "signed-live")]
            api::Provider::Live,
        ]
        .into_iter()
        .find(|p| p.protocol() == boot.target)
        .ok_or("Use a supported signed Linux presenter protocol.")?;
        if boot.runtime_abi != 1
            || boot.plan_format != exact_plan::FORMAT_VERSION
            || boot.schema_version != SCHEMA.writes
            || boot.min_schema_version.unwrap_or(SCHEMA.writes) != SCHEMA.writes
            || !boot.grants.is_empty()
            || !boot.linked_capabilities.is_empty()
            || boot.embedded_bundle_id.as_deref() != Some(&encode_hex(embedded.sha256))
            || embedded.bytes > BUNDLE_JSON_LIMIT as u64
        {
            return Err("Rebuild the Linux launcher with the embedded package receipt and matching update profile.".into());
        }
        let meta = private.symlink_metadata().map_err(detail)?;
        if !meta.is_dir()
            || meta.uid() != rustix::process::geteuid().as_raw()
            || meta.mode() & 0o077 != 0
            || private.canonicalize().map_err(detail)? != private
        {
            return Err(
                "Use an absolute, private Linux update directory owned by the current user.".into(),
            );
        }
        let scope =
            serde_json::to_vec(&(&boot.domain, &boot.channel, &boot.target)).map_err(detail)?;
        let root = private.join(encode_hex(Sha256::digest(scope).into()));
        let assets = [(ASSET.into(), embedded)].into();
        #[cfg(feature = "signed-live")]
        let assets = live::embedded(presenter, directory, assets)?;
        let config = boot.into_host_config(root, directory.to_owned(), SCHEMA, assets);
        let data = read_embedded(&config)?;
        let embedded = decode(&data, presenter, &boot.domain)?;
        Ok(Self {
            config,
            presenter,
            installed: embedded.facts,
            #[cfg(feature = "signed-live")]
            name: embedded.app.name,
        })
    }

    fn content(&self, bytes: &[u8]) -> Result<Content, String> {
        let content = decode(bytes, self.presenter, &self.config.bootstrap.domain)?;
        if content.facts != self.installed {
            return Err(
                "Keep the installed version and build number in a Linux content update.".into(),
            );
        }
        Ok(content)
    }

    /// Check a signed release and select it for future openings. Existing
    /// sessions keep their generation. Call this off the GTK thread.
    pub fn install(&self, metadata: &[u8], package: &[u8]) -> Result<ReleaseId, String> {
        self.install_at(metadata, package, || {
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs())
        })
    }

    fn install_at(
        &self,
        metadata: &[u8],
        package: &[u8],
        now: impl Fn() -> Option<u64>,
    ) -> Result<ReleaseId, String> {
        if metadata.len() > METADATA_JSON_LIMIT || package.len() > BUNDLE_JSON_LIMIT {
            return Err("Linux update exceeds the signed metadata or package limit.".into());
        }
        let meta: SignedUpdateMetadata = serde_json::from_slice(metadata).map_err(detail)?;
        let roots: Vec<_> = meta.root_chain.iter().map(String::as_bytes).collect();
        let update = SignedUpdate {
            now: now(),
            root_chain: &roots,
            timestamp: meta.timestamp.as_deref().map(str::as_bytes),
            targets: meta.targets.as_bytes(),
            manifest: meta.manifest.as_bytes(),
        };
        let cfg = &self.config;
        read_embedded(cfg)?;
        let mut store = Delivery::open(
            &cfg.store_root,
            cfg.envelope.clone(),
            EmbeddedBundle {
                directory: cfg.embedded_dir.clone(),
                schema: SCHEMA,
                assets: Arc::new(cfg.embedded_assets.clone()),
            },
            cfg.bootstrap.clone().into_trust_state(),
        )
        .map_err(detail)?;
        let id = store.stage_update(update, SCHEMA.writes).map_err(detail)?;
        let manifest: BundleManifest = serde_json::from_str(&meta.manifest).map_err(detail)?;
        if !(1..(1u64 << 53)).contains(&id.sequence) {
            return Err(
                "Use a positive, exactly representable Linux update sequence below 2^53.".into(),
            );
        }
        if manifest.schema != SCHEMA || manifest.assets.len() != cfg.embedded_assets.len() {
            return Err("Use the installed schema and asset set for the Linux update.".into());
        }
        let blob = *manifest
            .assets
            .get(ASSET)
            .ok_or("Include app.exact in the signed release.")?;
        exact_delivery::verify_blob(package, blob).map_err(detail)?;
        self.content(package)?;
        #[cfg(feature = "signed-live")]
        if self.presenter == api::Provider::Live {
            live::stage(cfg, &manifest, &mut store, id)?;
        }
        store.stage_blob(id, blob.sha256, package).map_err(detail)?;
        store.activate_at(id, SCHEMA.writes, now).map_err(detail)?;
        Ok(id)
    }

    fn launch(&self) -> Result<HostSession, String> {
        let session =
            HostSession::launch(self.config.clone(), PriorTermination::Unknown).map_err(detail)?;
        if matches!(session.active_release(), ActiveRelease::Staged(_))
            && session.boot_id().is_none()
        {
            return Err(
                "Another process owns this Linux update. Close it before opening a second copy."
                    .into(),
            );
        }
        Ok(session)
    }

    fn load(&self, session: &HostSession) -> Result<Content, String> {
        #[cfg(feature = "signed-live")]
        if self.presenter == api::Provider::Live {
            live::verify(session)?;
        }
        self.mounted(
            &session.open_asset(ASSET).map_err(detail)?,
            session.active_release(),
        )
    }

    fn mounted(&self, bytes: &[u8], release: ActiveRelease) -> Result<Content, String> {
        let mut content = self.content(bytes)?;
        let cfg = &self.config;
        content.facts.stream = format!("{}/{}", cfg.bootstrap.channel, cfg.envelope.target);
        if let ActiveRelease::Staged(id) = release {
            content.facts.seq = id.sequence;
        }
        Ok(content)
    }
}

fn read_embedded(config: &HostConfig) -> Result<Vec<u8>, String> {
    let receipt = config.embedded_assets[ASSET];
    let mut file = fs::File::open(config.embedded_dir.join(ASSET))
        .map_err(detail)?
        .take(receipt.bytes + 1);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(detail)?;
    exact_delivery::verify_blob(bytes.as_slice(), receipt).map_err(detail)?;
    Ok(bytes)
}

#[cfg(test)]
#[path = "../../tests/desktop/updates.rs"]
mod tests;
