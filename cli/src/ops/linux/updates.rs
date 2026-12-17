//! Opt-in Linux delivery (LLP 1231.000 D30).
use super::*;
use api::delivery::package::{self, Stamp};
use exact_delivery::{encode_hex, DeliveryBootstrap};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Setting {
    NextLaunch {},
    Live { slots: BTreeMap<String, String> },
}

pub(super) fn setting(root: &Path) -> Result<Option<Setting>, String> {
    contract::Manifest::read(root)?
        .json
        .pointer("/host/linux/updates")
        .map(|value| Setting::deserialize(value).map_err(|e| format!("host.linux.updates: {e}")))
        .transpose()
}

pub(super) struct Package {
    boot: DeliveryBootstrap,
    bytes: Option<Vec<u8>>,
    live: bool,
}

const NATIVE: &str = "linux-native.json";

impl Setting {
    pub(super) fn prepare(
        self,
        root: &Path,
        plan: &exact_plan::Plan,
        release: Option<api::delivery::Release<'_>>,
    ) -> Result<(api::App, Package), String> {
        let mut data = Vec::new();
        fs::File::open(root.join("delivery.json"))
            .and_then(|file| {
                file.take(exact_delivery::BOOTSTRAP_LIMIT as u64 + 1)
                    .read_to_end(&mut data)
            })
            .map_err(|e| format!("delivery.json: {e}"))?;
        let (mut boot, _) = DeliveryBootstrap::parse_and_validate(&data)
            .map_err(|e| format!("delivery.json: {e}"))?;
        if drawing::setting(root)?.is_some() {
            let live = match self {
                Self::NextLaunch {} => false,
                Self::Live { slots } if slots.is_empty() => true,
                Self::Live { .. } => {
                    return Err("A live drawing retains its session. Set slots to {}.".into())
                }
            };
            if root.join("app.ts").exists() || root.join("app.ibc").exists() {
                return Err(
                    "Use only the installed Linux drawing worker for signed updates.".into(),
                );
            }
            package::validate(&boot)?;
            let native = if boot.target == "linux" {
                if boot.embedded_bundle_id.is_some() || root.join(NATIVE).exists() {
                    return Err("Start a new Linux drawing release without a prior receipt or linux-native.json.".into());
                }
                None
            } else {
                if package::presenter(&boot)? != api::Provider::DrawingActivities {
                    return Err("Use delivery.json from the installed drawing release.".into());
                }
                let mut data = String::new();
                fs::File::open(root.join(NATIVE))
                    .and_then(|f| f.take(4097).read_to_string(&mut data))
                    .map_err(|e| format!("{NATIVE}: {e}"))?;
                if data.len() > 4096 {
                    return Err("Oversized linux-native.json".into());
                }
                let native: api::delivery::linked::Native =
                    serde_json::from_str(&data).map_err(|e| format!("{NATIVE}: {e}"))?;
                if release.is_some_and(|v| v.version != native.version) {
                    return Err("Build content with the installed Linux version.".into());
                }
                Some(native)
            };
            let identity = release.or_else(|| {
                native.as_ref().map(|n| api::delivery::Release {
                    version: &n.version,
                    build_number: None,
                })
            });
            let (app, _) = ordinary(root, plan, false, identity)?;
            if boot.domain != app.id {
                return Err("Match delivery.json to app.id.".into());
            }
            let bytes = if let Some(native) = native {
                drawing::check_sources(root, &app, &native)?;
                let (profile, bytes) = api::delivery::linked::build(app.clone(), plan, native)?;
                if profile != boot.target {
                    return Err("Keep the installed native files, roles, activities, page, version and logic. Reinstall for changes beyond literal labels and styles.".into());
                }
                if bytes.len() > exact_delivery::host::BUNDLE_JSON_LIMIT {
                    return Err("Linux drawing update exceeds the package limit.".into());
                }
                Some(bytes)
            } else {
                None
            };
            return Ok((app, Package { boot, bytes, live }));
        }
        if root.join("app.ts").exists()
            || root.join("app.ibc").exists()
            || exact_static_web::rust_snapshot::package(root)
                .map_err(|e| e.detail)?
                .is_some()
        {
            return Err(
                "Linux updates require a self-contained Contract app without a worker.".into(),
            );
        }
        let app = match &self {
            Self::NextLaunch {} => api::delivery::product(root, plan, false, release)?,
            Self::Live { slots } => api::delivery::live_product(
                root,
                plan,
                release.unwrap_or(api::delivery::Release {
                    version: env!("CARGO_PKG_VERSION"),
                    build_number: None,
                }),
                &slots
                    .iter()
                    .map(|(name, id)| (name.as_str(), id.as_str()))
                    .collect::<Vec<_>>(),
            )?,
        };
        let bytes = api::encode(&app, plan)?;
        let embedded = package::blob(&bytes);
        let provider = app.provider(plan);
        if boot.target == "linux" {
            boot.target = provider.protocol();
        }
        boot.embedded_bundle_id
            .get_or_insert_with(|| encode_hex(embedded.sha256));
        if boot.domain != app.id || package::installed_profile(&boot, embedded)? != provider {
            return Err("Match delivery.json to app.id and the installed Linux presenter.".into());
        }
        let package = Package {
            boot,
            bytes: Some(bytes),
            live: provider == api::Provider::Live,
        };
        package.validate_size()?;
        Ok((app, package))
    }
}

