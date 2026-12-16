//! The editor owns each live value until support for authored replacements
//! and conditional field lifetimes is available.
use exact_core_plan::{
    direct,
    vocab::{NodeType, PropId, StyleId},
    Links, StyleColumn,
};
use exact_plan::{asm::Asm, BindingKind, EventKind, NodesRow, Opcode, Plan, SlotsId, TypeKind};
use std::collections::BTreeSet;

pub(super) const LINKS: Links = Links {
    data: None,
    fetches: None,
    regions: None,
    routes: None,
    ..exact_core_link::dynamic(StyleColumn::Neutral)
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    Text,
    Digits,
    Decimal,
    Email,
    Tel,
    Url,
    Search,
}

impl Keyboard {
    pub(super) fn parse(mode: &str) -> Result<Self, String> {
        match mode.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "numeric" | "number" => Ok(Self::Digits),
            "decimal" => Ok(Self::Decimal),
            "email" => Ok(Self::Email),
            "tel" => Ok(Self::Tel),
            "url" => Ok(Self::Url),
            "search" => Ok(Self::Search),
            _ => Err("use text, numeric, decimal, email, tel, url or search for inputmode".into()),
        }
    }
}

pub struct FormPlan {
    pub(super) plan: Plan,
    pub(super) fields: usize,
    pub(super) buttons: usize,
}

impl FormPlan {
    pub fn profile() -> Result<Self, String> {
        Self::admit(
            include_bytes!(concat!(env!("OUT_DIR"), "/profile.plan")),
            true,
        )
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::admit(bytes, false)
    }

    fn admit(bytes: &[u8], embedded: bool) -> Result<Self, String> {
        let plan = Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
            .map_err(|e| format!("rebuild the form with contract build --target windows: {e:?}"))?;
        if !plan.regions.is_empty()
            || !plan.routes.is_empty()
            || !plan.component_uses.is_empty()
            || !plan.surfaces.is_empty()
            || plan.router.is_some()
        {
            return Err("use a fixed form without regions, routes or embedded components".into());
        }
        if !plan.sources.is_empty()
            || !plan.resources.is_empty()
            || !plan.fetches.is_empty()
            || !plan.modules.is_empty()
            || !plan.timers.is_empty()
            || !plan.sequences.is_empty()
            || plan.slots.iter().any(|s| s.persist)
            || exact_core_plan::any_command(&plan, |_, _| true)
        {
            return Err("use local state without services, commands, timers or persistence".into());
        }
        let mut slots = BTreeSet::new();
        let mut actions = BTreeSet::new();
        let mut buttons = 0;
        let mut captions = BTreeSet::new();
        for node in plan.nodes.iter() {
            if let Some(parent) = node
                .parent
                .filter(|&p| plan.node(p).node_type == NodeType::Control as u8)
            {
                if !captions.insert(parent) || !plain_caption(&plan, node) {
                    return Err("give each button one constant text caption".into());
                }
            } else if node.node_type == NodeType::Control as u8 && !embedded {
                actions.insert(button_action(&plan, node)?);
                buttons += 1;
            } else if let Some(slot) = field_slot(&plan, node, embedded, &mut actions)? {
                if !slots.insert(slot) {
                    return Err("use a distinct state slot for each field".into());
                }
            }
        }
        if slots.is_empty() {
            return Err("include an input or textarea in the form".into());
        }
        if captions.len() != buttons {
            return Err("give each button one constant text caption".into());
        }
        // An earlier action can write the slot of a later field.
        for id in actions {
            let action = plan.action(id);
            for op in exact_plan::bytecode::instructions(plan.code(action.body)) {
                let op = op.map_err(|_| "invalid form action")?;
                if op.op == Opcode::StoreSlot && slots.contains(&SlotsId(op.args[0] as u32)) {
                    return Err("submit and press cannot change the value of a live field".into());
                }
            }
        }
        LINKS.admit_selected::<false>(&plan)?.require_supported()?;
        Ok(Self {
            plan,
            fields: slots.len(),
            buttons,
        })
    }
}

fn plain_caption(plan: &Plan, node: NodesRow) -> bool {
    if node.node_type != NodeType::Text as u8 || !node.handlers.is_empty() || node.bindings.len != 1
    {
        return false;
    }
    let b = plan.binding(node.bindings.iter().next().unwrap());
    b.kind == BindingKind::Prop
        && b.id == PropId::Text as u16
        && direct(plan.code(b.expr), Opcode::Str)
            .map(|i| plan.str(exact_plan::StrId(i)))
            .is_some_and(|s| !s.trim().is_empty() && !s.contains(['\0', '\n', '\r']))
}

