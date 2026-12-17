//! The Linux update runner and publisher share the installed profile (LLP 1231.000 D30).
use super::*;
use exact_delivery::{encode_hex, host::BUNDLE_JSON_LIMIT, Blob, DeliveryBootstrap, Schema};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};

pub const SCHEMA: Schema = Schema {
    min_read: 1,
    max_read: 1,
    writes: 1,
};
/// The live profile permits no persistent stores or migrations.
pub const EVOLUTION: &[u8] = br#"{"collections":{},"byte_store":{"min_reader_version":1,"written_version":1},"game_save":null}"#;

pub fn blob(bytes: &[u8]) -> Blob {
    Blob {
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.len() as u64,
    }
}

pub fn presenter(boot: &DeliveryBootstrap) -> Result<Provider, String> {
    let provider = [
        Provider::Plain,
        Provider::Facts,
        #[cfg(feature = "signed-live")]
        Provider::Live,
    ]
    .into_iter()
    .find(|p| p.protocol() == boot.target);
    #[cfg(feature = "drawing-activities")]
    let provider = provider.or_else(|| {
        boot.target
            .strip_prefix(linked::PREFIX)
            .or_else(|| {
                boot.target
                    .strip_prefix(linked::LIVE_PREFIX)
                    .filter(|_| cfg!(feature = "signed-live"))
            })
            .and_then(exact_delivery::decode_hex)
            .map(|_| Provider::DrawingActivities)
    });
    let provider = provider.ok_or("Use a supported signed Linux presenter protocol.")?;
    validate(boot)?;
    if boot
        .embedded_bundle_id
        .as_deref()
        .and_then(exact_delivery::decode_hex)
        .is_none()
    {
        return Err("Provide the embedded Linux package receipt.".into());
    }
    Ok(provider)
}

#[cfg(feature = "signed-live")]
pub fn live_target(target: &str) -> bool {
    #[cfg(feature = "drawing-activities")]
    if target.starts_with(linked::LIVE_PREFIX) {
        return true;
    }
    target == Provider::Live.protocol()
}

pub fn validate(boot: &DeliveryBootstrap) -> Result<(), String> {
    if boot.runtime_abi != 1
        || boot.plan_format != exact_plan::FORMAT_VERSION
        || boot.schema_version != SCHEMA.writes
        || boot.min_schema_version.unwrap_or(SCHEMA.writes) != SCHEMA.writes
        || !boot.grants.is_empty()
        || !boot.linked_capabilities.is_empty()
    {
        return Err("Rebuild the Linux launcher with the embedded package receipt and matching update profile.".into());
    }
    Ok(())
}

pub fn installed_profile(boot: &DeliveryBootstrap, embedded: Blob) -> Result<Provider, String> {
    if boot.embedded_bundle_id.as_deref() != Some(&encode_hex(embedded.sha256))
        || embedded.bytes > BUNDLE_JSON_LIMIT as u64
    {
        return Err("Restore the installed Linux app.exact receipt.".into());
    }
    presenter(boot)
}

pub fn decode(bytes: &[u8], provider: Provider, domain: &str) -> Result<(App, Plan), String> {
    let (app, plan) = match provider {
        Provider::Plain => decode_desktop::<false, false>(bytes)?,
        #[cfg(feature = "signed-live")]
        Provider::Live => decode_live(bytes)?,
        _ => decode_for(bytes, provider)?,
    };
    if app.id != domain || app.dev || app.provider(&plan) != provider {
        return Err("Rebuild a Linux release for the installed application and presenter.".into());
    }
    Ok((app, plan))
}

#[cfg(feature = "signed-live")]
pub fn protocol() -> String {
    let profiles = [Provider::Plain, Provider::Facts, Provider::Live].map(Provider::protocol);
    format!(
        "linux-x86_64/updates-v1/{}",
        encode_hex(Sha256::digest(profiles.join("\n")).into())
    )
}

// Distribution authenticates the executable. The checksum only detects damaged stamps.
const MAGIC: &[u8; 8] = b"EXUPD001";
const LIMIT: usize = 64 * 1024;
const DAMAGED: &str =
    "Missing or damaged Linux update stamp. Install the original executable without stripping it.";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stamp {
    pub bootstrap: DeliveryBootstrap,
    pub embedded: Blob,
}

impl Stamp {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT {
            return Err(DAMAGED.into());
        }
        let len = bytes.len() as u32;
        bytes.extend_from_slice(&Sha256::digest(&bytes));
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(MAGIC);
        Ok(bytes)
    }

    pub fn read(mut image: impl Read + Seek) -> Result<Self, String> {
        let mut tail = [0; 44];
        image
            .seek(SeekFrom::End(-44))
            .and_then(|_| image.read_exact(&mut tail))
            .map_err(|_| DAMAGED)?;
        let len = u32::from_le_bytes(tail[32..36].try_into().unwrap()) as usize;
        if &tail[36..] != MAGIC || len > LIMIT {
            return Err(DAMAGED.into());
        }
        let mut bytes = vec![0; len];
        image
            .seek(SeekFrom::End(-44 - len as i64))
            .and_then(|_| image.read_exact(&mut bytes))
            .map_err(|_| DAMAGED)?;
        if Sha256::digest(&bytes)[..] != tail[..32] {
            return Err(DAMAGED.into());
        }
        serde_json::from_slice(&bytes).map_err(|_| DAMAGED.into())
    }
}

#[cfg(feature = "signed-live")]
pub fn compare(
    boot: &DeliveryBootstrap,
    recovery: (&exact_delivery::BundleManifest, &[u8]),
    candidate: (&exact_delivery::BundleManifest, &[u8]),
) -> Result<(), String> {
    let provider = presenter(boot)?;
    let check = |(manifest, bytes): (&exact_delivery::BundleManifest, &[u8])| {
        let live = live_target(&boot.target);
        if manifest.schema != SCHEMA
            || manifest.assets.len() != 1 + usize::from(live)
            || (live && manifest.assets.get("evolution.json") != Some(&blob(EVOLUTION)))
        {
            return Err("Keep the Linux schema, asset set and live evolution contract.".into());
        }
        #[cfg(feature = "drawing-activities")]
        if provider == Provider::DrawingActivities {
            linked::open(bytes, &boot.domain, &boot.target)?;
            return Ok(None);
        }
        decode(bytes, provider, &boot.domain).map(Some)
    };
    let (Some((old, a)), Some((new, b))) = (check(recovery)?, check(candidate)?) else {
        return Ok(());
    };
    if installed(&old).map(Identity::facts) != installed(&new).map(Identity::facts) {
        return Err("Keep the installed Linux version and build number.".into());
    }
    if provider == Provider::Live && !compatible((&old, &a), (&new, &b)) {
        return Err(
            "Keep compatible live GTK state in the recovery and candidate releases.".into(),
        );
    }
    Ok(())
}
