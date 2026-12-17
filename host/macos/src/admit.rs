//! Pure shared macOS target admission check (`LLP 1258.003` D4.2/D4.3, `P11`).
//!
//! Invoked by both `exact build macos` (`build_app`) and `exact check macos` so target-specific
//! refusals share one single source of truth without spawning `cargo` or `swiftc`.

use crate::{build::select_for_plan, MacosAppConfig};
pub use exact_apple_tool::admit::format_refusal_guidance;
use exact_core_plan::AdmissionSite;
use exact_plan::{BindingsRow, Plan};
use std::collections::BTreeSet;
use std::path::Path;

/// One structured macOS target admission refusal with actionable guidance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacosAdmissionRefusal {
    pub key: Option<String>,
    pub sites: BTreeSet<AdmissionSite>,
    pub message: String,
    pub guidance: Option<String>,
}

/// The AppKit product starts a collection with an installation-scoped directory.
pub fn admit_collection(compiled: &contract::CompiledCollection) -> Result<(), String> {
    exact_origin_start::check_installation_directory(&compiled.plan, &compiled.directory)
        .map_err(|failure| failure.message())
}

fn opacity_keyframes(plan: &Plan, binding: &BindingsRow) -> bool {
    use exact_core_plan::Declaration;
    let supported = |d: &Declaration| match d {
        Declaration::EmptyAnim(_) => true,
        Declaration::KeyframeAnims(list) => list.entries().iter().all(|entry| {
            entry.stops.iter().all(|s| {
                s.translate.is_none()
                    && s.scale.is_none()
                    && s.rotate.is_none()
                    && s.background.is_none()
            })
        }),
        _ => false,
    };
    let parse = exact_core_link::parse_style;
    if let Some(value) = exact_core_plan::literal_value(plan, binding) {
        return parse(plan, binding, &value).as_ref().is_some_and(supported);
    }
    exact_core_plan::guarded_forms::<{ exact_core_plan::GUARD_CALLS }>(plan, binding, parse)
        .is_some_and(|forms| forms.iter().all(|(_, d)| supported(d)))
}

fn presentation_refusals(plan: &Plan) -> (Vec<MacosAdmissionRefusal>, bool) {
    let mut out = Vec::new();
    let mut report = |sites: BTreeSet<_>, key: &str, message: &str, repair: &str| {
        if sites.is_empty() {
            return false;
        }
        out.push(MacosAdmissionRefusal {
            sites,
            key: Some(format!("host.macos.{key}")),
            message: message.into(),
            guidance: Some(repair.into()),
        });
        true
    };
    report(
        exact_core_link::refresh_sites(plan).collect(),
        "pull-to-refresh",
        "macOS native host does not yet present pull-to-refresh (`refresh=` / `refreshing=`)",
        "remove `refresh=`/`refreshing=` on macOS or target iOS",
    );
    let presses = report(
        exact_core_link::press_feedback_bindings(plan).map(AdmissionSite::Binding).collect(),
        "press-feedback",
        "macOS native host does not yet present tactile press feedback (`Table::PressFeedback`)",
        "remove press-feedback styles (`-exact-press-opacity` / `:active` scale/opacity/background) or target iOS",
    );
    let animations = report(
        exact_core_link::animation_bindings(plan)
            .filter(|id| !opacity_keyframes(plan, &plan.binding(*id)))
            .map(AdmissionSite::Binding)
            .collect(),
        "keyframe-animations",
        "macOS native host supports only opacity tracks in CSS keyframe animations (`Table::KeyframeAnim`)",
        "use opacity keyframes with fixed timing choices or target iOS",
    );
    if exact_core_link::plan_uses_vectors(plan) {
        let (_, issues) = exact_vector::lower::lower_catalogue(plan, None, false);
        for issue in issues {
            let node = exact_plan::NodesId(issue.site);
            let site = match issue.binding {
                Some(id) => AdmissionSite::NodeBinding(node, id),
                None => AdmissionSite::Node(node),
            };
            out.push(MacosAdmissionRefusal {
                sites: BTreeSet::from([site]),
                key: Some("host.macos.vector".into()),
                message: format!("macOS cannot draw this SVG ({}). {}", issue.what, issue.fix),
                guidance: Some(issue.fix),
            });
        }
    }
    (out, presses || animations)
}

/// Checks whether `plan` at `app_dir` is admitted for native macOS without invoking Cargo or Swift.
pub fn admit_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> Result<(), Vec<MacosAdmissionRefusal>> {
    check_macos_plan(plan, app_dir, is_origin, true)
}

