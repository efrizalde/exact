//! An installation-scoped origin travels as one validated envelope (LLP 1231.000 D10).
use super::*;
use exact_plan::collection::{Admission, CollectionPlan, ORIGIN};

fn plan(bytes: &[u8]) -> Result<CollectionPlan, String> {
    let envelope =
        CollectionPlan::decode_with_account(bytes, Admission::Open, CollectionPlan::decode)
            .map_err(|e| format!("unsupported Linux collection: {e}"))?;
    let p = envelope.plan();
    if envelope.account_partition().is_some()
        || p.account_call().is_some()
        || envelope.declaration().authority != ORIGIN
        || p.app_id.is_empty()
        || p.sources.iter().any(|s| p.str(s.name) != "exactTime")
        || !p.fetches.is_empty()
    {
        return Err("Linux requires a device-local origin with its own app id".into());
    }
    presentation(&envelope)?;
    Ok(envelope)
}

pub(super) fn presentation(envelope: &CollectionPlan) -> Result<(), String> {
    let p = envelope.plan();
    for site in &envelope.declaration().sites {
        desktop_links().check_code(p, site.argument)?;
    }
    for node in p.nodes.iter() {
        use exact_plan::EventKind::*;
        let field = NodeType::from_wire(node.node_type) == Some(NodeType::TextInput);
        let multiline = || {
            node.bindings.iter().map(|id| p.binding(id)).any(|b| {
                b.kind == BindingKind::Prop
                    && b.id == PropId::SemanticTag as u16
                    && exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str)
                        .is_some_and(|s| p.str(exact_plan::StrId(s)) == "textarea")
            })
        };
        for event in node.handlers.iter().map(|i| p.handler(i).event) {
            match event {
                Press | Input | Change | Scroll => {}
                Focus | Blur if field => {}
                Submit if field && !multiline() => {}
                _ => return Err(format!("unsupported Linux collection event {event:?}")),
            }
        }
    }
    for binding in p.bindings.iter() {
        if binding.kind == BindingKind::Prop
            && matches!(
                PropId::from_wire(binding.id),
                Some(PropId::Command | PropId::Href)
            )
        {
            return Err("Use press actions for Linux collections. Remove command and href.".into());
        }
    }
    Ok(())
}

/// Earlier collection presenters ignored the second handler on a two-handler field.
pub fn field_actions(plan: &Plan) -> bool {
    use exact_plan::EventKind::*;
    plan.nodes.iter().any(|n| {
        let handles = |event| n.handlers.iter().any(|i| plan.handler(i).event == event);
        handles(Focus) || handles(Blur) || handles(Submit) || (handles(Input) && handles(Change))
    })
}

pub fn describe(root: &Path, bytes: Vec<u8>, dev: bool) -> Result<(App, Plan), String> {
    let p = plan(&bytes)?.into_plan();
    let app = super::describe_inner(root, &p, dev, Some(Payload::Device(bytes)))?;
    Ok((app, p))
}

pub fn decode(bytes: &[u8]) -> Result<(App, CollectionPlan), String> {
    let (mut header, payload) = unpack(bytes)?;
    let envelope = plan(payload)?;
    header.app.payload = Some(Payload::Device(payload.to_vec()));
    Ok((
        // plan() checked every collection source and excluded other data providers.
        validate_header::<false, false>(header, envelope.plan())?,
        envelope,
    ))
}
