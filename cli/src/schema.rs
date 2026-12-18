//! Each operation's JSON schemas, composed from its row, the envelope's
//! schema (`tables/envelope.schema.json`) and the record's (`exact-diag`).

use serde_json::{json, Map, Value};

use crate::spec::{ArgKind, OpSpec};
use crate::table::GLOBAL_FLAGS;

const ENVELOPE: &str = include_str!("../tables/envelope.schema.json");
const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

fn parse(text: &str, what: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{what} is not JSON: {e}"))
}

/// The schema of the request: the host, target, flags and arguments as they appear in
/// the receipt's `input`.
pub fn input(op: &OpSpec) -> Value {
    let engine = "None: the session's engine.";
    let host = match (op.hosts.is_empty(), op.engine, op.without_host) {
        (true, false, _) => json!({ "type": "null", "description": "It takes no host." }),
        (true, true, _) => json!({ "type": "null", "description": engine }),
        (false, false, None) => json!({ "enum": op.hosts }),
        (false, _, action) => {
            let hosts = op.hosts.iter().map(|h| json!(h)).chain([Value::Null]);
            let description = match action {
                Some(action) => format!("When the host is null, the command {action}."),
                None => engine.to_owned(),
            };
            json!({ "enum": hosts.collect::<Vec<_>>(), "description": description })
        }
    };
    let target = match &op.target {
        None => json!({ "type": "null", "description": "It takes no target." }),
        Some(t) if t.required => json!({ "type": "string", "description": t.help }),
        Some(t) => json!({ "type": ["string", "null"], "description": t.help }),
    };
    let mut flags = Map::new();
    for f in GLOBAL_FLAGS.iter().chain(op.flags) {
        flags.insert(
            f.name.to_string(),
            json!({ "type": "boolean", "description": f.help }),
        );
    }
    let names: Vec<&str> = flags.keys().map(String::as_str).collect();
    let mut args = Map::new();
    for a in op.args {
        let kind = if a.kind == ArgKind::Integer {
            "integer"
        } else {
            "string"
        };
        let kind = if a.required {
            json!(kind)
        } else {
            json!([kind, "null"])
        };
        let mut arg = json!({ "type": kind, "description": a.help });
        if let Some((min, max)) = a.range {
            (arg["minimum"], arg["maximum"]) = (json!(min), json!(max));
        }
        args.insert(a.name.into(), arg);
    }
    let arg_names: Vec<&str> = op.args.iter().map(|a| a.name).collect();
    json!({
        "$schema": DRAFT,
        "title": format!("exact {}: input", op.verb),
        "type": "object",
        "additionalProperties": false,
        "required": ["host", "target", "flags", "args"],
        "properties": {
            "host": host,
            "target": target,
            "flags": { "type": "object", "additionalProperties": false, "required": names, "properties": flags },
            "args": { "type": "object", "additionalProperties": false, "required": arg_names, "properties": args },
        },
    })
}

/// The schema of the envelope the operation returns: the envelope's, with
/// the row's result, the record and the input under `$defs`.
pub fn output(op: &OpSpec) -> Value {
    let mut schema = parse(ENVELOPE, "tables/envelope.schema.json");
    let mut result = parse(op.output, &format!("the output of `{}`", op.verb));
    let mut defs = match parse(exact_diag::RECORD_SCHEMA, "the record schema")
        .get_mut("$defs")
        .map(Value::take)
    {
        Some(Value::Object(defs)) => defs,
        _ => panic!("the record schema has no $defs"),
    };
    if let Some(Value::Object(own)) = result.as_object_mut().and_then(|r| r.remove("$defs")) {
        for (name, def) in own {
            assert!(
                !defs.contains_key(&name),
                "`{}` output's $defs.{name} shadows the record's",
                op.verb
            );
            defs.insert(name, def);
        }
    }
    let mut request = input(op);
    request.as_object_mut().map(|r| r.remove("$schema"));
    defs.insert("input".to_string(), request);
    let props = schema["properties"]
        .as_object_mut()
        .expect("the envelope schema has properties");
    props.insert("verb".into(), json!({ "const": op.verb }));
    let mut results = vec![json!({ "type": "null" }), result];
    results.extend(
        op.refused
            .map(|r| parse(r, &format!("the refused result of `{}`", op.verb))),
    );
    props.insert("result".into(), json!({ "anyOf": results }));
    props["receipt"]["properties"]["input"] =
        json!({ "anyOf": [{ "type": "null" }, { "$ref": "#/$defs/input" }] });
    schema["title"] = json!(format!("exact {}: output", op.verb));
    schema["$defs"] = Value::Object(defs);
    schema
}
