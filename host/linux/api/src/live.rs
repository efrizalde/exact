//! A query worker travels beside one plan. Its digest detects mixed products (LLP 1231.000 D28).
use super::*;
use exact_core_plan::host_facts;
use std::collections::{BTreeMap, BTreeSet};

pub const FILE: &str = "app.queries";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub package: String,
    digest: Option<[u8; 32]>,
}

pub(super) fn provider(_plan: &Plan) -> Provider {
    #[cfg(feature = "query-clock")]
    if exact_origin_state::time::reads_wall_clock(_plan) {
        return Provider::TimedQueries;
    }
    Provider::Queries
}

/// Each surface has one locally linked provider. Installed query products have none.
pub fn drawing_services(p: &Plan, providers: &[(String, usize)]) -> Result<(), String> {
    let mut arities = BTreeMap::new();
    for (name, arity) in providers {
        if arities.insert(name.as_str(), *arity).is_some() {
            return Err(format!("duplicate provider for canvas surface {name}"));
        }
    }
    let complete = p
        .surfaces
        .iter()
        .all(|row| arities.get(p.str(row.name)) == Some(&(row.args.len as usize)));
    services(p, complete)
}

fn services(p: &Plan, supported_surfaces: bool) -> Result<(), String> {
    let mut missing = BTreeSet::new();
    let status = |name: &str| {
        matches!(name, "exactDelivery" | "exactActivities")
            || (cfg!(feature = "query-clock") && name == "exactTime")
    };
    for row in &p.sources {
        let name = p.str(row.name);
        if exact_plan::host_owned_source(name) && name != "exactViewport" && !status(name) {
            missing.insert(name);
        }
    }
    for row in &p.resources {
        let name = p.str(row.source);
        if !status(name) {
            continue;
        }
        let unavailable = name == "exactDelivery"
            && p.type_(row.ty).fields.iter().any(|id| {
                matches!(
                    p.str(p.field(id).name),
                    "version" | "buildNumber" | "compatibilityId"
                )
            });
        if unavailable || host_facts::project(p, row, &Default::default()).is_none() {
            missing.insert(name);
        }
    }
    if !supported_surfaces {
        missing.insert("drawing surfaces");
    }
    if exact_core_link::reader::selected(p)
        || p.nodes
            .iter()
            .any(|n| NodeType::from_wire(n.node_type) == Some(NodeType::WebView))
    {
        missing.insert("embedded document");
    }
    if !p.fetches.is_empty() {
        missing.insert("HTTP");
    }
    if !p.modules.is_empty() {
        missing.insert("module calls");
    }
    if exact_core_plan::any_command(p, |name, _| {
        matches!(name, "deliveryActivate" | "deliveryCheck")
    }) {
        missing.insert("delivery commands");
    }
    if !p.mutations.is_empty() {
        missing.insert("mutations");
    }
    if !missing.is_empty() {
        return Err(format!(
            "Linux live Rust queries also need support for {}",
            missing.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    let queries = exact_core_plan::app_sources(p);
    if queries.is_empty()
        || queries
            .iter()
            .any(|name| !p.resources.iter().any(|row| p.str(row.source) == name))
    {
        return Err("Linux live Rust expects declared resource queries".into());
    }
    Ok(())
}

pub(super) fn validate(app: &App, p: &Plan, r: &Receipt) -> Result<(), String> {
    if app.world.is_some()
        || app.regions.is_some()
        || app.workspace.is_some()
        || r.package.is_empty()
    {
        return Err("Linux live Rust requires one declared module".into());
    }
    services(p, p.surfaces.is_empty())
}

pub fn describe(root: &Path, p: &Plan, dev: bool, package: &str) -> Result<App, String> {
    services(p, p.surfaces.is_empty())?;
    let payload = Payload::Queries(Receipt {
        package: package.to_owned(),
        digest: None,
    });
    super::describe_inner(root, p, dev, Some(payload))
}

fn fingerprint(file: &Path, plan: &Plan, package: &str) -> Result<[u8; 32], String> {
    let mut worker = fs::File::open(file).map_err(|e| format!("open {FILE}: {e}"))?;
    let mut hash = Sha256::new();
    hash.update(provider(plan).protocol());
    hash.update(Sha256::digest(package.as_bytes()));
    hash.update(Sha256::digest(plan.encode()));
    let n = std::io::copy(&mut worker, &mut hash).map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("empty Linux Rust worker".into());
    }
    Ok(hash.finalize().into())
}

pub fn seal(app: &mut App, plan: &Plan, file: &Path) -> Result<(), String> {
    let Some(Payload::Queries(r)) = &mut app.payload else {
        return Err("missing query provider".into());
    };
    r.digest = Some(fingerprint(file, plan, &r.package)?);
    Ok(())
}

pub(super) fn encode(out: &mut Vec<u8>, r: &Receipt, p: &Plan) -> Result<(), String> {
    r.digest.ok_or("unbound Linux query worker")?;
    serde_json::to_writer(&mut *out, r).map_err(|e| e.to_string())?;
    out.push(b'\n');
    out.extend(p.encode());
    Ok(())
}

pub fn decode(bytes: &[u8], file: &Path, presenter: Provider) -> Result<(App, Plan), String> {
    let (mut header, body) = unpack(bytes)?;
    if header.protocol != presenter.protocol() {
        return Err("expected Linux query presenter".into());
    }
    let split = body
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("missing query plan")?;
    let r: Receipt = serde_json::from_slice(&body[..split]).map_err(|e| e.to_string())?;
    let p = Plan::decode(&body[split + 1..]).map_err(|e| format!("{e:?}"))?;
    if r.digest != Some(fingerprint(file, &p, &r.package)?) {
        return Err("Linux query worker and plan do not match".into());
    }
    header.app.payload = Some(Payload::Queries(r));
    Ok((validate_header::<false, true>(header, &p)?, p))
}
