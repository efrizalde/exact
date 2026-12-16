//! Trusted native call adapters for Linux document workers (LLP 1231.000 D25).
use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub adapter: String,
    pub version: u32,
    pub sources: Vec<String>,
    pub digest: String,
    pub schema: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    adapter: String,
    version: u32,
    sources: Vec<String>,
}

pub struct Adapter {
    pub name: &'static str,
    pub version: u32,
    pub digest: &'static str,
    pub schema: &'static str,
    pub sources: &'static [&'static str],
}

pub const FIELDBOOK: Adapter = Adapter {
    name: "fieldbook",
    version: 1,
    digest: "08136be8a01a740690010b52fc56c26abc8af30d863be40c0487a289560ad63a",
    schema: "397c79a489b8a863d45dd609e32d24519ffd4d7c50ea1e6eb032b79df41b8663",
    sources: &[
        "listNotes",
        "saveNote",
        "removeNote",
        "libraryVersion",
        "checkpointDraft",
        "discardDraft",
    ],
};

const LINKED: &[Adapter] = &[FIELDBOOK];
const UPDATE: &str = "The Linux toolchain must include a matching native adapter. Restore store.rs or install the updated toolchain.";

pub fn read(root: &Path, plan: &Plan) -> Result<Option<Binding>, String> {
    declared(root, plan, &manifest(root)?)
}

pub(super) fn declared(
    root: &Path,
    plan: &Plan,
    json: &serde_json::Value,
) -> Result<Option<Binding>, String> {
    resolve(root, plan, json, LINKED)
}

pub fn resolve(
    root: &Path,
    plan: &Plan,
    json: &serde_json::Value,
    linked: &[Adapter],
) -> Result<Option<Binding>, String> {
    let path = root.join("store.rs");
    let Some(setting) = json.pointer("/host/linux/store") else {
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err(format!(
                "Declare host.linux.store to use store.rs. {UPDATE}"
            ));
        }
        return Ok(None);
    };
    let request: Request =
        serde_json::from_value(setting.clone()).map_err(|e| format!("host.linux.store: {e}"))?;
    let bytes = fs::read(path).map_err(|e| format!("store.rs: {e}. {UPDATE}"))?;
    let binding = Binding {
        adapter: request.adapter,
        version: request.version,
        schema: signature(plan, &request.sources)?,
        sources: request.sources,
        digest: format!("{:x}", Sha256::digest(bytes)),
    };
    binding.check(plan, linked)?;
    Ok(Some(binding))
}

fn signature(plan: &Plan, sources: &[String]) -> Result<String, String> {
    let mut budget = 128;
    let mut calls = std::collections::BTreeMap::new();
    for s in &plan.sources {
        let name = plan.str(s.name);
        if !sources.iter().any(|n| n == name) {
            continue;
        }
        let params = s
            .params
            .iter()
            .map(|i| regions::shape(plan, plan.source_param(i).ty, &mut budget))
            .collect::<Result<Vec<_>, _>>()?;
        let result = regions::shape(plan, s.ty, &mut budget)?;
        if calls.insert(name, (params, result)).is_some() {
            return Err(format!("Duplicate document call {name}"));
        }
    }
    let encoded = serde_json::to_vec(&calls).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}

impl Binding {
    pub fn validate(&self, plan: &Plan) -> Result<(), String> {
        self.check(plan, LINKED)
    }

    pub fn check(&self, plan: &Plan, linked: &[Adapter]) -> Result<(), String> {
        let spec = linked
            .iter()
            .find(|a| self.adapter == a.name && self.version == a.version)
            .ok_or(UPDATE)?;
        if self.digest != spec.digest {
            return Err(format!("Different store.rs for {}. {UPDATE}", self.adapter));
        }
        let calls = exact_core_plan::app_sources(plan);
        if self.sources.len() != spec.sources.len()
            || !spec.sources.iter().all(|name| {
                self.sources.iter().any(|s| s == name) && calls.iter().any(|s| s == name)
            })
            || calls.len() <= spec.sources.len()
        {
            return Err(
                "Declare each native call once and leave at least one call for app.ts".into(),
            );
        }
        if self.schema != spec.schema || signature(plan, &self.sources)? != spec.schema {
            return Err(format!(
                "The document call types differ from the linked schema. {UPDATE}"
            ));
        }
        Ok(())
    }
}
