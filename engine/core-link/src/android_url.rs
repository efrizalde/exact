use exact_kernel_style::generated::NodeType;
use exact_plan::Plan;
use serde_json::Value;
use std::path::Path;

/// Shared by Android check and APK staging. Only the standalone hybrid Activity
/// drains URL commands. A selected plan can have zero additional grants.
pub fn android_open_url(
    plan: &Plan,
    app: &Path,
    origin: bool,
) -> Result<Option<Vec<String>>, (&'static str, String)> {
    if exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 2) {
        let reason = "Android cannot report whether openURL(url, id) opened. Call openURL(url).";
        return Err(("command.openURL.reply", reason.into()));
    }
    if !exact_core_plan::open_url_required(plan) {
        return Ok(None);
    }
    let refuse = |reason: &str| ("command.openURL", reason.to_owned());
    let manifest =
        super::native::app_manifest(&app.join("app.json")).map_err(|e| ("command.openURL", e))?;
    let canvas = NodeType::Canvas as u8;
    let worlds = manifest["worlds"]
        .as_object()
        .is_some_and(|w| !w.is_empty());
    let standalone = "openURL requires the standalone Android hybrid host.";
    if origin || worlds || plan.nodes.iter().any(|node| node.node_type == canvas) {
        return Err(refuse(standalone));
    }
    let Some(schemes) = manifest.pointer("/open_url/schemes") else {
        return Ok(Some(Vec::new()));
    };
    let grant = |value: &Value| {
        let scheme = value.as_str()?;
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
            && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        valid.then(|| scheme.to_ascii_lowercase())
    };
    let invalid = || refuse("Declare open_url.schemes as an array of URL schemes in app.json.");
    let schemes = schemes.as_array().ok_or_else(invalid)?;
    let grants = schemes.iter().map(grant).collect::<Option<Vec<_>>>();
    Ok(Some(grants.ok_or_else(invalid)?))
}
