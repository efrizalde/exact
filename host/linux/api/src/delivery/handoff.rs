//! Signed, in-process GTK updates (LLP 1231.000 D30).
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub(super) installed: Option<Identity>,
    slots: BTreeMap<String, String>,
}

impl Handoff {
    pub(crate) fn check(&self, app: &App, p: &Plan, data: bool) -> Result<(), String> {
        let allowed = |name: &str| matches!(name, "exactDelivery" | "exactViewport");
        if !data
            || app.dev
            || app.provider(p) != Provider::Live
            || app.binding.is_some()
            || app.workspace.is_some()
            || !app.vectors.is_empty()
            || !app.images.empty()
            || !p.timers.is_empty()
            || !p.sequences.is_empty()
            || !p.mutations.is_empty()
            || !p.fetches.is_empty()
            || !p.component_use_actions.is_empty()
            || exact_core_link::reader::selected(p)
            || p.sources.iter().any(|s| !allowed(p.str(s.name)))
            || p.resources.iter().any(|r| !allowed(p.str(r.source)))
            || !p
                .resources
                .iter()
                .any(|r| p.str(r.source) == "exactDelivery")
            || !unavailable_fields(p, self.installed.as_ref(), false)?.is_empty()
        {
            return Err("Use a local release with ordinary controls, exactDelivery and optional viewport reads for live GTK delivery.".into());
        }
        if exact_core_plan::any_command(p, |name, n| {
            !matches!(
                (name, n),
                ("deliveryCheck" | "deliveryActivate", 0) | ("setScheme", 1)
            )
        }) {
            return Err("Use only deliveryCheck(), deliveryActivate() and setScheme(mode) in a live GTK release.".into());
        }
        let names = root_slots(p).map(|(name, _)| name).collect::<Vec<_>>();
        if self.slots.len() != names.len()
            || self.slots.values().collect::<BTreeSet<_>>().len() != names.len()
            || names.iter().any(|name| {
                self.slots
                    .get(*name)
                    .is_none_or(|id| id.trim().is_empty() || id.len() > 128)
            })
        {
            return Err(format!(
                "Declare a stable meaning for every live GTK state slot {names:?}."
            ));
        }
        Ok(())
    }
}

fn root_slots(plan: &Plan) -> impl Iterator<Item = (&str, exact_plan::TypesId)> {
    plan.slots.iter().enumerate().filter_map(move |(i, s)| {
        exact_core_plan::is_carryable_root_slot(plan, exact_plan::SlotsId(i as u32))
            .then(|| (plan.str(s.name), s.ty))
    })
}

/// Both directions must carry the same values, including after edits in the new UI.
pub fn compatible(old: (&App, &Plan), new: (&App, &Plan)) -> bool {
    let (Some(Payload::Live(a)), Some(Payload::Live(b))) = (&old.0.payload, &new.0.payload) else {
        return false;
    };
    if a.slots != b.slots
        || old.1.router.is_some() != new.1.router.is_some()
        || [old.1, new.1]
            .iter()
            .any(|p| p.slots.iter().any(|s| s.late || s.owner.is_some()))
    {
        return false;
    }
    let types: BTreeMap<_, _> = root_slots(new.1).collect();
    root_slots(old.1).all(|(name, ty)| {
        types.get(name).is_some_and(|other| {
            exact_core_plan::types_compatible(old.1, ty, new.1, *other)
                && exact_core_plan::types_compatible(new.1, *other, old.1, ty)
        })
    })
}

/// Each root slot has an author-supplied semantic ID. Change it when the same
/// value would have a different meaning, such as an index into a reordered list.
pub fn live_product(
    root: &Path,
    plan: &Plan,
    release: Release<'_>,
    slots: &[(&str, &str)],
) -> Result<App, String> {
    let handoff = Handoff {
        installed: read(root, plan, Some(release))?,
        slots: slots
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    };
    if handoff.slots.len() != slots.len() {
        return Err("Declare each live GTK state slot once.".into());
    }
    describe_inner(root, plan, false, Some(Payload::Live(handoff)))
}

pub fn decode_live(bytes: &[u8]) -> Result<(App, Plan), String> {
    let (mut header, body) = unpack(bytes)?;
    if header.protocol != Provider::Live.protocol() {
        return Err("Use the signed live GTK presenter.".into());
    }
    let split = body
        .iter()
        .position(|c| *c == b'\n')
        .ok_or("missing live GTK state contract")?;
    let contract = serde_json::from_slice(&body[..split]).map_err(|e| e.to_string())?;
    let plan = Plan::decode(&body[split + 1..]).map_err(|e| format!("{e:?}"))?;
    header.app.payload = Some(Payload::Live(contract));
    Ok((validate_header::<false, true>(header, &plan)?, plan))
}
