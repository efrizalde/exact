//! A field owns its value while mounted. Check every branch before launch.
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
    regions: if cfg!(feature = "apps") {
        exact_core_link::dynamic(StyleColumn::Neutral).regions
    } else {
        None
    },
    routes: if cfg!(feature = "apps") {
        Some(exact_core_plan::ROUTES)
    } else {
        None
    },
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

pub enum AppPlan {
    Display(exact_windows::Program),
    Form(Box<FormPlan>),
}

impl AppPlan {
    pub fn decode(bytes: &[u8], url: &str) -> Result<Self, String> {
        let plan = decode_plan(bytes)?;
        // Inspect inactive branches too. A rejected form cannot fall
        // through to a display with no editor.
        // Fork slice: EXACT_WINDOWS_DEGRADE=1 routes text-input plans to
        // the display host (inputs inert) instead of form admission,
        // whose region/service limits reject large app plans.
        if std::env::var_os("EXACT_WINDOWS_DEGRADE").is_none()
            && plan
                .nodes
                .iter()
                .any(|node| node.node_type == NodeType::TextInput as u8)
        {
            FormPlan::admit(plan, Entry::App(url)).map(|form| Self::Form(Box::new(form)))
        } else {
            exact_windows::Program::admit(plan, url).map(Self::Display)
        }
    }
}

fn decode_plan(bytes: &[u8]) -> Result<Plan, String> {
    Plan::decode_admitted::<{ LINKS.admitted_tables_mask() }>(bytes)
        .map_err(|e| format!("rebuild with contract build --target windows: {e:?}"))
}

enum Entry<'a> {
    Profile,
    Fixed,
    App(&'a str),
}

pub struct FormPlan {
    pub(super) url: Option<String>,
    pub(super) plan: Plan,
    pub(super) fields: usize,
    pub(super) buttons: usize,
    pub(super) computed_inputs: Vec<String>,
}

impl FormPlan {
    pub fn profile() -> Result<Self, String> {
        Self::admit(
            decode_plan(include_bytes!(concat!(env!("OUT_DIR"), "/profile.plan")))?,
            Entry::Profile,
        )
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        Self::admit(decode_plan(bytes)?, Entry::Fixed)
    }

    pub fn routed(&self) -> bool {
        self.url.is_some()
    }