impl Package {
    pub(super) fn live(&self) -> bool {
        self.live
    }

    fn validate_size(&self) -> Result<(), String> {
        if serde_json::to_vec(&self.boot)
            .map_err(|e| e.to_string())?
            .len()
            > exact_delivery::BOOTSTRAP_LIMIT
        {
            return Err("Shorten delivery.json so the resolved bootstrap fits in 32 KiB.".into());
        }
        Ok(())
    }

    pub(super) fn bind(
        &mut self,
        dir: &Path,
        app: &api::App,
        plan: &exact_plan::Plan,
        native: api::delivery::linked::Native,
    ) -> Result<(), String> {
        let (profile, bytes) = api::delivery::linked::build(app.clone(), plan, native.clone())?;
        if self.live != package::live_target(&profile) {
            return Err("The Linux drawing update mode changed during the build.".into());
        }
        self.boot.target = profile;
        let embedded = package::blob(&bytes);
        self.boot.embedded_bundle_id = Some(encode_hex(embedded.sha256));
        package::installed_profile(&self.boot, embedded)?;
        self.validate_size()?;
        self.bytes = Some(bytes);
        fs::write(
            dir.join(NATIVE),
            serde_json::to_vec(&native).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        self.write(dir).map_err(|e| e.to_string())
    }

    pub(super) fn content(&self) -> Option<&[u8]> {
        self.bytes.as_deref()
    }

    pub(super) fn report(&self) -> serde_json::Value {
        let boot = &self.boot;
        json!({"mode":if self.live {"live"}else{"nextLaunch"},"target":self.bytes.as_ref().map(|_|&boot.target),
              "channel":boot.channel,"domain":boot.domain,"root_version":boot.root_version,
              "embedded_bundle_id":boot.embedded_bundle_id,"bytes":self.bytes.as_ref().map(Vec::len),
              "bootstrap":"delivery.json","trust":"installed executable"})
    }

    pub(super) fn write(&self, dir: &Path) -> std::io::Result<()> {
        let bytes = self
            .content()
            .ok_or_else(|| std::io::Error::other("Link the Linux drawing presenter first."))?;
        let stamp = Stamp {
            bootstrap: self.boot.clone(),
            embedded: package::blob(bytes),
        };
        fs::write(dir.join("app.exact"), bytes)?;
        fs::write(dir.join("delivery.json"), serde_json::to_vec(&self.boot)?)?;
        if self.live {
            fs::write(dir.join("evolution.json"), package::EVOLUTION)?;
        }
        fs::OpenOptions::new()
            .append(true)
            .open(dir.join("app"))?
            .write_all(&stamp.encode().map_err(std::io::Error::other)?)
    }
}
