//! Compile a Contract payload against the selected game's inbound wire declaration.
use super::Plan;
use crate::resource::quote;
use exact_plan::{TypeKind, TypesId};
use serde_json::Value;

pub(crate) fn send(plan: &Plan, args: &[String]) -> Result<String, String> {
    let [surface, topic, value, ty, rest @ ..] = args else {
        return Err("sendGameMessage needs a surface, topic and typed payload".into());
    };
    let literal = |text: &str| {
        serde_json::from_str::<String>(text)
            .map_err(|_| "sendGameMessage needs literal surface and topic names".to_string())
    };
    let name = literal(surface)?;
    let topic_name = literal(topic)?;
    let bundle = plan
        .facts
        .worlds
        .bundles
        .get(&name)
        .ok_or_else(|| format!("sendGameMessage needs an app-local game bundle for {name}"))?;
    let wire = bundle.messages.get(&topic_name)
        .ok_or_else(|| format!("{name} has no declared inbound topic {topic_name}; rebuild the game's bridge.json with its input declarations"))?;
    let ty = TypesId(ty.parse().map_err(|_| "invalid game message type")?);
    let payload = project(plan, ty, wire, "v", 0)
        .map_err(|why| format!("game message {name}.{topic_name}: {why}"))?;
    let request = match rest {
        [] => String::new(),
        [id] if plan.facts.worlds.input_outcomes.contains(&name) => format!(",{id},true"),
        [id] => format!(",{id}"),
        _ => return Err("sendGameMessage accepts at most one request ID".into()),
    };
    Ok(format!(
        "browserCommands.push([gameSend,{surface},[{topic},(v=>{payload})({value}){request}]]);"
    ))
}

fn project(
    plan: &Plan,
    ty: TypesId,
    wire: &Value,
    v: &str,
    depth: usize,
) -> Result<String, String> {
    if depth > 64 {
        return Err("payload nests deeper than 64".into());
    }
    let row = plan
        .types
        .get(ty.0 as usize)
        .ok_or("unknown Contract payload type")?;
    let mismatch = || format!("Contract {:?} does not match game shape {wire}", row.kind);
    let next = |ty, shape, value| project(plan, ty, shape, value, depth + 1);
    match row.kind {
        TypeKind::String if wire == "Str" || wire.get("str").is_some_and(Value::is_u64) => {
            Ok(v.into())
        }
        TypeKind::Bool if wire == "Bool" => Ok(v.into()),
        TypeKind::Number => match wire.as_str() {
            Some("U8" | "I8" | "U16" | "I16" | "U32" | "I32" | "F32" | "F64") => Ok(v.into()),
            Some("U64" | "I64") => Ok(format!("(Number.isSafeInteger({v})?BigInt({v}):{v})")),
            _ => Err(mismatch()),
        },
        TypeKind::Option => {
            let elem = row.elem.ok_or("option element")?;
            if plan.type_(elem).kind == TypeKind::Option {
                return Err("nested options need a tagged representation".into());
            }
            let inner = next(elem, wire.get("option").ok_or_else(mismatch)?, "o")?;
            Ok(format!("(o=>o==null?null:{inner})({v})"))
        }
        TypeKind::List => {
            let shape = wire
                .get("seq")
                .or_else(|| wire.get("array")?.get(1))
                .ok_or_else(mismatch)?;
            let inner = next(row.elem.ok_or("list element")?, shape, "item")?;
            Ok(if inner == "item" {
                v.into()
            } else {
                format!("{v}.map(item=>{inner})")
            })
        }
        TypeKind::Record => {
            let fields = wire
                .get("record")
                .and_then(Value::as_array)
                .ok_or_else(mismatch)?;
            if fields.len() != row.fields.len as usize {
                return Err("the game and Contract payloads declare different fields".into());
            }
            let mut result = Vec::with_capacity(fields.len());
            for (index, id) in row.fields.iter().enumerate() {
                let field = plan.field(id);
                let name = plan.str(field.name);
                let shape = fields
                    .iter()
                    .find(|f| f.get(0).and_then(Value::as_str) == Some(name))
                    .and_then(|f| f.get(1))
                    .ok_or_else(|| format!("game payload has no field {name}"))?;
                let projected = project(plan, field.ty, shape, &format!("r[{index}]"), depth + 1)
                    .map_err(|why| format!("{name}: {why}"))?;
                result.push(format!("[{}]:{projected}", quote(name)));
            }
            Ok(format!("(r=>({{{}}}))({v})", result.join(",")))
        }
        _ => Err(mismatch()),
    }
}