    fn admit(plan: Plan, entry: Entry<'_>) -> Result<Self, String> {
        if !plan.component_uses.is_empty() || !plan.surfaces.is_empty() {
            return Err("use a form without embedded components".into());
        }
        if !plan.regions.is_empty() {
            if !cfg!(feature = "apps") || !matches!(entry, Entry::App(_)) {
                return Err("use a fixed form or enable apps for conditional regions".into());
            }
            if plan
                .regions
                .iter()
                .any(|r| r.kind != exact_plan::RegionKind::When)
            {
                return Err("form regions support only if and else".into());
            }
        }
        let embedded = matches!(entry, Entry::Profile);
        let url = match entry {
            Entry::App(url) if cfg!(feature = "apps") && plan.router.is_some() => Some(url.into()),
            _ if plan.router.is_some() || !plan.routes.is_empty() => {
                return Err("open a routed form with the apps feature".into());
            }
            Entry::App(url) if url != "/" => {
                return Err("a Windows form without routes opens only at /".into())
            }
            _ => None,
        };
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
        let mut fields = 0;
        let mut buttons = 0;
        let mut captions = BTreeSet::new();
        let mut computed_inputs = Vec::new();
        for node in plan.nodes.iter() {
            if node.node_type == NodeType::TextInput as u8 {
                fields += 1;
            }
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
            } else if let Some(slot) =
                field_slot(&plan, node, embedded, &mut actions, &mut computed_inputs)?
            {
                if !slots.insert(slot) {
                    return Err("use a distinct state slot for each field".into());
                }
            }
        }
        if fields == 0 {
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
            url,
            plan,
            fields,
            buttons,
            computed_inputs,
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

pub(super) fn check_input(text: &str) -> Result<(), String> {
    if text.contains(['\r', '\n']) {
        return Err("remove line breaks from the initial value of a single-line input".into());
    }
    Ok(())
}

fn constant_spellcheck(plan: &Plan, code: &[u8]) -> bool {
    if let Some(i) = direct(code, Opcode::Str) {
        return matches!(plan.str(exact_plan::StrId(i)), "true" | "false");
    }
    // Contract lowers a boolean spellcheck to flag ? "true" : "false".
    let id = |word| {
        plan.strings
            .iter()
            .position(|s| s == word)
            .map(|i| exact_plan::StrId(i as u32))
    };
    let (Some(yes), Some(no)) = (id("true"), id("false")) else {
        return false;
    };
    [true, false].into_iter().any(|flag| {
        let mut literal = Asm::new();
        let otherwise = literal.label();
        let end = literal.label();
        literal
            .bool(flag)
            .jump_if_false(otherwise)
            .str(yes)
            .jump(end)
            .place(otherwise)
            .str(no)
            .place(end);
        code == literal.finish()
    })
}

fn field_slot(
    plan: &Plan,
    node: NodesRow,
    embedded: bool,
    actions: &mut BTreeSet<exact_plan::ActionsId>,
    computed_inputs: &mut Vec<String>,
) -> Result<Option<SlotsId>, String> {
    let field = match NodeType::from_wire(node.node_type) {
        Some(NodeType::View | NodeType::Text) if node.handlers.is_empty() => false,
        Some(NodeType::ScrollView) if node.parent.is_none() && node.handlers.is_empty() => false,
        Some(NodeType::TextInput) => true,
        _ => return Err("use only views, text labels, text fields and plain buttons".into()),
    };
    let mut value = None;
    let mut read_only = None;
    let mut multiline = false;
    let mut markdown = false;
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
                value = Some(code);
            }
            Some(Editable) if field && read_only.is_none() => {
                // Contract lowers readonly to the negation of the authored boolean.
                read_only = [true, false].into_iter().find(|&flag| {
                    let mut literal = Asm::new();
                    literal.bool(flag).simple(Opcode::Not);
                    code == literal.finish()
                });
                if read_only.is_none() {
                    return Err("use a constant readonly flag".into());
                }
            }
            Some(Placeholder) if field => {
                direct(code, Opcode::Str).ok_or("use a constant placeholder")?;
            }
            Some(Markup) if cfg!(feature = "markdown") && field && !markdown => {
                let id = direct(code, Opcode::Str).ok_or("use a constant markup mode")?;
                if plan.str(exact_plan::StrId(id)) != "markdown" {
                    return Err("use markdown for source highlighting".into());
                }
                markdown = true;
            }
            Some(Spellcheck) if field => {
                if !constant_spellcheck(plan, code) {
                    return Err("use a constant spellcheck flag".into());
                }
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
            Some(SemanticTag) if field => {
                let id = direct(code, Opcode::Str).ok_or("use a constant field tag")?;
                multiline = plan.str(exact_plan::StrId(id)) == "textarea";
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
    let value = value.ok_or("give each field a value")?;
    let read_only = read_only.unwrap_or(false);
    if markdown && (!multiline || read_only) {
        return Err("use markdown on an editable textarea".into());
    }
    if read_only {
        if !node.handlers.is_empty() {
            return Err("omit input and submit actions on a read-only field".into());
        }
        if let Some(id) = direct(value, Opcode::Str) {
            if !multiline {
                check_input(plan.str(exact_plan::StrId(id)))?;
            }
            return Ok(None);
        }
    }
    let slot = SlotsId(
        direct(value, Opcode::LoadSlot).ok_or("bind the field value directly to a state slot")?,
    );
    let state = plan.slot(slot);
    if plan.type_(state.ty).kind != TypeKind::String {
        return Err("bind the field to a string".into());
    }
    if !multiline {
        if let Some(id) = direct(plan.code(state.init), Opcode::Str) {
            check_input(plan.str(exact_plan::StrId(id)))?;
        } else {
            computed_inputs.push(plan.str(state.name).to_owned());
        }
    }
    if read_only {
        return Ok(Some(slot));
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
