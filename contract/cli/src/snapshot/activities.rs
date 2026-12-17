//! One state and one plan for all of an activity's placements (LLP 1126.001 WP8).
use super::{
    entry::{EntryPlan, RenderEntry},
    refusal, Declaration, Entry, STATE_SLOT,
};
use crate::{manifest::Activity, CompileError};
use contract_lower::CaptureSites;
use contract_syntax::{Attr, Expr, File, Node, Span};
use exact_plan::{ActivitySlotsRow, NodesId, Plan, TypeKind, TypesId, ACTIVITY_PLACEMENTS};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

/// Compile a source fixture under the activity profile used by the bake.
pub fn compile_activity(src: &str, activity: &Activity) -> Result<Plan, Vec<CompileError>> {
    let file = contract_syntax::parse(src).map_err(CompileError::from)?;
    crate::sources::standalone_members(&file)?;
    compile_file(file, activity, None, CaptureSites::None).map(|(plan, _)| plan)
}

pub(super) fn compile_file(
    mut file: File,
    activity: &Activity,
    app: Option<(&Path, &crate::Manifest)>,
    capture: CaptureSites,
) -> Result<EntryPlan, Vec<CompileError>> {
    contract_lower::check_collection_port(&file).map_err(CompileError::from)?;
    let root = file
        .components
        .iter_mut()
        .find(|c| c.name == activity.component)
        .ok_or_else(|| {
            refusal(
                "snapshot-entry",
                format!(
                    "activity {}: declare component `{}` in app.contract",
                    activity.kind, activity.component
                ),
                Span::default(),
            )
        })?;
    let at = root.span;
    // `slot` is HTML's placement attribute. It is consumed here, before ordinary
    // lowering, and never reaches the kernel as a presentation property.
    fn slots(
        nodes: Vec<Node>,
        prefix: &str,
        found: &mut BTreeMap<String, Node>,
    ) -> Result<(), CompileError> {
        for mut node in nodes {
            let Node::Element {
                tag,
                attrs,
                children,
                positional,
                span,
                ..
            } = &mut node
            else {
                return Err(refusal("snapshot-placement", "declare each placement with `view slot=\"lockScreen\"` (and `view slot=\"expanded\"` with its four regions)", node.span()));
            };
            if tag != "view" || !positional.is_empty() {
                return Err(refusal(
                    "snapshot-placement",
                    format!("`{tag}` is not a placement view; use `view slot=…`"),
                    *span,
                ));
            }
            let names: Vec<_> = attrs.iter().filter(|a| a.name == "slot").collect();
            let name = match names.as_slice() {
                [a] => match &a.value {
                    Expr::Str(s, _) => s.clone(),
                    _ => {
                        return Err(refusal(
                            "snapshot-placement",
                            "`slot` must be a string literal naming a placement",
                            a.span,
                        ))
                    }
                },
                [] => {
                    return Err(refusal(
                        "snapshot-placement",
                        "missing `slot`; name this view's placement",
                        *span,
                    ))
                }
                _ => {
                    return Err(refusal(
                        "snapshot-placement",
                        "`slot` repeats; keep one placement attribute",
                        names[1].span,
                    ))
                }
            };
            let full = format!("{prefix}{name}");
            if full != "expanded" && !ACTIVITY_PLACEMENTS.contains(&full.as_str()) {
                return Err(refusal("snapshot-placement", format!("unknown placement `{full}`; use lockScreen, compactLeading, compactTrailing, minimal or expanded's leading, trailing, center and bottom"), *span));
            }
            let at = names[0].span;
            attrs.retain(|a| a.name != "slot");
            if full == "expanded" {
                if !attrs.is_empty() || children.is_empty() {
                    return Err(refusal(
                        "snapshot-placement",
                        "expanded only groups regions; put layout attributes on each region's view",
                        *span,
                    ));
                }
                slots(std::mem::take(children), "expanded.", found)?;
            } else {
                // A placement is an absolutely positioned box at the top left
                // of its region (the viewport the driver lays it out in), so
                // CSS 2.1 §10.3.7 gives a `width: auto` root the shrink-to-fit
                // width, a percentage its share of the region, `min-width`
                // and `max-width` their say, and `margin: auto` nothing; the
                // Lock Screen and the expanded bottom region, which the system
                // sizes, take the region's width through `right: 0`. The
                // driver draws the root as this layout placed it, so the
                // position is the system's, never the author's.
                if let Some(a) = attrs.iter().find(|a| {
                    matches!(
                        a.name.as_str(),
                        "position" | "left" | "top" | "right" | "bottom"
                    )
                }) {
                    return Err(refusal(
                        "snapshot-placement",
                        format!(
                            "`{}` on a placement: its position is the system's; remove it",
                            a.name
                        ),
                        a.span,
                    ));
                }
                let fills = matches!(full.as_str(), "lockScreen" | "expanded.bottom");
                let add = |name: &str, value: Expr| Attr {
                    name: name.into(),
                    value,
                    span: at,
                    written: false,
                };
                attrs.push(add("position", Expr::Str("absolute".into(), at)));
                attrs.push(add("left", Expr::Number(0.0, at)));
                attrs.push(add("top", Expr::Number(0.0, at)));
                if fills {
                    attrs.push(add("right", Expr::Number(0.0, at)));
                }
                if found.insert(full.clone(), node).is_some() {
                    return Err(refusal(
                        "snapshot-placement",
                        format!("placement `{full}` repeats; keep one view per slot"),
                        at,
                    ));
                }
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    slots(std::mem::take(&mut root.view), "", &mut found)?;
    for name in ACTIVITY_PLACEMENTS {
        root.view.push(found.remove(name).ok_or_else(|| {
            refusal(
                "snapshot-placement",
                format!(
                    "missing placement `{name}`; add its `view slot=…` to the activity component"
                ),
                at,
            )
        })?);
    }
    let mut container = contract_syntax::parse("component Slots\n  view\n    view\n")
        .expect("slot container")
        .components
        .remove(0)
        .view
        .remove(0);
    if let Node::Element { children, .. } = &mut container {
        *children = std::mem::take(&mut root.view);
    }
    root.view.push(container);
    let (plan, sites) = super::entry::compile_file(
        file,
        &RenderEntry {
            kind: &activity.kind,
            component: &activity.component,
            props: &activity.state,
            preview: &activity.preview,
            families: &[],
            refresh: None,
            configuration: None,
        },
        app,
        capture,
    )?;
    let shape = shape_digest(&plan);
    payload_bytes(&activity.kind, &"0".repeat(64), &shape, &activity.preview).map_err(|m| {
        refusal(
            "snapshot-activity-size",
            format!("activity {} preview: {m}", activity.kind),
            Span::default(),
        )
    })?;
    Ok((plan, sites))
}

pub(super) fn placements(plan: &mut Plan) -> Result<(), Vec<CompileError>> {
    let roots: Vec<_> = plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent == Some(NodesId(0)) && n.arm.is_none())
        .map(|(i, _)| NodesId(i as u32))
        .collect();
    if roots.len() != ACTIVITY_PLACEMENTS.len() {
        return Err(vec![refusal(
            "snapshot-placement",
            "each activity slot needs one view root",
            Span::default(),
        )]);
    }
    for (name, root) in ACTIVITY_PLACEMENTS.into_iter().zip(roots) {
        let found = plan.strings.iter().position(|s| s == name);
        let name = if let Some(i) = found {
            exact_plan::StrId(i as u32)
        } else {
            let i = exact_plan::StrId(plan.strings.len() as u32);
            plan.strings.push(name);
            i
        };
        plan.activity_slots.push(ActivitySlotsRow { name, root });
    }
    Ok(())
}

fn state_type(plan: &Plan) -> TypesId {
    plan.slots
        .iter()
        .find(|s| plan.str(s.name) == STATE_SLOT && s.owner.is_none())
        .expect("activity state")
        .ty
}

/// JSON Schema 2020-12 for the state carried in the universal envelope.
pub fn state_schema(plan: &Plan) -> Value {
    fn schema(plan: &Plan, id: TypesId) -> Value {
        let row = plan.type_(id);
        match row.kind {
            TypeKind::Number => json!({"type":"number"}),
            TypeKind::Bool => json!({"type":"boolean"}),
            TypeKind::Unit => json!({"type":"null"}),
            TypeKind::String if row.fields.is_empty() => json!({"type":"string"}),
            TypeKind::String => {
                json!({"type":"string", "enum":row.fields.iter().map(|i| plan.str(plan.field(i).name)).collect::<Vec<_>>()})
            }
            TypeKind::Option => json!({"anyOf":[schema(plan, row.elem.unwrap()), {"type":"null"}]}),
            TypeKind::List => json!({"type":"array", "items":schema(plan, row.elem.unwrap())}),
            TypeKind::Record => {
                let fields: Vec<_> = row.fields.iter().map(|i| plan.field(i)).collect();
                let properties: serde_json::Map<_, _> = fields
                    .iter()
                    .map(|f| (plan.str(f.name).to_string(), schema(plan, f.ty)))
                    .collect();
                json!({"type":"object", "properties":properties, "required":fields.iter().map(|f| plan.str(f.name)).collect::<Vec<_>>(), "additionalProperties":false})
            }
        }
    }
    let mut schema = schema(plan, state_type(plan));
    schema["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    schema
}

/// Hash the canonical schema, including each record's ordered `required` list.
pub fn shape_digest(plan: &Plan) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&state_schema(plan)).unwrap())
    )
}

