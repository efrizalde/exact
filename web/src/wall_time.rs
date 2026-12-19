//! The browser supplies the same launch and place record as the native clock.
use crate::{
    plan::Plan,
    resource::{quote, sources::value},
};
use exact_plan::{Opcode, ResourcesRow, TypeKind};
use std::collections::BTreeSet;

pub(crate) const SOURCE: &str = "exactTime";

fn field_names<'a>(plan: &'a Plan, row: &ResourcesRow) -> impl Iterator<Item = &'a str> {
    plan.type_(row.ty)
        .fields
        .iter()
        .map(|id| plan.str(plan.field(id).name))
}

pub(crate) fn elements(plan: &Plan) -> &'static str {
    if plan.view_bindings().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_kernel_style::PropId::Datetime as u16
    }) {
        include_str!("time-element.js")
    } else {
        ""
    }
}

fn default_field(name: &str) -> Option<(&'static str, TypeKind)> {
    Some(match name {
        "epochAtZero" | "utcOffset" | "seed" => ("0", TypeKind::Number),
        "locale" | "formatLocale" => ("'en-US'", TypeKind::String),
        "resolvedLocale" => ("''", TypeKind::String),
        "timeZone" => ("'UTC'", TypeKind::String),
        _ => return None,
    })
}

pub(crate) fn admit(plan: &Plan, row: &ResourcesRow) -> Result<(), String> {
    if !row.args.is_empty() || plan.type_(row.ty).kind != TypeKind::Record {
        return Err("exactTime() takes no arguments and answers a record.".into());
    }
    if !row.each.is_empty()
        || row.keep
        || row.placeholder.is_some()
        || row.placeholder_value.len != 0
    {
        return Err(
            "Declare exactTime() as a host resource without a request family, keep or placeholder."
                .into(),
        );
    }
    for id in plan.type_(row.ty).fields.iter() {
        let field = plan.field(id);
        let name = plan.str(field.name);
        let (_, kind) =
            default_field(name).ok_or_else(|| format!("exactTime() has no field {name}."))?;
        if plan.type_(field.ty).kind != kind {
            return Err(format!(
                "Declare exactTime().{name} as {}.",
                if kind == TypeKind::String {
                    "string"
                } else {
                    "number"
                }
            ));
        }
    }
    Ok(())
}

pub(crate) fn reads<'a>(plan: &'a Plan) -> &'a BTreeSet<String> {
    plan.facts.wall_fields.get_or_init(|| {
        let mut names = BTreeSet::new();
        if !plan.resources.iter().any(|r| plan.str(r.source) == SOURCE) {
            return names;
        }
        let bytes = plan.code_bytes();
        let mut ops = exact_plan::bytecode::instructions(&bytes)
            .flatten()
            .peekable();
        while let Some(op) = ops.next() {
            if op.op != Opcode::LoadResource {
                continue;
            }
            let row = &plan.resources[op.args[0] as usize];
            if plan.str(row.source) != SOURCE {
                continue;
            }
            let mut fields = field_names(plan, row);
            if let Some(field) = ops.peek().filter(|next| next.op == Opcode::Field) {
                names.extend(fields.nth(field.args[0] as usize).map(str::to_owned));
            } else {
                names.extend(fields.map(str::to_owned));
            }
        }
        names
    })
}

pub(crate) fn row(plan: &Plan, row: &ResourcesRow, offset: usize) -> Result<String, String> {
    admit(plan, row)?;
    let fields = reads(plan);
    let mut projection = Vec::new();
    let mut defaults = Vec::new();
    let mut checks = Vec::new();
    for (i, name) in field_names(plan, row).enumerate() {
        let (default, kind) = default_field(name).unwrap();
        defaults.push(default);
        let field = fields.iter().position(|f| f == name);
        projection.push(field.map_or_else(
            || default.into(),
            |p| format!("facts?facts[{}]:{default}", offset + p),
        ));
        checks.push(match name {
            "seed" => format!("Number.isInteger(v[{i}])&&v[{i}]>=0&&v[{i}]<4294967296"),
            "utcOffset" => format!("Number.isFinite(v[{i}])&&Math.abs(v[{i}])<=1080"),
            _ if kind == TypeKind::Number => format!("Number.isFinite(v[{i}])&&v[{i}]>=0"),
            _ => format!("typeof v[{i}]==='string'"),
        });
    }
    let (initial, enabled) =
        if let Some((baked, enabled)) = plan.facts.viewport_bake.get(&row.name.0) {
            (value(baked)?, *enabled)
        } else {
            (format!("[{}]", defaults.join(",")), true)
        };
    let gates = row
        .gate
        .iter()
        .map(|id| crate::resource::expr(plan, plan.arg(id).expr))
        .collect::<Result<Vec<_>, _>>()?;
    let gate = crate::mutation::resource_gate(&gates, &initial);
    let mut valid = format!("Array.isArray(v)&&v.length==={}", defaults.len());
    for check in checks {
        valid.push_str("&&");
        valid.push_str(&check);
    }
    let input = if fields.is_empty() {
        "()"
    } else {
        "(facts=platformFacts)"
    };
    Ok(format!("{{platform:{{read:{input}=>[{}],key:JSON.stringify,valid:v=>{valid}}},value:{initial},enabled:{enabled},pending:false,failed:false,failure:null,active:null,gate:{gate}}}",projection.join(",")))
}

