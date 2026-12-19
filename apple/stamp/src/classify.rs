//! Zero-subprocess in-process iOS stampability classifier (`exact build ios --plan`,
//! `LLP 1242` D4, `LLP 1172.010` Q1).

use crate::fs_confined::sorted_entries;
use crate::host_manifest::{sha256_hex, HostPackManifest, HostPartPin, HostTemplate};
use crate::manifest_impact::{self, ManifestImpact};
use crate::plist::{
    derive_plan_grants, options_from_manifest, render_entitlements_plist, render_privacy_manifest,
    BundleOverrides, PlistOptions,
};
use crate::{Flavor, SdkTarget, StampError};
use contract::PortCompiled;
use exact_core_plan::{AdmissionHost, StyleOptOuts};
use exact_module_schema::closure::{
    check_ota_containment, ArtifactKind, ArtifactSurfaceSet, SurfaceEntry,
};
use exact_plan::{BindingKind, BindingsRow, NodesId, NodesRow, Plan};
use exact_schema::StyleId;
use exact_toolchain_api::{plan_ios_build_mode, HostBuildMode, HostEnvironment, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeReason {
    pub kind: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

fn push(
    out: &mut Vec<NativeReason>,
    kind: &str,
    detail: impl Into<String>,
    path: Option<&str>,
    key: Option<String>,
) {
    out.push(NativeReason {
        kind: kind.into(),
        detail: detail.into(),
        path: path.map(str::to_string),
        key,
    });
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassifiedHost {
    pub part: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_bytes: Option<u64>,
    pub host_id: String,
    pub engine: String,
    pub style_column: String,
    pub host_digest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_admission_digest: Option<String>,
    pub commit: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanClassification {
    pub flavor: Flavor,
    pub sdk: SdkTarget,
    pub stampable: bool,
    pub module_link: bool,
    pub build_mode: Option<HostBuildMode>,
    pub plan_digest: String,
    pub host: Option<ClassifiedHost>,
    pub native_reasons: Vec<NativeReason>,
    pub grants: Vec<String>,
    pub entitlements: String,
    pub privacy_manifest: String,
    pub symbol_archive: Option<String>,
}

#[derive(Clone, Copy)]
pub struct DevelopmentHost<'a> {
    pub manifest: &'a HostPackManifest,
    pub part_pin: Option<&'a HostPartPin>,
}

pub struct ClassifyRequest<'a> {
    pub app_dir: &'a Path,
    pub overrides: BundleOverrides<'a>,
    pub sdk: SdkTarget,
    pub host_target: Target,
    pub host_env: HostEnvironment,
    /// A release links its own host and has no development template.
    pub development_host: Option<DevelopmentHost<'a>>,
}

pub(crate) struct ClassifiedCompiled {
    pub classification: PlanClassification,
    pub manifest: contract::Manifest,
    pub plan: Plan,
    pub plan_bytes: Vec<u8>,
    pub plist: PlistOptions,
    pub map: contract::SourceMap,
}

pub fn classify(req: &ClassifyRequest<'_>) -> Result<PlanClassification, StampError> {
    Ok(classify_and_compile(req)?.classification)
}

pub(crate) fn classify_and_compile(
    req: &ClassifyRequest<'_>,
) -> Result<ClassifiedCompiled, StampError> {
    let contract_path = req.app_dir.join("app.contract");
    if !contract_path.is_file() {
        return Err(StampError::new(
            "stamp.no-contract",
            format!("no app.contract found at `{}`", contract_path.display()),
        ));
    }
    let manifest = contract::Manifest::read(req.app_dir)
        .map_err(|e| StampError::new("stamp.manifest-invalid", format!("invalid app.json: {e}")))?;
    let mut reasons = Vec::new();
    let compiled =
        contract::compile_path_ported_for_target(&contract_path, "ios").map_err(|errors| {
            let messages = errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n");
            StampError::new(
                "stamp.compile-failed",
                format!("Contract compile failed: {messages}"),
            )
        })?;
    let (plan, map, is_collection) = match compiled {
        PortCompiled::Ordinary(p, m) => (p, m, false),
        PortCompiled::Collection(c) => {
            if req.development_host.is_some() {
                contract_reason(
                    &mut reasons,
                    "origin_collection_unsupported",
                    format!(
                        "prebuilt hosts do not yet carry origin collection `{}`",
                        c.plan.declaration().name
                    ),
                );
            }
            (c.plan.plan().clone(), c.map, true)
        }
    };
    if let Err(errors) = contract::check_plan_target(&plan, "ios", Some(&map), &contract_path) {
        for err in errors {
            contract_reason(&mut reasons, "target_unsupported", err.to_string());
        }
    }
    match crate::clipboard_writer(&plan, &manifest.json) {
        Ok(true) if req.development_host.is_some() => contract_reason(
            &mut reasons,
            "clipboard_writer_unlinked",
            "copyText requires a per-app link with the clipboard writer",
        ),
        Err(message) => contract_reason(&mut reasons, "clipboard_writer_invalid", message),
        Ok(_) => {}
    }
    let plan_bytes = plan.encode();
    let plan_digest = sha256_hex(&plan_bytes);
    let (host, template) = if let Some(dev) = req.development_host {
        let template = dev.manifest.select_template(req.sdk)?;
        let unused = plan.package_extensions().is_empty()
            && unused_local_packages(req.app_dir, &manifest.json["packages"]);
        classify_manifest(
            &manifest,
            template,
            unused,
            plan.router.is_some(),
            &mut reasons,
        );
        if req.app_dir.join("delivery.json").is_file() {
            push(
                &mut reasons,
                "ota_store_requires_native_binary",
                "delivery.json selects the signed update runtime, which needs a per-app iOS link",
                Some("delivery.json"),
                None,
            );
        }
        scan_dir(req.app_dir, req.app_dir, template, unused, &mut reasons)?;
        if !is_collection {
            classify_plan(&plan, &map, req.app_dir, template, &mut reasons)?;
        }
        let host = ClassifiedHost {
            part: req.sdk.part_name().into(),
            part_sha256: dev.part_pin.map(|p| p.sha256.clone()),
            part_bytes: dev.part_pin.map(|p| p.archive_bytes),
            host_id: template.id.clone(),
            engine: template.engine.clone(),
            style_column: template.style_column.clone(),
            host_digest: template.executable_sha256.clone(),
            core_admission_digest: template.core_admission_digest.clone(),
            commit: dev.manifest.commit.clone(),
            target: dev.manifest.target.clone(),
        };
        (Some(host), Some(template))
    } else {
        push(
            &mut reasons,
            "release_requires_catalogue_link",
            "release builds use per-app dead-stripped catalogue linking (LLP 1242 §1)",
            None,
            None,
        );
        (None, None)
    };

    let grants: Vec<String> = derive_plan_grants(&plan).into_iter().collect();
    let grant_refs: Vec<&str> = grants.iter().map(String::as_str).collect();
    let privacy_manifest = render_privacy_manifest(
        &grant_refs,
        template.map_or(&[], |t| t.required_privacy_apis.as_slice()),
    );
    let flavor = if host.is_some() {
        Flavor::Development
    } else {
        Flavor::Release
    };
    let (plist, mut entitlements) = options_from_manifest(
        &manifest,
        flavor,
        req.overrides,
        template.map_or(&manifest.name, |t| &t.executable_name),
        req.development_host.map(|dev| dev.manifest.sdk.clone()),
    )?;
    // The iOS simulator kills an ad hoc signed app at launch when its
    // signature carries `get-task-allow`.
    entitlements.get_task_allow &= req.sdk == SdkTarget::Device;
    let stampable = flavor == Flavor::Development && reasons.is_empty();
    let build_mode = plan_ios_build_mode(
        req.host_target,
        flavor == Flavor::Release,
        stampable,
        req.host_env,
    )
    .ok();
    Ok(ClassifiedCompiled {
        classification: PlanClassification {
            flavor,
            sdk: req.sdk,
            stampable,
            module_link: module_link(&plan, &reasons),
            build_mode,
            plan_digest,
            host,
            native_reasons: reasons,
            grants,
            entitlements: render_entitlements_plist(&entitlements),
            privacy_manifest,
            symbol_archive: template.and_then(|t| t.symbols_id.clone()),
        },
        manifest,
        plist,
        plan,
        plan_bytes,
        map,
    })
}

// Listing a local package only makes it available. Before treating the directory
// as inert, account for every entry. Explicit links and other native inputs
// retain their own refusal reasons.
fn unused_local_packages(root: &Path, packages: &serde_json::Value) -> bool {
    use exact_module_schema::local;
    let ids: Vec<_> = match packages {
        serde_json::Value::Array(list) => {
            let Some(ids) = list
                .iter()
                .map(serde_json::Value::as_str)
                .collect::<Option<Vec<_>>>()
            else {
                return false;
            };
            ids
        }
        serde_json::Value::Object(map) => map.keys().map(String::as_str).collect(),
        _ => return false,
    };
    let mut declared = BTreeSet::new();
    for id in ids {
        let Ok(name) = local::slug(id) else {
            return false;
        };
        if local::interface(root, id).is_err() {
            return false;
        }
        declared.insert(name);
    }
    if declared.is_empty() {
        return matches!(root.join("modules").try_exists(), Ok(false));
    }
    let Ok(entries) = sorted_entries(&root.join("modules")) else {
        return false;
    };
    entries.iter().all(|entry| {
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        let name = entry.file_name();
        (kind.is_dir() && name.to_str().is_some_and(|s| declared.contains(s)))
            || (kind.is_file() && name == "Package.resolved")
    })
}

fn classify_manifest(
    manifest: &contract::Manifest,
    template: &HostTemplate,
    unused_local_packages: bool,
    routed: bool,
    reasons: &mut Vec<NativeReason>,
) {
    let Some(root) = manifest.json.as_object() else {
        return;
    };
    for (key, value) in root.iter().collect::<BTreeMap<_, _>>() {
        match manifest_impact::top_level(key) {
            None => push(
                reasons,
                "unknown_manifest_key",
                format!("unclassified key `{key}` fails closed"),
                Some("app.json"),
                Some(format!("/{key}")),
            ),
            Some(
                ManifestImpact::MetadataOnly
                | ManifestImpact::StampPlist
                | ManifestImpact::StampEntitlements,
            ) => {}
            Some(ManifestImpact::Scoped) if key == "app" => {
                if let Some(obj) = value.as_object() {
                    for k in obj.keys().collect::<BTreeSet<_>>() {
                        if manifest_impact::app_key(k).is_none() {
                            push(
                                reasons,
                                "unknown_manifest_key",
                                format!("unclassified key `app.{k}` fails closed"),
                                Some("app.json"),
                                Some(format!("/app/{k}")),
                            );
                        }
                    }
                }
            }
            Some(ManifestImpact::Scoped) if key == "host" => classify_host(value, reasons),
            Some(ManifestImpact::Scoped) => {}
            Some(ManifestImpact::StampPayload) => match key.as_str() {
                "deploy" => {
                    if let Some(mode) = value.pointer("/store/ios").and_then(|v| v.as_str()) {
                        if mode != "0" {
                            push(
                                reasons,
                                "ota_store_requires_native_binary",
                                format!(
                                    "deploy.store.ios = {mode:?} links the OTA store (LLP 1172.014 E1)"
                                ),
                                Some("app.json"),
                                Some("/deploy/store/ios".into()),
                            );
                        }
                    }
                }
                "typescript" | "env" if !template.has_ibex_runtime() => {
                    push(
                        reasons,
                        "ibex_runtime_unlinked",
                        format!("`{key}` requires runtime/ibex3 in host surface_set (LLP 1208)"),
                        Some("app.json"),
                        Some(format!("/{key}")),
                    );
                }
                _ => {}
            },
            Some(ManifestImpact::NativeBinary)
                if key == "start_url" && (!routed || matches!(value.as_str(), Some("" | "/"))) => {}
            Some(ManifestImpact::NativeBinary) if key == "packages" && unused_local_packages => {}
            Some(ManifestImpact::NativeBinary) => {
                classify_native_key(manifest, key, value, reasons)
            }
        }
    }
}

fn classify_host(value: &serde_json::Value, reasons: &mut Vec<NativeReason>) {
    let Some(host_obj) = value.as_object() else {
        return;
    };
    for (plat, plat_val) in host_obj.iter().collect::<BTreeMap<_, _>>() {
        match manifest_impact::host_platform(plat) {
            None => push(
                reasons,
                "unknown_manifest_key",
                format!("unclassified key `host.{plat}` fails closed"),
                Some("app.json"),
                Some(format!("/host/{plat}")),
            ),
            Some(ManifestImpact::Scoped) if plat == "ios" => {
                if let Some(ios) = plat_val.as_object() {
                    for (k, v) in ios.iter().collect::<BTreeMap<_, _>>() {
                        match manifest_impact::host_ios_key(k) {
                            None => push(
                                reasons,
                                "unknown_manifest_key",
                                format!("unclassified key `host.ios.{k}` fails closed"),
                                Some("app.json"),
                                Some(format!("/host/ios/{k}")),
                            ),
                            Some(ManifestImpact::NativeBinary)
                                if k == "infoPlist" || k == "entitlements" =>
                            {
                                push(
                                    reasons,
                                    "raw_plist_or_entitlements_refused",
                                    format!("raw `host.ios.{k}` dictionaries are refused"),
                                    Some("app.json"),
                                    Some(format!("/host/ios/{k}")),
                                );
                            }
                            Some(ManifestImpact::NativeBinary)
                                if (k == "backgroundModes"
                                    && v.as_array().is_some_and(Vec::is_empty))
                                    || (k == "webBrowser" && v.as_bool() == Some(false)) => {}
                            Some(ManifestImpact::NativeBinary) => {
                                push(
                                    reasons,
                                    "manifest_native_binary",
                                    format!("`host.ios.{k}` requires a native iOS binary"),
                                    Some("app.json"),
                                    Some(format!("/host/ios/{k}")),
                                );
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
            Some(_) => {}
        }
    }
}

fn classify_native_key(
    manifest: &contract::Manifest,
    key: &str,
    value: &serde_json::Value,
    reasons: &mut Vec<NativeReason>,
) {
    match key {
        "rust" if manifest.rust_mode("ios", true).ok() == Some("off") => {}
        "link" => {
            if let Some(arr) = value.as_array() {
                if arr.is_empty() {
                    return;
                }
                if arr.iter().any(|v| v.as_str() == Some("sqlite")) {
                    push(
                        reasons,
                        "sqlite_unlinked",
                        "`link` requests `sqlite`, excluded from prebuilt hosts (rules/DEFERRED.md)",
                        Some("app.json"),
                        Some("/link".into()),
                    );
                    return;
                }
            }
            push(
                reasons,
                "manifest_native_binary",
                format!("`link` requests native capabilities: {value}"),
                Some("app.json"),
                Some("/link".into()),
            );
        }
        "worlds" if value.as_object().is_some_and(|m| m.is_empty()) => {}
        "modules" | "launch" | "widgets" | "live_activities" | "shortcuts" | "file_handlers"
        | "protocol_handlers" | "data"
            if value.as_array().is_some_and(Vec::is_empty) => {}
        _ => push(
            reasons,
            "manifest_native_binary",
            format!("`{key}` requires a native iOS binary"),
            Some("app.json"),
            Some(format!("/{key}")),
        ),
    }
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    template: &HostTemplate,
    unused_local_packages: bool,
    reasons: &mut Vec<NativeReason>,
) -> Result<(), StampError> {
    for entry in sorted_entries(dir)? {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if s.starts_with('.') || matches!(s, "target" | "node_modules") {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| StampError::new("stamp.io", format!("stat `{}`: {e}", path.display())))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        if meta.is_dir() {
            if dir == root && s == "modules" && unused_local_packages {
                continue;
            }
            if dir == root && matches!(s, "modules" | "worlds") {
                push(
                    reasons,
                    "native_module_dir",
                    format!("native directory `{rel}/`"),
                    Some(&rel),
                    None,
                );
            } else {
                scan_dir(root, &path, template, unused_local_packages, reasons)?;
            }
        } else if meta.is_file() {
            if dir == root && s == "app.ts" && !template.has_ibex_runtime() {
                push(
                    reasons,
                    "ibex_runtime_unlinked",
                    "app.ts requires runtime/ibex3 in host surface_set",
                    Some("app.ts"),
                    None,
                );
            }
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "swift" | "m" | "mm" | "c" | "cpp"))
            {
                push(
                    reasons,
                    "native_source_file",
                    format!("native source file `{rel}`"),
                    Some(&rel),
                    None,
                );
            }
        }
    }
    Ok(())
}

// A local link can satisfy only the named gaps in the stamp template. In particular
// the simulator template has a different engine from the module host.
fn module_link(plan: &Plan, reasons: &[NativeReason]) -> bool {
    let packages = plan.package_extensions();
    if !packages.values().any(|id| id.starts_with("local/"))
        || packages.values().any(|id| {
            !id.starts_with("local/") && *id != exact_core_plan::clipboard_identity::PACKAGE_ID
        })
        || exact_core_link::admit_ios(plan, false).is_err()
        || plan
            .nodes
            .iter()
            .any(|n| n.node_type == exact_schema::NodeType::Image as u8)
        || exact_core_link::plan_uses_video(plan)
        || exact_core_link::plan_uses_material(plan)
        || exact_core_link::plan_uses_native_tab_bar(plan)
        || exact_core_link::plan_uses_custom_fonts(plan)
    {
        return false;
    }
    reasons.iter().all(|r| match r.kind.as_str() {
        "native_module_dir" => r.path.as_deref() == Some("modules"),
        "manifest_native_binary" => {
            matches!(
                r.key.as_deref(),
                Some("/apple" | "/grants" | "/packages" | "/protocol_handlers")
            )
        }
        "surface_not_linked"
        | "native_views_unsupported"
        | "svg_vectors_unsupported"
        | "clipboard_writer_unlinked"
        | "core_engine_unsupported" => true,
        _ => false,
    })
}

/// Stamped and resident hosts cannot link the app's signed bootstrap.
pub fn unlinked_delivery(plan: &Plan) -> Option<(&'static str, &'static str)> {
    let key =
        if exact_core_plan::any_command(plan, |name, _| name == exact_core_plan::DELIVERY_CHECK) {
            exact_core_plan::DELIVERY_CHECK_KEY
        } else if plan.resources.iter().any(|row| {
            plan.str(row.source) == "exactDelivery"
                && plan
                    .type_(row.ty)
                    .fields
                    .iter()
                    .any(|id| plan.str(plan.field(id).name) == "checkStatus")
        }) {
            "resource.exactDelivery"
        } else {
            return None;
        };
    Some((key, "To use deliveryCheck() or checkStatus on iOS, add a signed delivery.json beside app.contract and build a standalone app."))
}

/// An initial end position requires a host that answers placement requests
/// (LLP 1172.002.001). Following later appends is independent.
pub fn unlinked_list_placement(plan: &Plan) -> Option<(&'static str, &'static str)> {
    exact_core_plan::lists::starts_at_end(plan).then_some((
        "list.window-policy",
        r#"Opening a list with scroll-start="end" requires a per-app UIKit link with list placement. Use scroll-start="start" on this host."#,
    ))
}

/// A shared host has no session wake reader (LLP 1172.008.001 D2).
pub fn unlinked_wakelock(plan: &Plan) -> Option<(&'static str, &'static str)> {
    exact_core_plan::wakelock_required(plan).then_some((
        "prop.wakelock",
        "Omit `wakelock` or build a standalone UIKit app with a wake reader.",
    ))
}

/// The shared shell has no per-window orientation reader (LLP 1172.008.001 D3).
pub fn unlinked_orientationlock(plan: &Plan) -> Option<(&'static str, &'static str)> {
    exact_core_plan::orientationlock_required(plan).then_some((
        "prop.orientationlock",
        "Omit `orientationlock` or build a standalone UIKit app with an orientation reader.",
    ))
}

fn uses_any_prop(plan: &Plan, props: &[exact_schema::PropId]) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Prop && props.iter().any(|&prop| prop as u16 == b.id))
}

/// Only a linked UIKit host installs controller preferences (LLP 1105).
pub fn system_bars(plan: &Plan) -> bool {
    use exact_schema::PropId;
    uses_any_prop(plan, &[PropId::StatusBarStyle, PropId::SystemBarsHidden])
}

fn contract_reason(out: &mut Vec<NativeReason>, kind: &str, detail: impl Into<String>) {
    push(out, kind, detail, Some("app.contract"), None);
}

pub const TOUCH_ACTION_HINT: &str = r#"Use a literal `touch-action` value. "auto" leaves scrolling to UIKit, "none" blocks it, "pan-x" allows left and right, and "pan-y" allows up and down."#;

/// Keep the binding so a host refusal can replace the engine's generic computed-style error.
pub fn touch_action_refusal(
    plan: &Plan,
    node: u32,
    style: &str,
) -> Option<(exact_plan::BindingsId, String)> {
    let action = StyleId::TouchAction;
    if style != action.name() {
        return None;
    }
    let id = plan.node(NodesId(node)).bindings.iter().find(|&id| {
        let b = plan.binding(id);
        b.kind == BindingKind::Style
            && b.id == action as u16
            && !exact_core_plan::presentation::carries(plan, &b)
    })?;
    let b = plan.binding(id);
    if let Some(value) = exact_core_plan::literal_value(plan, &b) {
        let word = value.as_str()?;
        let message = format!("UIKit does not support `touch-action={word:?}`.");
        return Some((id, message));
    }
    let mut choices = BTreeSet::new();
    let closed = exact_core_plan::closed_string_words(plan, &b, |word| {
        if let Some(action) = exact_schema::TouchAction::from_name(word) {
            choices.insert(format!("{:?}", action.name()));
        }
    });
    let mut message = String::from("UIKit cannot use a computed `touch-action`.");
    if closed && !choices.is_empty() {
        let values = choices.into_iter().collect::<Vec<_>>().join(" or ");
        message.push_str(&format!(" This expression can select {values}."));
    }
    Some((id, message))
}

fn classify_plan(
    plan: &Plan,
    map: &contract::SourceMap,
    app_dir: &Path,
    template: &HostTemplate,
    reasons: &mut Vec<NativeReason>,
) -> Result<(), StampError> {
    if let Some(message) = crate::popovers::inspect(plan, |_, _| false).message() {
        contract_reason(reasons, "uikit_popover_unsupported", message);
    }
    for refusal in crate::kinds::kind_refusals(plan, true) {
        contract_reason(reasons, "uikit_kind_unsupported", refusal.message());
    }
    for (kind, check) in [
        ("delivery_check_unlinked", unlinked_delivery(plan)),
        ("list_placement_unlinked", unlinked_list_placement(plan)),
        ("orientationlock_unlinked", unlinked_orientationlock(plan)),
        ("wakelock_unlinked", unlinked_wakelock(plan)),
    ] {
        if let Some((_, message)) = check {
            contract_reason(reasons, kind, message);
        }
    }
    if uses_any_prop(plan, &exact_schema::safe_area::SCROLL_PROPERTIES) {
        contract_reason(
            reasons,
            "scroll_policy_unlinked",
            "Authored scroll insets require a per-app UIKit link.",
        );
    }
    if uses_any_prop(plan, &exact_schema::safe_area::MARGIN_PROPERTIES)
        || uses_any_prop(
            plan,
            &[exact_schema::PropId::RespectsSystemMinimumLayoutMargins],
        )
    {
        contract_reason(
            reasons,
            "view_margins_unlinked",
            "View margins require a per-app UIKit link.",
        );
    }
    if system_bars(plan) {
        contract_reason(
            reasons,
            "system_bars_unlinked",
            "Status bar style and system bar visibility require a per-app UIKit link.",
        );
    }
    if crate::gesture::needs_gesture_bridge(plan) {
        let detail = format!(
            "host `{}` lacks the native gesture bridge for gesture programs, drag handles and reorder lists",
            template.id
        );
        contract_reason(reasons, "gesture_bridge_unsupported", detail);
    }
    let app_sources: Vec<&str> = plan
        .sources
        .iter()
        .map(|s| plan.str(s.name))
        .filter(|n| {
            plan.fetch_named(n).is_none()
                && plan.module_named(n).is_none()
                && !exact_plan::runner_owned_source(n)
        })
        .collect();
    if !app_sources.is_empty() {
        let path = app_dir
            .join("data/Cargo.toml")
            .is_file()
            .then_some("data/Cargo.toml");
        push(
            reasons,
            "app_data_source",
            format!("plan queries custom data sources {app_sources:?}"),
            path,
            None,
        );
    }
    if plan
        .nodes
        .iter()
        .any(|n| n.node_type == exact_schema::NodeType::Canvas as u8)
    {
        contract_reason(
            reasons,
            "canvas_surface",
            "plan uses Canvas nodes requiring an app-linked drawer or world crate",
        );
    }
    let core = template.engine == "core";
    let linked = |package, symbol| !core || template.supports_surface(package, symbol);
    let link_error = |feature: &str| format!("host `{}` does not yet link {feature}", template.id);
    if crate::vectors::needed(plan) {
        if !linked("exact/vectors", "svg") {
            contract_reason(
                reasons,
                "svg_vectors_unsupported",
                link_error("SVG vectors"),
            );
        } else if let Err(err) = crate::vectors::bake(plan) {
            contract_reason(
                reasons,
                "svg_bake_refused",
                format!("SVG bake refused: {err}"),
            );
        }
    }
    let images = linked("exact/images", "image");
    if !images
        && plan
            .nodes
            .iter()
            .any(|n| n.node_type == exact_schema::NodeType::Image as u8)
    {
        contract_reason(reasons, "images_unsupported", link_error("image loading"));
    }
    if exact_core_link::plan_uses_video(plan) && !linked("exact/video", "video") {
        contract_reason(
            reasons,
            "video_unsupported",
            link_error("native video playback"),
        );
    }
    if exact_core_link::plan_uses_native_views(plan)
        && !linked("exact/native-views", "native-views")
    {
        push(
            reasons,
            "native_views_unsupported",
            format!(
                "host `{}` cannot stamp app-owned Swift native views; build from source with `modules/apple/*.swift`",
                template.id
            ),
            Some("modules/apple"),
            None,
        );
    }
    if exact_core_plan::needs_button_metrics(plan) {
        contract_reason(reasons, "button_metrics_required", "A literal -exact-control-size needs a per-app archive with the button metrics for this plan.");
    }
    if exact_core_link::plan_uses_material(plan) && !linked("exact/material", "material") {
        contract_reason(
            reasons,
            "material_unsupported",
            link_error("native glass/material views"),
        );
    }
    if exact_core_link::plan_uses_native_tab_bar(plan) && !linked("exact/tab-bar", "tab-bar") {
        contract_reason(
            reasons,
            "tab_bar_unsupported",
            link_error("native UITabBarController projection"),
        );
    }
    if (exact_core_link::plan_uses_custom_fonts(plan)
        || !crate::plist::collect_bundled_fonts(app_dir, plan).is_empty())
        && !linked("exact/fonts", "fonts")
    {
        contract_reason(
            reasons,
            "custom_fonts_unsupported",
            link_error("custom font stack registration"),
        );
    }
    for h in &plan.hatches {
        contract_reason(
            reasons,
            "native_hatch",
            format!("plan declares native hatch `{}`", plan.str(h.word)),
        );
    }
    check_surfaces(plan, template, reasons);
    for (node, style) in uikit_style_refusals(plan) {
        let mut path = "app.contract";
        let detail = if let Some((id, message)) = touch_action_refusal(plan, node, style) {
            let b = plan.binding(id);
            let detail = format!("{message} {TOUCH_ACTION_HINT}");
            if let Some((file, span)) = map.binding_source(node as usize, b.kind, b.id) {
                path = file
                    .strip_prefix(map.compiled_app_root())
                    .ok()
                    .and_then(Path::to_str)
                    .unwrap_or(path);
                format!("{path}:{}:{}: {detail}", span.line, span.col)
            } else {
                detail
            }
        } else {
            format!("UIKit cannot present style `{style}` on plan node {node}")
        };
        push(reasons, "uikit_style_unsupported", detail, Some(path), None);
    }
    let column = template.parse_style_column()?;
    let links = if images {
        exact_core_link::dynamic_images(column)
    } else {
        exact_core_link::dynamic(column)
    };
    let admission = links
        .admit_on(AdmissionHost::UIKit, plan, |_, _| {})
        .and_then(|mut report| {
            // The resident simulator has its own engine surface but projects the
            // same UIKit style values as the device host.
            if !core {
                report
                    .missing
                    .retain(|key, _| key.starts_with("value.style."));
            }
            exact_core_plan::require_supported::<
                { exact_core_link::dynamic(exact_core_plan::StyleColumn::Web).selection() },
            >(&report)
        });
    if let Err(err) = admission {
        let kind = if core {
            "core_engine_unsupported"
        } else {
            "uikit_style_unsupported"
        };
        contract_reason(reasons, kind, err);
    }
    Ok(())
}

fn check_surfaces(plan: &Plan, template: &HostTemplate, reasons: &mut Vec<NativeReason>) {
    let mut entries = BTreeSet::new();
    let mut add = |pkg: &str, kind: &str, sym: &str, digest: &str| {
        if !pkg.is_empty() {
            entries.insert(SurfaceEntry {
                package_id: pkg.into(),
                provider: "ios".into(),
                slice: "default".into(),
                symbol_kind: kind.into(),
                view_commands: vec![],
                symbol_name: sym.into(),
                target_schema_digest: digest.into(),
            });
        }
    };
    for m in &plan.modules {
        add(
            plan.str(m.package),
            "operation",
            plan.str(m.extension),
            plan.str(m.declared),
        );
    }
    for e in &plan.module_events {
        add(
            plan.str(e.package),
            "event",
            plan.str(e.extension),
            plan.str(e.declared),
        );
    }
    for v in &plan.views {
        add(plan.str(v.package), "view", plan.str(v.tag), "");
    }
    if entries.is_empty() {
        return;
    }
    let cand = ArtifactSurfaceSet {
        artifact_kind: ArtifactKind::MainExecutable,
        artifact_id: template.surface_set.artifact_id.clone(),
        entries,
        surface_digest: String::new(),
    };
    if let Err(violations) =
        check_ota_containment(std::slice::from_ref(&template.surface_set), &[cand])
    {
        for v in violations {
            contract_reason(reasons, "surface_not_linked", v.reason);
        }
    }
}

pub use exact_core_plan::ancestor_nodes;

/// All plan node indices that are SVG roots lowered by `exact_vector` or descendants of one,
/// crossing conditional arms, `component_uses`, and `component_slots`.
pub fn vector_sites(plan: &Plan) -> BTreeSet<u32> {
    let (records, _) = exact_vector::lower::lower_plan(plan, None);
    vector_descendants(plan, records.into_iter().map(|r| r.site).collect())
}

/// At admission every SVG subtree answers to the vector compiler, including a refused drawing.
pub fn authored_vector_sites(plan: &Plan) -> BTreeSet<u32> {
    let roots = plan.nodes.iter().enumerate().filter_map(|(i, node)| {
        (node.node_type == exact_schema::NodeType::Svg as u8).then_some(i as u32)
    });
    vector_descendants(plan, roots.collect())
}

fn vector_descendants(plan: &Plan, mut sites: BTreeSet<u32>) -> BTreeSet<u32> {
    if sites.is_empty() {
        return sites;
    }
    // Propagate in plan order. An arm can only enter a marked subtree
    // through a region, a component use or a slot rooted in that subtree.
    let mut ordered = true;
    for (i, node) in plan.nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            if parent.0 as usize >= i {
                ordered = false;
                break;
            }
            if sites.contains(&parent.0) {
                sites.insert(i as u32);
            }
        }
    }
    let mut boundaries = plan
        .regions
        .iter()
        .filter_map(|r| r.parent)
        .chain(plan.component_uses.iter().filter_map(|u| u.parent))
        .chain(plan.component_slots.iter().filter_map(|s| s.parent));
    if ordered && !boundaries.any(|p| sites.contains(&p.0)) {
        return sites;
    }
    (0..plan.nodes.len() as u32)
        .filter(|id| {
            ancestor_nodes(plan, Some(NodesId(*id)), None)
                .into_iter()
                .any(|nid| sites.contains(&nid.0))
        })
        .collect()
}

pub fn has_heading(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
        b.kind == BindingKind::Prop && u32::from(b.id) == exact_scene::UIKIT_HEADING_PROPERTY
    })
}

