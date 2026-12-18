//! Pin a provider and its static and lazy dependencies in one publication asset.
use super::*;
use exact_module_schema::{local, Target};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};

pub(super) fn bundle(
    app: &Path,
    pkg: &str,
    views: &mut BTreeMap<String, (String, String)>,
    assets: &mut BTreeMap<String, Vec<u8>>,
    grants: &mut BTreeSet<String>,
) -> Result<(String, bool), String> {
    let slug = local::slug(pkg)?;
    let schema = local::load(app, pkg, Target::Web)?;
    for grant in &schema.slices[0].grants {
        if let exact_module_schema::GrantSpec::Capability { name } = grant {
            grants.insert(name.clone());
        }
    }
    let entry = &schema.slices[0]
        .adapter_sources(Target::Web)
        .ok_or("missing web provider")?[0];
    let app = app.canonicalize().map_err(|e| e.to_string())?;
    let file = format!("modules/{slug}/{entry}");
    let tools = exact_js_ts_build::Tools::resolve().map_err(|e| format!("{pkg}: {e}"))?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let meta = dir.path().join("graph.json");
    let output = dir.path().join("index.mjs");
    let result = Command::new(tools.bundler())
        .current_dir(&app)
        .env_remove("NODE_PATH")
        .arg(format!("./{file}"))
        .args([
            "--bundle",
            "--format=esm",
            "--platform=browser",
            "--target=es2020",
            "--charset=utf8",
            "--log-level=error",
            "--tsconfig-raw={}",
        ])
        .arg(format!("--metafile={}", meta.display()))
        .arg(format!("--outfile={}", output.display()))
        .output()
        .map_err(|e| format!("{pkg}: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "{file}: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    let meta: Value = serde_json::from_slice(&fs::read(meta).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    for name in meta["inputs"]
        .as_object()
        .ok_or("missing provider inputs")?
        .keys()
    {
        let path = app.join(name).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(&app) {
            return Err(format!("{file}: dependency {name} is outside the app"));
        }
    }
    let outputs = meta["outputs"]
        .as_object()
        .ok_or("missing provider output")?;
    if outputs.len() != 1 {
        return Err(format!("{file}: package styles and assets separately"));
    }
    let out = outputs.values().next().unwrap();
    let exports = out["exports"]
        .as_array()
        .ok_or("missing provider exports")?;
    let has = |name: &str| exports.iter().any(|v| v.as_str() == Some(name));
    if !has("implementation") {
        for name in schema
            .operations
            .iter()
            .map(|op| &op.name)
            .chain(schema.streams.iter().map(|op| &op.name))
            .chain(schema.published_values.iter().map(|op| &op.name))
        {
            if !has(name) {
                return Err(format!(
                    "{file}: missing export {} or implementation(context)",
                    name
                ));
            }
        }
    }
    if !schema.views.is_empty() && !has("roster") {
        return Err(format!("{file}: export a roster for the declared views"));
    }
    for view in &schema.views {
        if let Some(row) = views.get_mut(&local::view_tag(pkg, &view.name)) {
            row.1.clone_from(&view.name);
        }
    }
    let bytes = fs::read_to_string(output).map_err(|e| e.to_string())?;
    let alloc = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&alloc, &bytes, oxc_span::SourceType::mjs()).parse();
    if !parsed.module_record.requested_modules.is_empty()
        || !parsed.module_record.dynamic_imports.is_empty()
    {
        return Err(format!(
            "{file}: use static paths to bundle every imported dependency"
        ));
    }
    if has("__exact") {
        return Err(format!(
            "{file}: __exact is reserved for generated bindings"
        ));
    }
    let fields = |fields: &[exact_module_schema::FieldDecl]| {
        fields
            .iter()
            .map(|f| (&f.name, &f.ty))
            .map(|(name, ty)| (name.clone(), serde_json::json!(ty)))
            .collect::<BTreeMap<_, _>>()
    };
    let mut api = serde_json::json!({"ops":{},"events":{},"commands":{},"streams":{},"props":{},"values":{},"types":{},"grants":schema.slices[0].grants});
    for op in &schema.operations {
        api["ops"][&op.name] =
            serde_json::json!([fields(&op.args), op.result, op.requires_user_activation]);
    }
    for shape in &schema.shapes {
        api["types"][&shape.name] = serde_json::json!(fields(&shape.fields));
    }
    for st in &schema.streams {
        api["streams"][&st.name] = serde_json::json!([st.item, st.contract]);
    }
    for value in &schema.published_values {
        api["values"][&value.name] = serde_json::json!(value.ty);
    }
    for view in &schema.views {
        api["props"][&view.name] = serde_json::json!(fields(&view.props));
        for event in &view.events {
            api["events"][&view.name][&event.name] = serde_json::json!(event.payload);
        }
        for command in &view.commands {
            api["commands"][&view.name][&command.name] = serde_json::json!(fields(&command.args));
        }
    }
    let bytes = format!("{bytes}\nexport const __exact = {api};\n");
    let digest = Sha256::digest(bytes.as_bytes());
    let name = format!("exact-pkg/local/{slug}/{digest:x}.mjs");
    assets.insert(name.clone(), bytes.into_bytes());
    Ok((
        name,
        schema
            .operations
            .iter()
            .any(|op| op.requires_user_activation),
    ))
}

pub(crate) fn resource_row(plan: &Plan, row: &ResourcesRow) -> Result<String, String> {
    let initial = crate::resource::sources::resource(plan, row)?;
    let gates = crate::resource::sources::gates(plan, row)?;
    let gate = crate::mutation::resource_gate(&gates, &initial);
    let name = plan.str(row.source);
    let args = row
        .args
        .iter()
        .map(|id| crate::expr::request_expr(plan, plan.arg(id).expr))
        .collect::<Result<Vec<_>, _>>()?;
    let call = plan
        .facts
        .modules
        .call(plan, name, &args)?
        .ok_or("missing provider binding")?;
    let decode = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
    Ok(format!(
        "{{value:{initial},pending:false,failed:false,failure:null,active:null,gate:{gate},request:()=>moduleRequest({call}),decode:v=>{decode},source:{},origin:'module'}}",
        quote(name)
    ))
}

fn shape(plan: &Plan, id: exact_plan::TypesId, depth: usize) -> Result<Value, String> {
    use exact_plan::TypeKind::*;
    if depth > 64 {
        return Err("view event type nests deeper than 64".into());
    }
    let ty = plan.type_(id);
    Ok(match ty.kind {
        Unit => Value::Null,
        Number => "number".into(),
        Bool => "boolean".into(),
        String if !ty.fields.is_empty() => serde_json::json!([
            "enum",
            ty.fields
                .iter()
                .map(|id| plan.str(plan.field(id).name))
                .collect::<Vec<_>>()
        ]),
        String => "string".into(),
        List | Option => {
            let child = shape(plan, ty.elem.ok_or("missing element type")?, depth + 1)?;
            if ty.kind == List {
                serde_json::json!(["list", child, plan.list_maximum(id)])
            } else {
                serde_json::json!(["option", child])
            }
        }
        Record => {
            let fields = ty
                .fields
                .iter()
                .map(|id| {
                    let field = plan.field(id);
                    Ok((plan.str(field.name), shape(plan, field.ty, depth + 1)?))
                })
                .collect::<Result<Vec<_>, std::string::String>>()?;
            serde_json::json!(["record", fields])
        }
    })
}

pub(crate) fn handler(
    plan: &Plan,
    h: &exact_plan::HandlersRow,
    press: String,
) -> Result<String, String> {
    let Some((name, bound)) = plan.view_event(h) else {
        return Ok(press);
    };
    let params = plan
        .action(h.action)
        .params
        .iter()
        .skip(bound.len as usize)
        .map(|id| shape(plan, plan.param(id).ty, 0))
        .collect::<Result<Vec<_>, _>>()?;
    let schema = crate::sanitize::escape_inline_script(&serde_json::json!(params).to_string());
    Ok(format!(
        "Object.assign({press},{{moduleEvent:{},moduleArgs:{schema}}})",
        quote(name)
    ))
}
