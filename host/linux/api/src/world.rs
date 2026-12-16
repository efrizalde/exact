//! A Linux world is a toolchain choice. A HUD can read its record and send
//! the commands in its versioned description (LLP 1231.000 D14).
use super::*;
use exact_plan::{bytecode, Opcode, TypeKind, TypesId};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum World {
    #[serde(rename = "chronobounce")]
    ChronoBounce,
    #[serde(rename = "exact-game-vector-swarm")]
    VectorSwarm,
    #[serde(rename = "exact-game-plant-life")]
    PlantLife,
}

impl World {
    pub fn files(self) -> &'static [&'static str] {
        match self {
            Self::PlantLife => &["world.so", "world.vulkan", "world.assets"],
            _ => &["world.so", "world.vulkan"],
        }
    }

    pub fn runner(self) -> &'static str {
        match self {
            Self::ChronoBounce => "exact-linux-chronobounce",
            Self::VectorSwarm => "exact-linux-vector-swarm",
            Self::PlantLife => "exact-linux-plant-life",
        }
    }

    fn data(self) -> &'static [u8] {
        match self {
            Self::ChronoBounce => include_bytes!("../chronobounce.json"),
            Self::VectorSwarm => include_bytes!("../vector-swarm.json"),
            Self::PlantLife => include_bytes!("../plant-life.json"),
        }
    }

    pub fn descriptor(self) -> Descriptor {
        serde_json::from_slice(self.data()).expect("compiled Linux world descriptor")
    }

    pub(super) fn protocol(self) -> String {
        format!("world-{:x}", Sha256::digest(self.data()))
    }
}

