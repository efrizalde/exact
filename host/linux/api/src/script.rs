//! A desktop bytecode module is inseparable from its plan and presenter.
use super::*;
pub use exact_js_ibex::IbexAppCarrier;

pub fn describe(root: &Path, p: &Plan, dev: bool, module: Vec<u8>) -> Result<App, String> {
    prepared(root, p, dev, module, documents::read(root, p)?)
}

/// Recheck the selection used to build the module if the project changed during compilation.
pub fn prepared(
    root: &Path,
    p: &Plan,
    dev: bool,
    module: Vec<u8>,
    binding: Option<documents::Binding>,
) -> Result<App, String> {
    let payload = match binding {
        None => Payload::Script(module),
        Some(binding) => Payload::Documents(Box::new(binding), module),
    };
    describe_inner(root, p, dev, Some(payload))
}

pub(super) fn validate(
    app: &App,
    p: &Plan,
    module: &[u8],
    native: &[String],
) -> Result<(), String> {
    if app.world.is_some()
        || app.regions.is_some()
        || app.binding.is_some()
        || app.images.remote()
        || !p.fetches.is_empty()
        || !exact_core_plan::has_app_sources(p)
        || p.sources.iter().any(|s| {
            let name = p.str(s.name);
            exact_plan::host_owned_source(name) && name != "exactPage"
        })
    {
        return Err("Linux app.ts requires a window with supported application calls".into());
    }
    IbexAppCarrier::verify_partition(p, module, native)
}

pub(super) fn encode(body: &mut Vec<u8>, plan: &Plan, module: &[u8]) {
    encode_bytes(body, &plan.encode(), module);
}

pub(super) fn encode_bytes(body: &mut Vec<u8>, bytes: &[u8], module: &[u8]) {
    body.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    body.extend_from_slice(bytes);
    body.extend_from_slice(module);
}

pub fn decode(bytes: &[u8]) -> Result<(App, Plan), String> {
    decode_for(bytes, Provider::Script)
}

pub fn decode_for(bytes: &[u8], presenter: Provider) -> Result<(App, Plan), String> {
    decode_window::<false>(bytes, presenter)
}

pub fn decode_window<const MOTION: bool>(
    bytes: &[u8],
    presenter: Provider,
) -> Result<(App, Plan), String> {
    let (mut header, payload) = unpack(bytes)?;
    if header.protocol != presenter.protocol()
        || MOTION != matches!(presenter, Provider::MotionWindow(_))
    {
        return Err("Wrong Linux presenter for these calls".into());
    }
    let (binding, payload) = if presenter.base() == Provider::Documents {
        let end = payload
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("Missing document binding")?;
        let binding = serde_json::from_slice(&payload[..end])
            .map_err(|e| format!("Invalid document binding: {e}"))?;
        (Some(binding), &payload[end + 1..])
    } else {
        (None, payload)
    };
    let (bytes, module) = split_module(payload)?;
    let plan = Plan::decode(bytes).map_err(|e| format!("{e:?}"))?;
    header.app.payload = Some(match binding {
        Some(binding) => Payload::Documents(binding, module.to_owned()),
        None => Payload::Script(module.to_owned()),
    });
    Ok((validate_header::<MOTION, true>(header, &plan)?, plan))
}

pub(super) fn split_module(payload: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let (length, body) = payload
        .split_first_chunk::<8>()
        .ok_or("Missing app call plan")?;
    let length =
        usize::try_from(u64::from_le_bytes(*length)).map_err(|_| "Invalid app call length")?;
    body.split_at_checked(length)
        .ok_or_else(|| "Truncated app call plan".into())
}
