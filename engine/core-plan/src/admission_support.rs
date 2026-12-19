use super::*;

/// A refused boot's detail: a solver's refusal by its public name, which the host maps to
/// its fix, and any other by its verdict.
pub(crate) fn boot_refused(e: exact_core::CoreVerdict) -> String {
    use exact_core::{CoreFault, CoreVerdict, RefusalCause};
    match e {
        CoreVerdict::Refused(RefusalCause::Fault(CoreFault::LayoutRefused(key))) => {
            key.key().into()
        }
        e => format!("core boot refused: {e:?}"),
    }
}

/// A resource or fetch declaration needs a work book independently of action bodies.
pub fn needs_data(plan: &Plan) -> bool {
    !plan.resources.is_empty() || !plan.fetches.is_empty()
}

/// The work book is also needed when a decoded action sends to an app source.
pub fn uses_data(plan: &Plan, used: &Counts) -> bool {
    // A local package links its public siblings, including calls an update
    // can activate from an artifact that currently uses only a widget.
    needs_data(plan)
        || used.contains_key("opcode.Send")
        || plan
            .views
            .iter()
            .any(|row| plan.str(row.package).starts_with("local/"))
}

/// Compile a complete admitted stateless plan to the core wire format with the
/// product's links. Root constraints are supplied by the host in 1/64 px.
pub fn translate(plan: &Plan, space: Constraints, links: Links) -> Result<Vec<u8>, String> {
    translate::with_support(
        plan,
        space,
        links.lookup::<{ u32::MAX }>(),
        &mut code::Scan::default(),
        links,
    )
}

/// Link transport diagnostics only for plans that inspect failure records.
pub fn needs_failure_records(used: &Counts) -> bool {
    used.contains_key("table.mutation_failures")
        || used.contains_key("opcode.FailureMutation")
        || used.contains_key("opcode.FailureResource")
        || used.contains_key("opcode.FailureMoreResource")
}

/// The unsupported keys, with the repair for a product's list selection.
pub fn require_supported<const SELECT: u32>(admission: &Admission) -> Result<(), String> {
    admission.require_supported().map_err(|mut reason| {
        let gaps = &admission.missing;
        if SELECT & LISTS == 0 && gaps.contains_key("node.List") {
            reason.push_str(". Regenerate the product links with the list entry");
        }
        if SELECT & LISTS != 0 {
            lists::repair::<SELECT>(gaps, &mut reason);
        }
        reason
    })
}

pub(super) fn inspect_selected<const DATA: bool, const SELECT: u32>(
    input: exact_plan::input::PlanView<'_>,
    lookup: impl Fn(&str) -> Option<Lower>,
    host: AdmissionHost,
    scan: &mut code::Scan,
    links: Links,
    site: impl FnMut(AdmissionSite, &str),
) -> Result<Admission, String> {
    let p = (links.decoder.validate)(input, links.admits_pages::<SELECT>())
        .map_err(|e| format!("invalid format-7 plan: {e}"))?;
    if p.kernel_schema_digest != catalog::KERNEL_DIGEST {
        return Err("kernel schema digest differs; recompile the plan".into());
    }
    theme::in_batch(&links, p, || {
        inspection::inspect_rows::<DATA, SELECT>(p, lookup, host, scan, links, site)
    })
}

pub(super) fn inspect(
    p: &Plan,
    lookup: impl Fn(&str) -> Option<Lower>,
    scan: &mut code::Scan,
    links: Links,
) -> Result<Admission, String> {
    inspect_selected::<true, { u32::MAX }>(
        p.into(),
        lookup,
        links.admission_host(),
        scan,
        links,
        |_, _| {},
    )
}

/// A plan row responsible for a development admission finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AdmissionSite {
    Node(exact_plan::NodesId),
    Handler(exact_plan::NodesId, exact_plan::HandlersId),
    ModuleSource(exact_plan::StrId),
    Send(exact_plan::StrId),
    Binding(exact_plan::BindingsId),
    NodeBinding(exact_plan::NodesId, exact_plan::BindingsId),
    Resource(exact_plan::ResourcesId),
}
