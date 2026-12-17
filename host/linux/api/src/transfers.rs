//! Select and validate the local transfer presenter from the decoded plan.
use super::*;
use exact_plan::EventKind::*;

pub(super) fn requested(p: &Plan) -> bool {
    p.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Prop && PropId::from_wire(b.id).is_some_and(property))
        || p.handlers.iter().any(|h| {
            matches!(
                h.event,
                Dragstart | Dragend | Dragenter | Dragover | Dragleave | Drop
            )
        })
}

pub(super) fn property(prop: PropId) -> bool {
    use PropId::*;
    matches!(
        prop,
        Draggable
            | TransferText
            | TransferHtml
            | TransferPictures
            | TransferFiles
            | TransferNames
            | TransferType
            | TransferData
            | DropAccept
            | DropReject
    )
}

fn local_type(name: &str) -> bool {
    name.strip_prefix("x-exact/").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b))
    })
}

pub(super) fn validate(p: &Plan) -> Result<(), String> {
    use PropId::*;
    let mut offer = false;
    for node in p.nodes.iter() {
        let kind = NodeType::from_wire(node.node_type);
        let prop = |key: PropId| {
            node.bindings
                .iter()
                .map(|i| p.binding(i))
                .find(|b| b.kind == BindingKind::Prop && b.id == key as u16)
        };
        let handles = |event| node.handlers.iter().any(|i| p.handler(i).event == event);
        for key in [TransferType, DropAccept] {
            if let Some(b) = prop(key) {
                if !exact_core_plan::literal_value(p, &b)
                    .is_some_and(|v| v.as_str().is_some_and(local_type))
                {
                    return Err("Linux transfers require a literal x-exact/ type".into());
                }
            }
        }
        let draggable = prop(Draggable).is_some();
        let text = prop(TransferText);
        let html = prop(TransferHtml);
        let pictures = prop(TransferPictures).is_some();
        let files = prop(TransferFiles).is_some();
        let names = prop(TransferNames).is_some();
        let typed = prop(TransferType).is_some();
        let data = prop(TransferData).is_some();
        let card = text.is_some() || html.is_some() || pictures || typed || data;
        if draggable || card || files || names || handles(Dragstart) || handles(Dragend) {
            if kind != Some(NodeType::Pressable) || prop(Href).is_none() || !draggable {
                return Err("Linux drag sources need a draggable link".into());
            }
            if files || names {
                if card || !(files && names) {
                    return Err("Linux photo collections require only files and names".into());
                }
            } else {
                if text.is_none() || (pictures && html.is_none()) || typed != data {
                    return Err("Linux cards require text, HTML for pictures and paired local type and data".into());
                }
                for b in [text, html].into_iter().flatten() {
                    if exact_core_plan::literal_value(p, &b)
                        .is_some_and(|v| v.as_str().is_none_or(|s| s.contains('\0')))
                    {
                        return Err("Linux drag text and HTML must be strings without NUL".into());
                    }
                }
            }
            offer = true;
        }
        let accepts = prop(DropAccept).is_some();
        if accepts != handles(Drop) || (!accepts && prop(DropReject).is_some()) {
            return Err("Linux drop targets need dropAccept and a drop handler".into());
        }
        if (accepts || handles(Dragenter) || handles(Dragover) || handles(Dragleave))
            && !matches!(
                kind,
                Some(NodeType::View | NodeType::Pressable | NodeType::ScrollView | NodeType::List)
            )
        {
            return Err("Linux drop listeners need a container, link, scroll view or list".into());
        }
    }
    if !offer {
        return Err("Linux local drop targets need a drag source in the same app".into());
    }
    Ok(())
}