fn check_clipboard(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> Result<(), MacosAdmissionRefusal> {
    if !exact_core_plan::clipboard_writer_required(plan) {
        return Ok(());
    }
    let result = if is_origin {
        Err("copyText requires a standalone AppKit product with the clipboard writer linked".into())
    } else {
        contract::Manifest::read(app_dir).and_then(|manifest| {
            exact_apple_tool::build::clipboard::clipboard_writer(plan, &manifest.json).map(|_| ())
        })
    };
    result.map_err(|message| MacosAdmissionRefusal {
        key: Some("command.copyText".into()),
        sites: BTreeSet::new(),
        message,
        guidance: None,
    })
}

pub(super) fn plan_refusals(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> (Vec<MacosAdmissionRefusal>, bool) {
    use exact_apple_tool::admit::{inactive_site, last_prop};
    use exact_scene::{Host, Role};
    use exact_schema::{NodeType, PropId};

    let mut refusals = std::collections::BTreeMap::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        let id = exact_plan::NodesId(i as u32);
        let mut refuse = |key: String, message: String, repair: &str| {
            if inactive_site(plan, id) {
                return;
            }
            let r = refusals
                .entry(key.clone())
                .or_insert_with(|| MacosAdmissionRefusal {
                    key: Some(key),
                    sites: BTreeSet::new(),
                    message,
                    guidance: Some(repair.into()),
                });
            r.sites.insert(AdmissionSite::Node(id));
        };
        if node.node_type == NodeType::TextInput as u8 {
            if let Some(word) = last_prop(plan, &node, PropId::Type)
                .and_then(|b| exact_core_plan::native_tables::unsupported_field_type(plan, &b))
            {
                refuse(
                    format!("host.macos.unpresented-field.{word}"),
                    format!("AppKit cannot present input type={word:?}"),
                    "Use a text field or an app-owned native view for this control.",
                );
            }
        }
        let Some(binding) = last_prop(plan, &node, PropId::AccessibilityRole) else {
            continue;
        };
        let native = (node.node_type == NodeType::Control as u8)
            .then(|| exact_apple_tool::selection::control_kind(plan, &node))
            .flatten()
            .and_then(|control| exact_scene::kind_of_schema(NodeType::Control, Some(control)))
            .map(|kind| kind.role());
        let repair = "Choose a role presented by AppKit in scene/tables/scene.json.";
        let closed = exact_core_plan::closed_string_words(plan, &binding, |word| {
            match Role::authored(word) {
                Ok(Some(role)) if !role.presented(Host::Appkit) && native != Some(role) => refuse(
                    format!("host.macos.unpresented-role.{}", role.name()),
                    format!("AppKit cannot present role={:?}", role.name()),
                    repair,
                ),
                Err(why) => refuse("host.macos.invalid-role".into(), why, repair),
                _ => {}
            }
        });
        if !closed {
            refuse(
                "host.macos.unproven-role".into(),
                "AppKit needs a closed set of role values.".into(),
                "Use a literal role or a choice between literal roles supported by AppKit.",
            );
        }
    }
    let (mut out, has_motion) = presentation_refusals(plan);
    out.extend(refusals.into_values());
    out.extend(check_clipboard(plan, app_dir, is_origin).err());
    (out, has_motion)
}

/// Check AppKit presentation even when shared engine diagnostics already explain a link refusal.
pub fn check_macos_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
    check_links: bool,
) -> Result<(), Vec<MacosAdmissionRefusal>> {
    let validation = MacosAppConfig::load(app_dir).and_then(|config| {
        config.validate_workspace(plan)?;
        crate::resources::plan(app_dir)?;
        crate::launch::sources(app_dir, &config.launch)?;
        crate::reader::documents(plan, app_dir, is_origin)?;
        Ok(config)
    });
    let general = |message| {
        vec![MacosAdmissionRefusal {
            sites: BTreeSet::new(),
            key: None,
            message,
            guidance: None,
        }]
    };
    let config = validation.map_err(general)?;
    exact_apple_tool::build::native_views::local::check_macos(plan, app_dir).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| MacosAdmissionRefusal {
                sites: error.node.into_iter().map(AdmissionSite::Node).collect(),
                key: None,
                message: error.message,
                guidance: None,
            })
            .collect::<Vec<_>>()
    })?;
    crate::calls::compile(plan, app_dir, &config, is_origin, false).map_err(general)?;
    if config.store {
        crate::calls::store_package(app_dir, false).map_err(general)?;
    }
    let (mut refusals, has_motion_refusal) = plan_refusals(plan, app_dir, is_origin);
    if check_links && !is_origin {
        let selected = select_for_plan(plan, &config, false);
        if let Err(err) = exact_core_link::emit_appkit(
            plan,
            selected.archive_plan.images,
            selected.archive_plan.tier2,
            selected.native_hints || has_motion_refusal,
            selected.scene_admission,
        ) {
            let raw = err.to_string();
            let (key, guidance) = format_refusal_guidance(&raw);
            let message = match &guidance {
                Some(hint) => {
                    format!("exact-core-link did not admit plan whole: {raw}; fix: {hint}")
                }
                None => format!("exact-core-link did not admit plan whole: {raw}"),
            };
            refusals.push(MacosAdmissionRefusal {
                sites: BTreeSet::new(),
                key,
                message,
                guidance,
            });
        }
    }
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(refusals)
    }
}
