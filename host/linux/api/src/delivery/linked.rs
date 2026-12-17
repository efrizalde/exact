//! A signed drawing target is one installed binary pair and its Contract interface.
use super::*;
use exact_core_plan::presentation::literals::interface;
use exact_delivery::encode_hex;

pub const PREFIX: &str = "linux-x86_64/drawing-next-v1/";
pub const LIVE_PREFIX: &str = "linux-x86_64/drawing-live-v1/";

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

fn target(app: &App, plan: &Plan) -> Result<String, String> {
    let bytes = crate::encode(app, &interface(plan)?)?;
    let prefix = if live::receipt(app).is_some_and(|r| r.live_drawing()) {
        LIVE_PREFIX
    } else {
        PREFIX
    };
    Ok(format!(
        "{prefix}{}",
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