pub(super) fn binding(manifest: &Value) -> Result<Option<World>, String> {
    let Some(worlds) = manifest.get("worlds") else {
        return Ok(None);
    };
    if !worlds
        .as_object()
        .is_some_and(|m| m.len() == 1 && m.contains_key("world"))
    {
        return Err("declare exactly one Linux game surface named world".into());
    }
    serde_json::from_value(worlds["world"].clone())
        .map(Some)
        .map_err(|_| "the installed Linux toolchain does not provide this world".into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub world: String,
    pub abi: u32,
    pub save: u32,
    commands: Vec<String>,
    numbers: BTreeMap<String, u32>,
    record: Value,
}

fn literal(p: &Plan, expr: exact_plan::Code) -> Option<&str> {
    let s = exact_core_plan::direct(p.code(expr), Opcode::Str)?;
    Some(p.str(exact_plan::StrId(s)))
}

// Descend only through fields named by the bounded provider schema.
fn compatible(p: &Plan, id: TypesId, expected: &Value) -> bool {
    let ty = p.type_(id);
    match (ty.kind, expected) {
        (TypeKind::String, Value::String(s)) => s == "string",
        (TypeKind::Bool, Value::String(s)) => s == "bool",
        (TypeKind::Number, Value::String(s)) => s == "number",
        (TypeKind::List, Value::Array(items)) => {
            items.len() == 1 && ty.elem.is_some_and(|e| compatible(p, e, &items[0]))
        }
        (TypeKind::Record, Value::Object(fields)) => {
            ty.fields.len as usize == fields.len()
                && ty.fields.iter().all(|f| {
                    let f = p.field(f);
                    fields
                        .get(p.str(f.name))
                        .is_some_and(|expected| compatible(p, f.ty, expected))
                })
        }
        _ => false,
    }
}

impl Descriptor {
    pub fn accepts(&self, text: &str) -> bool {
        self.commands.iter().any(|line| line == text)
            || text.split_once(' ').is_some_and(|(verb, n)| {
                self.numbers.get(verb).is_some_and(|max| {
                    n.bytes().all(|v| v.is_ascii_digit())
                        && n.parse::<u32>().is_ok_and(|v| v <= *max)
                })
            })
    }

    pub(super) fn admit(&self, p: &Plan) -> Result<(), String> {
        if self.abi != 1
            || !p.mutations.is_empty()
            || !p.timers.is_empty()
            || !p.sequences.is_empty()
            || !p.component_use_actions.is_empty()
        {
            return Err("the Linux game provider supports direct HUD actions".into());
        }
        let [surface] = &*p.surfaces else {
            return Err("a Linux game needs one surface".into());
        };
        if p.str(surface.name) != "world" || surface.args.len != 0 {
            return Err("use world() without arguments".into());
        }
        let mut canvases = p
            .nodes
            .iter()
            .filter(|n| n.node_type == NodeType::Canvas as u8);
        let canvas = canvases.next().ok_or("missing game canvas")?;
        if canvases.next().is_some()
            || canvas.surface.is_none()
            || canvas.arm.is_some()
            || p.nodes.iter().filter(|n| n.surface.is_some()).count() != 1
        {
            return Err("use one unconditional world canvas".into());
        }
        let mut ancestor = Some(canvas);
        while let Some(node) = ancestor {
            for side in [StyleId::Width, StyleId::Height] {
                if !node.bindings.iter().map(|b| p.binding(b)).any(|b| {
                    b.kind == BindingKind::Style
                        && b.id == side as u16
                        && literal(p, b.expr) == Some("100%")
                }) {
                    return Err("the game canvas and its parents must fill the window".into());
                }
            }
            ancestor = node.parent.map(|id| p.node(id));
        }
        let [record] = &*p.resources else {
            return Err("read the world with one exactSurface resource".into());
        };
        if p.str(record.source) != "exactSurface"
            || record.args.len != 1
            || record
                .args
                .iter()
                .any(|id| literal(p, p.arg(id).expr) != Some("world"))
            || !compatible(p, record.ty, &self.record)
        {
            return Err(format!("the HUD record does not match {}", self.world));
        }
        for (index, action) in p.actions.iter().enumerate() {
            self.action(p, index, action)?;
        }
        Ok(())
    }

    fn action(
        &self,
        p: &Plan,
        index: usize,
        action: &exact_plan::ActionsRow,
    ) -> Result<(), String> {
        let code = bytecode::instructions(p.code(action.body))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "invalid HUD action")?;
        if !code.iter().any(|i| i.op == Opcode::Command) {
            return Ok(());
        }
        let fail = || {
            format!(
                "{} requires a declared postMessage command for world",
                p.str(action.name)
            )
        };
        let string = |i: &bytecode::Instruction| {
            (i.op == Opcode::Str).then(|| p.str(exact_plan::StrId(i.args[0] as u32)))
        };
        let [payload @ .., target, send, end] = code.as_slice() else {
            return Err(fail());
        };
        if end.op != Opcode::Return
            || send.op != Opcode::Command
            || p.str(exact_plan::StrId(send.args[0] as u32)) != "postMessage"
            || send.args[1] != 2
            || string(target) != Some("world")
        {
            return Err(fail());
        }
        let param = |i: &bytecode::Instruction| i.op == Opcode::LoadParam && i.args[0] == 0;
        let kind = match payload {
            [one] if string(one).is_some_and(|s| self.accepts(s)) => return Ok(()),
            [one] if param(one) => TypeKind::String,
            [prefix, value, call, concat]
                if param(value)
                    && call.op == Opcode::Call
                    && call.args[0] == exact_plan::Stdlib::ToString as u64
                    && concat.op == Opcode::Concat
                    && string(prefix)
                        .and_then(|s| s.strip_suffix(' '))
                        .is_some_and(|verb| self.numbers.contains_key(verb)) =>
            {
                TypeKind::Number
            }
            _ => return Err(fail()),
        };
        if action.params.len != 1
            || action
                .params
                .iter()
                .any(|id| p.type_(p.param(id).ty).kind != kind)
        {
            return Err(fail());
        }
        for handler in p.handlers.iter().filter(|h| h.action.0 as usize == index) {
            if handler.args.len != 1 || handler.event != exact_plan::EventKind::Press {
                return Err(fail());
            }
            if kind == TypeKind::String {
                for id in handler.args.iter() {
                    if !literal(p, p.arg(id).expr).is_some_and(|s| self.accepts(s)) {
                        return Err(fail());
                    }
                }
            }
        }
        Ok(())
    }
}