pub use exact_plan_analysis::activity::payload_bytes;

fn typescript(plan: &Plan, id: TypesId) -> String {
    let row = plan.type_(id);
    match row.kind {
        TypeKind::Number => "number".into(),
        TypeKind::Bool => "boolean".into(),
        TypeKind::Unit => "null".into(),
        TypeKind::String if row.fields.is_empty() => "string".into(),
        TypeKind::String => row
            .fields
            .iter()
            .map(|i| serde_json::to_string(plan.str(plan.field(i).name)).unwrap())
            .collect::<Vec<_>>()
            .join(" | "),
        TypeKind::Option => format!("({} | null)", typescript(plan, row.elem.unwrap())),
        TypeKind::List => format!("({})[]", typescript(plan, row.elem.unwrap())),
        TypeKind::Record => format!(
            "{{ {} }}",
            row.fields
                .iter()
                .map(|i| {
                    let f = plan.field(i);
                    format!(
                        "{}: {};",
                        serde_json::to_string(plan.str(f.name)).unwrap(),
                        typescript(plan, f.ty)
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
        ),
    }
}

pub(super) fn write(entries: &BTreeMap<String, Entry>, out: &Path) -> Result<(), String> {
    let dir = out.join("activities");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    let mut registry = Vec::new();
    for (kind, entry) in entries {
        let Declaration::Activity(a) = &entry.declaration else {
            continue;
        };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let schema = state_schema(&entry.plan);
        let digest = shape_digest(&entry.plan);
        std::fs::write(
            dir.join(format!("{kind}.schema.json")),
            serde_json::to_vec_pretty(&schema).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        let ts = format!("// @generated from Contract; do not edit.\nexport type State = {};\nexport type Attributes = {{ kind: {}; generation: string; shape: {} }};\nexport type ContentState = {{ shape: {}; state: State }};\n", typescript(&entry.plan, state_type(&entry.plan)), serde_json::to_string(kind).unwrap(), serde_json::to_string(&digest).unwrap(), serde_json::to_string(&digest).unwrap());
        std::fs::write(dir.join(format!("{kind}.d.ts")), ts).map_err(|e| e.to_string())?;
        registry.push(
            json!({"kind":kind, "state":a.state, "shape":digest, "preview":a.preview,
            "push":a.push, "frequent":a.frequent, "title":a.title, "description":a.description,
            "slots":ACTIVITY_PLACEMENTS}),
        );
    }
    if !registry.is_empty() {
        std::fs::write(
            out.join("plans/activities.json"),
            serde_json::to_vec(&registry).unwrap(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
