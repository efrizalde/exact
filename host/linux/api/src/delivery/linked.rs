//! A signed drawing target is one installed binary pair and its Contract interface.
use super::*;
use exact_delivery::encode_hex;
use exact_plan::{bytecode::instructions, Opcode, Operand};

pub const PREFIX: &str = "linux-x86_64/drawing-next-v1/";

/// Saved with the native release so a content build never needs a Rust compiler.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Native {
    pub version: String,
    pub sources: [u8; 32],
    pub presenter: [u8; 32],
    pub worker: [u8; 32],
}

pub struct Content {
    pub native: Native,
    pub drawing: activity::Drawing,
    pub session: activity::Local,
}

pub fn measure(mut file: impl std::io::Read) -> Result<[u8; 32], String> {
    let mut hash = Sha256::new();
    if std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())? == 0 {
        return Err("Empty Linux native file.".into());
    }
    Ok(hash.finalize().into())
}

// Keep table rows and string ids fixed. Only literal text and
// style operands private to presentation may change. A query or action can
// share either a string or a bytecode range with a label.
fn interface(plan: &Plan) -> Result<Plan, String> {
    let mut fixed = plan.clone();
    for b in fixed.bindings.to_mut().iter_mut() {
        if b.kind != BindingKind::Style
            && !(b.kind == BindingKind::Prop && b.id == PropId::Text as u16)
        {
            continue;
        }
        let mut body = instructions(plan.code(b.expr));
        if let Some(Ok(i)) = body.next() {
            if matches!(i.op, Opcode::Str | Opcode::Number)
                && body
                    .next()
                    .is_some_and(|v| v.is_ok_and(|v| v.op == Opcode::Return))
                && body.next().is_none()
            {
                b.expr = Default::default();
            }
        }
    }
    let mut keep = vec![false; plan.strings.len()];
    fixed.each_table_string(&mut |s| keep[s.0 as usize] = true);
    // The compiler interns identical expressions. A label may stop sharing
    // a literal with a query, shifting the offsets of all later programs.
    let mut moved = std::collections::HashMap::new();
    let mut code = Vec::new();
    let mut valid = true;
    fixed.each_code_mut(&mut |c| {
        if !valid || c.len == 0 {
            return;
        }
        if let Some(offset) = moved.get(c) {
            c.offset = *offset;
            return;
        }
        let body = plan.code(*c);
        if code.len() + body.len() > plan.code.len() {
            valid = false;
            return;
        }
        let offset = code.len() as u32;
        moved.insert(*c, offset);
        c.offset = offset;
        code.extend_from_slice(body);
        for instruction in instructions(body) {
            let Ok(i) = instruction else {
                valid = false;
                return;
            };
            for (kind, arg) in i.op.operands().iter().zip(i.args) {
                if matches!(kind, Operand::Str) {
                    let Some(used) = keep.get_mut(arg as usize) else {
                        valid = false;
                        return;
                    };
                    *used = true;
                }
            }
        }
    });
    if !valid {
        return Err("Invalid code in a Linux drawing plan.".into());
    }
    fixed.code = code.into();
    for (index, used) in keep.into_iter().enumerate() {
        if !used {
            fixed.strings.set(index, "");
        }
    }
    Ok(fixed)
}

fn target(app: &App, plan: &Plan) -> Result<String, String> {
    let bytes = crate::encode(app, &interface(plan)?)?;
    Ok(format!(
        "{PREFIX}{}",
        encode_hex(package::blob(&bytes).sha256)
    ))
}

pub fn build(mut app: App, plan: &Plan, native: Native) -> Result<(String, Vec<u8>), String> {
    let Some(Payload::ActivityQueries(_, receipt)) = &mut app.payload else {
        return Err("Expected a Linux drawing app with local activities.".into());
    };
    receipt.native = Some(Box::new(native));
    let bytes = crate::encode(&app, plan)?;
    let profile = target(&app, plan)?;
    open(&bytes, &app.id, &profile)?;
    Ok((profile, bytes))
}

pub fn open(bytes: &[u8], domain: &str, profile: &str) -> Result<Content, String> {
    let (app, plan) = activity::update(bytes)?;
    if app.dev || app.id != domain || app.provider(&plan) != Provider::DrawingActivities {
        return Err("Expected a drawing release for the installed domain.".into());
    }
    let r = live::receipt(&app).ok_or("Missing drawing receipt")?;
    let native = r
        .native
        .as_deref()
        .ok_or("Missing drawing release")?
        .clone();
    let drawing = r.drawing.as_deref().ok_or("Missing drawing roles")?.clone();
    if !numeric(&native.version)
        || installed(&app)
            .and_then(|id| id.version.as_ref())
            .is_some_and(|v| *v != native.version)
    {
        return Err("Use the installed Linux package version.".into());
    }
    if target(&app, &plan)? != profile {
        return Err("The Linux drawing interface changed. Keep the native release, activity programs, page and owner logic fixed or make a new installation.".into());
    }
    Ok(Content {
        native,
        drawing,
        session: activity::local(app, plan)?,
    })
}
