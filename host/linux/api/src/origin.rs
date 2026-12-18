//! An installation-scoped origin travels as one validated envelope (LLP 1231.000 D10).
use super::*;
use exact_plan::collection::{Admission, CollectionPlan, ORIGIN};

pub fn plan(bytes: &[u8]) -> Result<CollectionPlan, String> {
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
        let prop = |id: PropId| {
            node.bindings
                .iter()
                .map(|id| p.binding(id))
                .find(|b| b.kind == BindingKind::Prop && b.id == id as u16)
        };
        let tag = |name: &str| {
            prop(PropId::SemanticTag)
                .and_then(|b| exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str))
                .is_some_and(|s| p.str(exact_plan::StrId(s)) == name)
        };
        if field && prop(PropId::Markup).is_some() {
            if !tag("textarea") {
                return Err("Collection markup needs a multiline text field.".into());
            }
            if !cfg!(feature = "commands") {
                return Err("Use a collection command presenter for Markdown editing.".into());
            }
        }
        if !cfg!(feature = "commands") && prop(PropId::Command).is_some() {
            return Err("Use a collection command presenter for dialog commands.".into());
        }
        if let Some(href) = prop(PropId::Href) {
            if !cfg!(feature = "commands") {
                return Err("Use a collection command presenter for links.".into());
            }
            if NodeType::from_wire(node.node_type) != Some(NodeType::Pressable)
                || prop(PropId::Command).is_some()
            {
                return Err("Use a link without a dialog command in a Linux collection.".into());
            }
            if let Some(id) = exact_core_plan::direct(p.code(href.expr), exact_plan::Opcode::Str) {
                let value = p.str(exact_plan::StrId(id));
                if !local_path(value) && !web_address(value) {
                    return Err(
                        "Use a local path or an HTTPS address without credentials for a collection link.".into(),
                    );
                }
            }
        }
        for event in node.handlers.iter().map(|i| p.handler(i).event) {
            match event {
                Press | Input | Change | Scroll | Focusin | Focusout => {}
                Hover if cfg!(feature = "commands") => {}
                Cancel | Close if cfg!(feature = "commands") && tag("dialog") => {}
                Focus | Blur if field => {}
                Submit if field && !tag("textarea") => {}
                _ => return Err(format!("unsupported Linux collection event {event:?}")),
            }
        }
    }
    Ok(())
}

pub fn local_path(path: &str) -> bool {
    path.len() <= 8192
        && path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains(['#', '\\'])
        && !path.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn web_address(value: &str) -> bool {
    value.len() <= 8192 && value.is_ascii() && !value.contains([' ', '\\']) && web_link(value)
}

/// A computed value can select a packaged address but cannot add private data to it.
#[cfg(feature = "commands")]
pub fn web_links(plan: &Plan) -> impl Iterator<Item = &str> {
    plan.bindings
        .iter()
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::Href as u16)
        .filter_map(|b| exact_core_plan::direct(plan.code(b.expr), exact_plan::Opcode::Str))
        .map(|id| plan.str(exact_plan::StrId(id)))
        .filter(|url| web_address(url))
}

pub(super) fn commands(plan: &Plan) -> bool {
    use exact_plan::EventKind::{Cancel, Close, Hover};
    super::interactions(plan, false).collection_commands
        || plan.nodes.iter().any(|n| {
            n.handlers
                .iter()
                .any(|h| matches!(plan.handler(h).event, Cancel | Close | Hover))
        })
        || plan.bindings.iter().any(|b| {
            b.kind == BindingKind::Prop
                && (b.id == PropId::Command as u16 || b.id == PropId::Href as u16)
        })
}

/// Earlier collection presenters ignored the second handler on a two-handler field.
pub fn field_actions(plan: &Plan) -> bool {
    use exact_plan::EventKind::*;
    field_groups(plan)
        || plan.nodes.iter().any(|n| {
            let handles = |event| n.handlers.iter().any(|i| plan.handler(i).event == event);
            handles(Focus)
                || handles(Blur)
                || handles(Submit)
                || (handles(Input) && handles(Change))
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