pub fn container_nodes(plan: &Plan) -> impl Iterator<Item = NodesId> + '_ {
    plan.nodes
        .iter()
        .filter_map(|node| node.parent)
        .chain(plan.regions.iter().filter_map(|region| region.parent))
        .chain(plan.component_uses.iter().filter_map(|u| u.parent))
        .chain(plan.component_slots.iter().filter_map(|sl| sl.parent))
}

// UIKit takes each run’s paragraph settings from the enclosing label.
// Selection supports automatic hyphenation but takes over the baselines used for trimming.
fn owns_paragraph(plan: &Plan, node: &NodesRow, style: StyleId) -> bool {
    use exact_schema::NodeType;
    let selected = |id| exact_core_plan::selection_binding(plan, &plan.binding(id));
    ancestor_nodes(plan, node.parent, node.arm)
        .into_iter()
        .all(|id| {
            let parent = plan.node(id);
            match NodeType::from_wire(parent.node_type) {
                Some(NodeType::Text | NodeType::Control | NodeType::TextInput) => false,
                _ if style == StyleId::TextBoxTrim => !parent.bindings.iter().any(selected),
                _ => !exact_core_plan::button_box(plan, &parent),
            }
        })
}

/// The vector record draws the contents of an SVG. Its root view still
/// owns rotation, the scale pivot and layout transitions.
pub fn uikit_style_nodes(
    plan: &Plan,
    vectors: BTreeSet<u32>,
) -> impl Iterator<Item = (usize, NodesRow, impl Iterator<Item = BindingsRow> + '_)> + '_ {
    plan.nodes.iter().enumerate().filter_map(move |(i, n)| {
        let vector = vectors.contains(&(i as u32));
        if vector && n.node_type != exact_schema::NodeType::Svg as u8 {
            return None;
        }
        let styles = n
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(move |b| {
                b.kind == BindingKind::Style
                    && (!vector
                        || exact_core_plan::presentation::rotates(b)
                        || b.id == StyleId::TransformOrigin as u16
                        || b.id == StyleId::LayoutTransition as u16)
            });
        Some((i, n, styles))
    })
}

/// Both UIKit preflights reuse a node’s rotation check for its angle and axis.
pub fn uikit_node_style<'p>(
    plan: &'p Plan,
    site: NodesId,
    opt_outs: &'p StyleOptOuts<'_, { u32::MAX }>,
) -> impl FnMut(&BindingsRow, bool) -> (&'static str, bool) + 'p {
    use exact_core_plan::presentation;
    let node = plan.node(site);
    let opt_out = opt_outs.for_node(node);
    let mut rotation = None;
    move |binding, glyph_conflict| {
        let id = binding.id.into();
        let (name, carried, heading_only, _) =
            exact_scene_images::uikit_style(id).expect("plan style row");
        let eligible = if presentation::rotates(binding) {
            *rotation.get_or_insert_with(|| presentation::rotation_on_node::<true>(plan, &node))
        } else {
            binding.id != StyleId::LayoutTransition as u16
                || !presentation::may_have_gesture(plan, &node)
        };
        let carried = carried
            || (eligible && presentation::carries(plan, binding))
            || presentation::scale_origin(plan, &node, binding)
            || exact_scene::uikit_style(id).is_some_and(|r| r.1)
            || native_row_default(plan, &node, binding, glyph_conflict)
            || (id == StyleId::TextBoxTrim as u32
                && !glyph_conflict
                && node.node_type == exact_schema::NodeType::Text as u8
                && !exact_core_plan::selectable_text::<{ u32::MAX }>(plan, site)
                && !container_nodes(plan).any(|parent| parent == site)
                && owns_paragraph(plan, &node, StyleId::TextBoxTrim))
            || opt_out(binding) == Some(true)
            || exact_core_plan::selectable_group(plan, site, binding)
            || (exact_core_plan::selection_binding(plan, binding)
                && exact_core_plan::selectable_text::<{ u32::MAX }>(plan, site))
            || exact_core_plan::visibility::carried(plan, &node, binding)
            || (heading_only && has_heading(plan, &node));
        (name, carried)
    }
}

pub fn uikit_style_refusals(plan: &Plan) -> Vec<(u32, &'static str)> {
    let opt_outs = StyleOptOuts::<{ u32::MAX }>::new(plan, AdmissionHost::UIKit);
    uikit_style_nodes(plan, authored_vector_sites(plan))
        .flat_map(|(i, _, styles)| {
            let mut style = uikit_node_style(plan, NodesId(i as u32), &opt_outs);
            styles.filter_map(move |b| {
                let (name, carried) = style(&b, false);
                (!carried).then_some((i as u32, name))
            })
        })
        .chain(exact_core_plan::presentation::invalid_handles(plan))
        .collect()
}

/// A label can request the same wrapping and hyphenation as a standard row.
pub fn native_row_default(
    plan: &Plan,
    node: &NodesRow,
    b: &BindingsRow,
    glyph_conflict: bool,
) -> bool {
    use exact_schema::{metrics, MetricValue, NodeType};
    if b.kind != BindingKind::Style {
        return false;
    }
    let Some(id) = exact_core_plan::direct(&plan.code_at(b.expr), exact_plan::Opcode::Str) else {
        return false;
    };
    let value = plan.str(exact_plan::StrId(id));
    let label = || {
        node.node_type == NodeType::Text as u8
            && exact_core_plan::theme_fixed_literal(plan, value).is_none()
    };
    match (StyleId::from_bit(u32::from(b.id)), b.written) {
        (Some(StyleId::OverflowWrap), written) => value == "break-word" && (!written || label()),
        (Some(StyleId::Hyphens), written) if !glyph_conflict => match value {
            "auto" => !written || (label() && owns_paragraph(plan, node, StyleId::Hyphens)),
            "none" => written && label(),
            _ => false,
        },
        (Some(StyleId::CornerShape), false) => metrics::named(value).is_some_and(|metric| {
            matches!(
                metrics::value(metric, metrics::Column::Web),
                MetricValue::Text("unset")
            )
        }),
        _ => false,
    }
}