fn button_action(plan: &Plan, node: NodesRow) -> Result<exact_plan::ActionsId, String> {
    let mut button = false;
    for id in node.bindings.iter() {
        let b = plan.binding(id);
        let code = plan.code(b.expr);
        let literal = direct(code, Opcode::Str).map(|i| plan.str(exact_plan::StrId(i)));
        if b.kind == BindingKind::Style {
            let is = |style: StyleId| b.id == style as u16;
            if (is(StyleId::Appearance) && literal == Some("auto"))
                || (is(StyleId::Display) && literal == Some("flex"))
                || (is(StyleId::BoxSizing) && literal == Some("border-box"))
                || ((is(StyleId::Width) || is(StyleId::Height))
                    && exact_plan::is_literal(plan, code))
            {
                continue;
            }
            return Err("use a native button with constant dimensions and default styling".into());
        }
        match PropId::from_wire(b.id) {
            Some(PropId::Type) if literal == Some("button") => button = true,
            Some(PropId::AccessibilityRole) if literal == Some("button") => (),
            Some(PropId::Id | PropId::TestId) if literal.is_some() => (),
            _ => return Err("use a plain button with its caption as the accessible name".into()),
        }
    }
    if !button || node.handlers.len != 1 {
        return Err("use a button with one press action".into());
    }
    let handler = plan.handler(node.handlers.iter().next().unwrap());
    if handler.event != EventKind::Press
        || !handler.args.is_empty()
        || plan.action(handler.action).params.len != 0
    {
        return Err("use a button press action without arguments".into());
    }
    Ok(handler.action)
}

fn field_slot(
    plan: &Plan,
    node: NodesRow,
    embedded: bool,
    actions: &mut BTreeSet<exact_plan::ActionsId>,
) -> Result<Option<SlotsId>, String> {
    let field = match NodeType::from_wire(node.node_type) {
        Some(NodeType::View | NodeType::Text) if node.handlers.is_empty() => false,
        Some(NodeType::TextInput) => true,
        _ => return Err("use only views, text labels, editable fields and plain buttons".into()),
    };
    let mut value = None;
    for id in node.bindings.iter() {
        let b = plan.binding(id);
        let code = plan.code(b.expr);
        if b.kind == BindingKind::Style {
            if !exact_plan::is_literal(plan, code) {
                return Err("keep the form layout independent of live edits".into());
            }
            continue;
        }
        use PropId::*;
        match PropId::from_wire(b.id) {
            Some(Text) if !field => (),
            Some(Value) if field && value.is_none() => {
                value = Some(SlotsId(
                    direct(code, Opcode::LoadSlot)
                        .ok_or("bind the field value directly to a state slot")?,
                ));
            }
            Some(Placeholder) if field => {
                direct(code, Opcode::Str).ok_or("use a constant placeholder")?;
            }
            Some(InputMode) if field => {
                let id = direct(code, Opcode::Str).ok_or("use a constant inputmode")?;
                Keyboard::parse(plan.str(exact_plan::StrId(id)))?;
            }
            Some(Type) if field => {
                match direct(code, Opcode::Str).map(|i| plan.str(exact_plan::StrId(i))) {
                    Some("text") => (),
                    Some("password") if embedded => (),
                    _ => return Err("use plain text fields in a supplied plan".into()),
                }
            }
            Some(AccessibilityLabel | TestId | Id | SemanticTag | Maxlength)
                if exact_plan::is_literal(plan, code) => {}
            Some(prop) => {
                return Err(format!(
                    "remove unsupported or dynamic form property {prop:?}"
                ))
            }
            None => return Err("unknown form property".into()),
        }
    }

    if !field {
        return Ok(None);
    }
    let slot = value.ok_or("bind each field to a state slot")?;
    if plan.type_(plan.slot(slot).ty).kind != TypeKind::String {
        return Err("bind the field to a string".into());
    }
    let mut assign = Asm::new();
    assign.load_param(0).store_slot(slot);
    let assign = assign.finish();
    let mut input = false;
    let mut submit = false;
    for id in node.handlers.iter() {
        let handler = plan.handler(id);
        let action = plan.action(handler.action);
        if handler.event == EventKind::Submit {
            if submit || embedded || !handler.args.is_empty() || action.params.len != 0 {
                return Err("use one submit action without arguments on an ordinary input".into());
            }
            actions.insert(handler.action);
            submit = true;
        } else if !input
            && handler.event == EventKind::Input
            && handler.args.is_empty()
            && action.params.len == 1
            && plan.code(action.body) == assign
        {
            input = true;
        } else {
            return Err(
                "use one input action that assigns its argument to the field's own state".into(),
            );
        }
    }
    if !input {
        return Err("supply an input action for each field".into());
    }
    Ok(Some(slot))
}