pub(crate) fn sample(plan: &Plan) -> String {
    let fields = reads(plan);
    let mut js = String::new();
    if fields.contains("epochAtZero") {
        // Wall and monotonic clocks can round independently on opposite sides of a millisecond.
        js.push_str("let wallEpoch;function wallBase(){const epoch=Math.round(Date.now()-sessionElapsed());if(wallEpoch===undefined||Math.abs(epoch-wallEpoch)>1)wallEpoch=epoch;return wallEpoch;}\n");
    }
    if fields.contains("seed") {
        js.push_str("let wallSeed;\n");
    }
    js.push_str("function wallFacts(){");
    if plan.facts.development {
        let values = fields
            .iter()
            .map(|name| {
                let (row, field) = plan
                    .resources
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| plan.str(row.source) == SOURCE)
                    .find_map(|(index, row)| {
                        field_names(plan, row)
                            .position(|field| field == name)
                            .map(|field| (index, field))
                    })
                    .expect("clock field has a declaration");
                format!("resources[{row}].value[{field}]")
            })
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!(
            "if(globalThis.exactSessionCold)return [{values}];"
        ));
    }
    if fields.contains("formatLocale") || fields.contains("timeZone") {
        js.push_str("const format=Intl.DateTimeFormat().resolvedOptions();");
    }
    let locale = if fields.contains("resolvedLocale") && !plan.locales.is_empty() {
        let tags = plan
            .locales
            .iter()
            .map(|row| quote(plan.str(row.name)))
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!("const tags=[{tags}];let requested=navigator.language.toLowerCase(),resolved;while(requested){{resolved=tags.find(tag=>tag.toLowerCase()===requested);if(resolved)break;const end=requested.lastIndexOf('-');if(end<0)break;requested=requested.slice(0,end);}}"));
        "resolved??tags[0]"
    } else {
        "''"
    };
    let values = fields
        .iter()
        .map(|name| match name.as_str() {
            "epochAtZero" => "wallBase()",
            "utcOffset" => "-new Date().getTimezoneOffset()",
            "locale" => "navigator.language",
            "timeZone" => "format.timeZone",
            "formatLocale" => "format.locale",
            "resolvedLocale" => locale,
            "seed" => "wallSeed??=crypto.getRandomValues(new Uint32Array(1))[0]",
            _ => unreachable!("admitted clock field"),
        })
        .collect::<Vec<_>>();
    js.push_str(&format!("return [{}];}}\n", values.join(",")));
    js
}

pub(crate) fn events(plan: &Plan) -> Option<String> {
    let fields = reads(plan);
    let minute = ["epochAtZero", "utcOffset", "timeZone"]
        .iter()
        .any(|&name| fields.contains(name));
    let language = ["locale", "formatLocale", "resolvedLocale"]
        .iter()
        .any(|&name| fields.contains(name));
    if !minute && !language {
        return None;
    }
    let mut js = String::from("const wallStop=(()=>{");
    if plan.facts.development {
        js.push_str("if(globalThis.exactSessionCold)return ()=>{};");
    }
    if minute {
        js.push_str(include_str!("wall-events.js"));
    }
    if language {
        js.push_str("addEventListener('languagechange',platformChanged);");
    }
    js.push_str("return ()=>{");
    if language {
        js.push_str("removeEventListener('languagechange',platformChanged);");
    }
    if minute {
        js.push_str("stop();");
    }
    js.push_str("};})();\n");
    Some(js)
}
