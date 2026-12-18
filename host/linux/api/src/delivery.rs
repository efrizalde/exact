//! Linux installation and delivery facts for the engine's exactDelivery resource (LLP 1231.000 D30).
use super::*;
#[cfg(all(feature = "signed-updates", feature = "drawing-activities"))]
pub mod linked;
#[cfg(feature = "signed-updates")]
pub mod package;
use exact_core_plan::host_facts::{self, DeliveryFacts};
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
pub struct Release<'a> {
    pub version: &'a str,
    pub build_number: Option<&'a str>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Identity {
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build_number: Option<String>,
}

pub fn numeric(value: &str) -> bool {
    value.len() <= 64
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn fields(p: &Plan) -> (bool, bool) {
    let (mut version, mut build) = (false, false);
    for row in p
        .resources
        .iter()
        .filter(|row| p.str(row.source) == "exactDelivery")
    {
        for id in p.type_(row.ty).fields.iter() {
            match p.str(p.field(id).name) {
                "version" => version = true,
                "buildNumber" => build = true,
                _ => {}
            }
        }
    }
    (version, build)
}

pub(super) fn read(
    root: &Path,
    p: &Plan,
    release: Option<Release<'_>>,
) -> Result<Option<Identity>, String> {
    let (version, build) = fields(p);
    if !version && !build {
        return Ok(None);
    }
    let release = release.unwrap_or(Release {
        version: env!("CARGO_PKG_VERSION"),
        build_number: None,
    });
    let build_number = if !build {
        None
    } else if let Some(value) = release.build_number {
        Some(value.to_owned())
    } else {
        let json = manifest(root)?;
        let value = json
            .pointer("/host/linux/buildNumber")
            .or_else(|| json.pointer("/app/buildNumber"));
        Some(
            value
                .and_then(|v| v.as_str())
                .ok_or("set host.linux.buildNumber or app.buildNumber to a numeric string")?
                .to_owned(),
        )
    };
    Ok(Some(Identity {
        version: version.then(|| release.version.to_owned()),
        build_number,
    }))
}

fn validate(p: &Plan, identity: Option<&Identity>) -> Result<(), String> {
    let (version, build) = fields(p);
    let Some(id) = identity else {
        return if version || build {
            Err("missing Linux exactDelivery metadata".into())
        } else {
            Ok(())
        };
    };
    if (!version && !build) || id.version.is_some() != version || id.build_number.is_some() != build
    {
        return Err("Linux exactDelivery fields do not match this plan".into());
    }
    if id.version.as_deref().is_some_and(|s| !numeric(s)) {
        return Err("invalid Linux package version".into());
    }
    if id.build_number.as_deref().is_some_and(|s| !numeric(s)) {
        return Err(
            "use a numeric buildNumber of at most 64 characters, with optional dots".into(),
        );
    }
    Ok(())
}

impl Identity {
    pub fn build_number(&self) -> Option<&str> {
        self.build_number.as_deref()
    }

    pub fn facts(&self) -> DeliveryFacts {
        DeliveryFacts {
            version: self.version.clone().unwrap_or_default(),
            build_number: self.build_number.clone().unwrap_or_default(),
            ..Default::default()
        }
    }
}

pub fn installed(app: &App) -> Option<&Identity> {
    match &app.payload {
        Some(Payload::Facts(id)) => id.as_ref(),
        #[cfg(feature = "signed-live")]
        Some(Payload::Live(handoff)) => handoff.installed.as_ref(),
        #[cfg(feature = "queries")]
        _ => live::receipt(app).and_then(|r| r.installed.as_ref()),
        #[cfg(not(feature = "queries"))]
        _ => None,
    }
}

pub(super) fn status(name: &str, clock: bool) -> bool {
    matches!(name, "exactDelivery" | "exactActivities") || (clock && name == "exactTime")
}

pub(super) fn unavailable<'p>(
    p: &'p Plan,
    identity: Option<&Identity>,
    clock: bool,
) -> Result<BTreeSet<&'p str>, String> {
    let mut missing = unavailable_fields(p, identity, clock)?;
    if exact_core_plan::any_command(p, |name, _| {
        matches!(name, "deliveryActivate" | "deliveryCheck")
    }) {
        missing.insert("delivery commands");
    }
    Ok(missing)
}

pub(super) fn unavailable_fields<'p>(
    p: &'p Plan,
    identity: Option<&Identity>,
    clock: bool,
) -> Result<BTreeSet<&'p str>, String> {
    validate(p, identity)?;
    let mut facts = host_facts::HostFacts::default();
    if let Some(id) = identity {
        facts.delivery = id.facts();
    }
    let mut missing = BTreeSet::new();
    for row in &p.resources {
        let name = p.str(row.source);
        if !status(name, clock) {
            continue;
        }
        let unavailable = name == "exactDelivery"
            && p.type_(row.ty)
                .fields
                .iter()
                .any(|id| p.str(p.field(id).name) == "compatibilityId");
        if unavailable || host_facts::project(p, row, &facts).is_none() {
            missing.insert(name);
        }
    }
    Ok(missing)
}

pub(super) fn requested(p: &Plan) -> bool {
    p.resources.iter().any(|r| status(p.str(r.source), false))
}

pub fn product(
    root: &Path,
    p: &Plan,
    dev: bool,
    release: Option<Release<'_>>,
) -> Result<App, String> {
    #[cfg(feature = "wall-clock")]
    let timed = services::needs_clock(p);
    #[cfg(not(feature = "wall-clock"))]
    let timed = false;
    if !timed && !requested(p) {
        return super::describe(root, p, dev);
    }
    let installed = read(root, p, release)?;
    describe_inner(root, p, dev, Some(Payload::Facts(installed)))
}

pub(super) fn standalone(p: &Plan, identity: Option<&Identity>, timed: bool) -> Result<(), String> {
    let allowed = |name: &str| name == "exactViewport" || status(name, timed);
    if (!timed && !requested(p))
        || p.sources.iter().any(|s| !allowed(p.str(s.name)))
        || p.resources.iter().any(|r| !allowed(p.str(r.source)))
        || !p.mutations.is_empty()
        || !p.fetches.is_empty()
        || exact_core_link::reader::selected(p)
    {
        return Err("Linux embedded status requires an app without other services".into());
    }
    let missing = unavailable(p, identity, timed)?;
    if !missing.is_empty() {
        return Err(format!(
            "unsupported Linux embedded status: {}",
            missing.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<(App, Plan), String> {
    decode_for(bytes, Provider::Facts)
}

pub fn decode_for(bytes: &[u8], presenter: Provider) -> Result<(App, Plan), String> {
    let (mut header, body) = unpack(bytes)?;
    if !presenter.is_facts() || header.protocol != presenter.protocol() {
        return Err("expected Linux facts presenter".into());
    }
    let split = body
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("missing embedded status plan")?;
    let installed = serde_json::from_slice(&body[..split]).map_err(|e| e.to_string())?;
    let plan = Plan::decode(&body[split + 1..]).map_err(|e| format!("{e:?}"))?;
    header.app.payload = Some(Payload::Facts(installed));
    Ok((validate_header::<false, true>(header, &plan)?, plan))
}
#[cfg(feature = "signed-live")]
mod handoff;
#[cfg(feature = "signed-live")]
pub use handoff::{compatible, decode_live, live_product, Handoff};

#[cfg(feature = "signed-live")]
pub fn live_links() -> exact_core_plan::Links {
    exact_core_plan::Links {
        native: Some(&exact_core_plan::native_tables::NativeTables::GTK_LIVE),
        ..desktop_links()
    }
}
