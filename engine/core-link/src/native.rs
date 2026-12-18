use super::{emit_for_with_sites, Admission, AdmissionHost, StyleColumn, DYNAMIC_LITERAL_COLOURS};
use exact_plan::{BindingsId, Plan};
use std::{collections::BTreeSet, fmt::Write};

/// Emit product-scoped links for a target native archive whose `exact_native` /
/// `exact_scene_admission` cfgs are known at build time (independent of the host tool's cfgs).
pub fn emit_native(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
) -> Result<String, String> {
    emit_native_with_colours(p, with_images, tier2, native, scene_admission, false)
}

/// Like [`emit_native`], optionally forcing literal-colour admission (`literal_colours = true`)
/// for target archives compiled with `--cfg exact_no_scene_colours` (`LLP 1252` D2.2).
pub fn emit_native_with_colours(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
    literal_colours: bool,
) -> Result<String, String> {
    let native_cfg = native.then_some(NativeTarget {
        scene_admission: Some(scene_admission),
        host: AdmissionHost::Portable,
    });
    emit_for(
        p,
        false,
        with_images,
        tier2,
        native_cfg,
        literal_colours,
        false,
    )
    .map(|(src, _)| src)
}

#[derive(Clone, Copy)]
pub(super) struct NativeTarget {
    pub scene_admission: Option<bool>,
    pub host: AdmissionHost,
}

/// Select UIKit presentation policies without changing admission for other native hosts.
pub fn emit_uikit(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
) -> Result<String, String> {
    emit_uikit_with_sites(
        p,
        with_images,
        tier2,
        native,
        scene_admission,
        false,
        &mut Vec::new(),
    )
}

/// Use the same admission and feature selection with development expression bodies.
pub fn emit_uikit_development(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
) -> Result<String, String> {
    emit_uikit_with_sites(
        p,
        with_images,
        tier2,
        native,
        scene_admission,
        true,
        &mut Vec::new(),
    )
}

/// Emit the selected archive links and identify paint bindings that lack a reader.
pub fn emit_uikit_with_sites(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
    development: bool,
    paint_gaps: &mut Vec<BindingsId>,
) -> Result<String, String> {
    let target = Some(NativeTarget {
        scene_admission: native.then_some(scene_admission),
        host: AdmissionHost::UIKit,
    });
    paint_gaps.clear();
    emit_for_with_sites(
        p,
        false,
        with_images,
        tier2,
        target,
        true,
        development,
        paint_gaps,
    )
    .map(|(src, _)| src)
}

/// Emit links with the command vocabulary and literal colours of the Mac archive.
pub fn emit_appkit(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
) -> Result<String, String> {
    appkit(p, with_images, tier2, native, scene_admission, false)
}

/// Use the same admission and feature selection with development expression bodies.
pub fn emit_appkit_development(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
) -> Result<String, String> {
    appkit(p, with_images, tier2, native, scene_admission, true)
}

fn appkit(
    p: &Plan,
    with_images: bool,
    tier2: bool,
    native: bool,
    scene_admission: bool,
    development: bool,
) -> Result<String, String> {
    let target = Some(NativeTarget {
        scene_admission: native.then_some(scene_admission),
        host: AdmissionHost::AppKit,
    });
    emit_for(p, false, with_images, tier2, target, true, development).map(|(src, _)| src)
}

/// Android supplies its native selection via the tool's own build configuration.
pub fn emit_module_development(p: &Plan, images: bool, tier2: bool) -> Result<String, String> {
    super::emit_current(p, images, tier2, true)
}

pub(super) fn body_links(p: &Plan, session: bool, development: bool) -> Result<String, String> {
    let mut out = String::from("{\n");
    let mut bodies = BTreeSet::new();
    if session {
        p.each_code(&mut |row| {
            if row.len > 0 {
                bodies.insert(p.code(row));
            }
        });
    }
    // Local packages can relocate every string operand without changing a host feature.
    // Validate the same code as a release, then resolve it from the current plan on boot.
    if session && development {
        for bytes in bodies {
            exact_core_eval::lower(bytes)?;
        }
        out.push_str("exact_core_plan::Links {\n    body: exact_core_plan::Bodies { admits: None, lower: exact_core_eval::lower },\n    opcodes: exact_core_eval::supports,\n");
        return Ok(out);
    }
    if bodies.len() > 4_096 || bodies.iter().map(|b| b.len()).sum::<usize>() > 262_144 {
        capped_bodies(&mut out, bodies)?;
    } else {
        static_bodies(&mut out, bodies)?;
        out.push_str("    fn admits_body(wire: &[u8]) -> bool { linked(wire).is_some() }\n");
        out.push_str(BODY_LINK);
        out.push_str("        if let Some(steps) = linked(wire) { return Ok(steps.to_vec()); }\n");
    }
    out.push_str("        Err(\"unlinked Contract body; regenerate the evaluator links\".into())\n    } },\n    opcodes: |_| true,\n");
    Ok(out)
}

const BODY_LINK: &str = "exact_core_plan::Links {\n    body: exact_core_plan::Bodies { admits: Some(admits_body), lower: |wire| {\n";

fn static_bodies(out: &mut String, bodies: BTreeSet<&[u8]>) -> Result<(), String> {
    // Thousands of overlapping patterns exhaust rustc's pattern checker.
    let indexed = bodies.len() > 256;
    out.push_str("    fn linked(wire: &[u8]) -> Option<&'static [exact_core_eval::Step]> {\n");
    out.push_str(if indexed {
        "        static BODIES: &[(&[u8], &[exact_core_eval::Step])] = &[\n"
    } else {
        "        match wire {\n"
    });
    for bytes in bodies {
        if indexed {
            write!(out, "            (b\"{}\", ", bytes.escape_ascii()).unwrap();
        } else if bytes.len() > 256 {
            // Slice patterns recurse once per byte. Compare long bodies in a guard.
            write!(
                out,
                "        _ if wire == b\"{}\" => Some(",
                bytes.escape_ascii()
            )
            .unwrap();
        } else {
            write!(out, "        {bytes:?} => Some(").unwrap();
        }
        exact_core_eval::write_linked_body(bytes, out)?;
        out.push_str("),\n");
    }
    out.push_str(if indexed {
        r#"        ];
        BODIES.binary_search_by(|(bytes, _)| (*bytes).cmp(wire)).ok().map(|i| BODIES[i].1)
    }
"#
    } else {
        "        _ => None,\n        }\n    }\n"
    });
    Ok(())
}

/// Large products keep one reference per handler instead of one per instruction.
/// Check membership before decoding so even a valid foreign operand is refused.
fn capped_bodies(out: &mut String, bodies: BTreeSet<&[u8]>) -> Result<(), String> {
    let mut handlers = BTreeSet::new();
    for bytes in &bodies {
        exact_core_eval::resolve_symbols(bytes, |op, call, name| {
            handlers.insert((op as u8, call.map(|f| f as u8), name));
        })?;
    }
    let exact_core::vm::bodies::Index {
        directory,
        data,
        hashed,
    } = exact_core::vm::bodies::encode(&bodies)?;
    writeln!(out, "    fn admits_body(wire: &[u8]) -> bool {{\n        exact_core::vm::bodies::contains::<{hashed}>(&{directory:?}, b\"{}\", wire)\n    }}", data.escape_ascii()).unwrap();
    out.push_str(BODY_LINK);
    out.push_str(
        r#"        if admits_body(wire) {
            return exact_core_eval::lower_linked(wire, |op, call| match (op as u8, call.map(|f| f as u8)) {
"#,
    );
    for (op, call, name) in handlers {
        writeln!(
            out,
            "                ({op}, {call:?}) => Some(exact_core_eval::{name}),"
        )
        .unwrap();
    }
    out.push_str("                _ => None,\n            });\n        }\n");
    Ok(())
}

#[test]
fn capped_bodies_check_jump_targets_after_selecting_the_handlers() {
    let mut code = exact_plan::asm::Asm::new();
    let start = code.label();
    code.place(start).jump(start);
    let wire = code.finish();
    let bodies = BTreeSet::from([wire.as_slice()]);
    let err = capped_bodies(&mut String::new(), bodies).unwrap_err();
    assert!(err.contains("backward jump"), "{err}");
}

pub(super) fn clipboard_admission_link(plan: &Plan) -> &'static str {
    if plan
        .modules
        .iter()
        .any(|row| exact_core_plan::clipboard_module(plan, row))
    {
        "Some(exact_core_plan::admit_clipboard::<true>)"
    } else if plan.strings.iter().any(|name| name == "copyText")
        && plan.module_named("copyText").is_none()
        && exact_core_plan::any_command(plan, |name, argc| name == "copyText" && argc == 1)
    {
        "Some(exact_core_plan::admit_clipboard::<false>)"
    } else {
        "None"
    }
}

/// Whether the compiled app needs the built-in clipboard writer and grants its use.
pub fn clipboard_writer(
    plan: &exact_plan::Plan,
    manifest: &serde_json::Value,
) -> Result<bool, String> {
    if !exact_core_plan::clipboard_writer_required(plan) {
        return Ok(false);
    }
    if exact_core_plan::any_command(plan, |name, argc| {
        argc != 1 && exact_core_plan::clipboard_command(plan, name)
    }) {
        return Err("copyText takes one text argument".into());
    }
    let granted = manifest
        .get("grants")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .any(|v| v.as_str() == Some("clipboard.write"));
    if !granted {
        return Err("copyText(text) requires the clipboard.write grant in app.json".into());
    }
    Ok(true)
}

/// Read the app's grant only when its plan uses the clipboard writer.
pub fn app_clipboard_writer(plan: &Plan, manifest: &std::path::Path) -> Result<bool, String> {
    if !exact_core_plan::clipboard_writer_required(plan) {
        return Ok(false);
    }
    let data = match std::fs::read(manifest) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", manifest.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(e) => return Err(format!("{}: {e}", manifest.display())),
    };
    clipboard_writer(plan, &data)
}

/// Inspect and require support under iOS literal-colour admission (`StyleColumn::Ios`,
/// `allow_roles = false`, `role_paint = false`) so macOS build hosts reject plans that an
/// iOS archive would refuse at runtime (`P13`).
pub fn admit_ios(plan: &Plan, with_images: bool) -> Result<Admission, String> {
    let mut links = DYNAMIC_LITERAL_COLOURS;
    if with_images {
        links.property_mask |= exact_core_plan::IMAGES;
    }
    admit_uikit(plan, links)
}

/// The account archive opens its engine with the account door's sources (LLP 1172.026.006 §8).
pub fn admit_ios_account(plan: &Plan) -> Result<Admission, String> {
    let mut links = DYNAMIC_LITERAL_COLOURS;
    links.data = Some(&super::development::ACCOUNT_SOURCES);
    admit_uikit(plan, links)
}

fn admit_uikit(plan: &Plan, links: super::Links) -> Result<Admission, String> {
    let mut links = links.in_column(StyleColumn::Ios);
    links.property_mask |= provider_mask(AdmissionHost::UIKit, plan);
    let admission = links.admit_on(AdmissionHost::UIKit, plan, |_, _| {})?;
    exact_core_plan::require_supported::<{ u32::MAX }>(&admission)?;
    Ok(admission)
}

pub(super) fn emit_for(
    p: &Plan,
    terminal: bool,
    images: bool,
    tier2: bool,
    target: Option<NativeTarget>,
    literal_colours: bool,
    development: bool,
) -> Result<(String, bool), String> {
    emit_for_with_sites(
        p,
        terminal,
        images,
        tier2,
        target,
        literal_colours,
        development,
        &mut Vec::new(),
    )
}

pub const UIKIT_PAINT_REPAIR: &str = r#"Choose supported literal values in every branch. For example, use color-scheme=(scheme == "dark" ? "dark" : "light")."#;

pub(super) fn paint_refusal(p: &Plan, gaps: &[BindingsId]) -> String {
    let fields: std::collections::BTreeSet<_> = gaps
        .iter()
        .filter_map(|&id| {
            exact_kernel_style::StyleId::from_bit(p.binding(id).id.into())
                .map(|style| style.name().replace('_', "-"))
        })
        .collect();
    format!(
        "The specialized iOS product has no paint reader for {}. {UIKIT_PAINT_REPAIR}",
        fields.into_iter().collect::<Vec<_>>().join(", ")
    )
}

pub struct AndroidStyleRefusal {
    pub key: String,
    pub message: String,
    pub repair: String,
    pub sites: BTreeSet<exact_core_plan::AdmissionSite>,
}

/// The canvas receives final translations and opacity, and the width and colour of each edge.
pub fn android_style_refusals(p: &Plan) -> impl Iterator<Item = AndroidStyleRefusal> {
    use exact_core_plan::{binding_closed_values, presentation::transition_text, AdmissionSite};
    use exact_kernel_style::StyleId;
    use exact_motion::{Property, Transitions};
    use std::collections::BTreeMap;

    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    enum Gap {
        Transition(Property),
        OpenTransition,
        BorderPattern,
    }

    let mut gaps = BTreeMap::<Gap, BTreeSet<_>>::new();
    for (index, b) in p.bindings.iter().enumerate() {
        if b.kind != exact_plan::BindingKind::Style {
            continue;
        }
        let site = AdmissionSite::Binding(BindingsId(index as u32));
        if b.id == StyleId::Transition as u16 {
            let known = binding_closed_values(p, &b, |value| {
                let rows = Transitions::parse(transition_text(&value)?).ok()?;
                for property in [Property::Translate, Property::Opacity] {
                    if rows.matching(property).is_some_and(|row| row.starts()) {
                        gaps.entry(Gap::Transition(property))
                            .or_default()
                            .insert(site);
                    }
                }
                Some(())
            });
            if known.is_none() {
                gaps.entry(Gap::OpenTransition).or_default().insert(site);
            }
        } else if super::predicates::border_pattern(p, &b) {
            gaps.entry(Gap::BorderPattern).or_default().insert(site);
        }
    }
    gaps.into_iter().map(|(gap, sites)| {
        let (key, message, repair) = match gap {
            Gap::Transition(property) => {
                let name = property.name();
                (
                    format!("host.android.transition.{name}"),
                    format!("Android cannot animate `{name}` with `transition`."),
                    format!("Omit `transition` for an immediate `{name}` change. For a scale animation, keep only the `scale` entry."),
                )
            }
            Gap::OpenTransition => (
                "host.android.transition".into(),
                "Android cannot check every property in this transition.".into(),
                "Use a literal scale transition or omit `transition`.".into(),
            ),
            Gap::BorderPattern => (
                "host.android.border-pattern".into(),
                "Android draws dashed and dotted borders as solid lines.".into(),
                "Use `solid` for the border style or `none` to hide the border.".into(),
            ),
        };
        AndroidStyleRefusal { key, message, repair, sites }
    })
}

#[test]
fn android_links_refuse_missing_canvas_effects() {
    let canvas = Some(NativeTarget {
        host: AdmissionHost::AndroidCanvas,
        scene_admission: None,
    });
    for (style, reason) in [
        (r#"transition="translate -exact-spring()""#, "translate"),
        (r#"transition="all 1s, translate 0s""#, "opacity"),
        (r#"transition=(on ? "opacity 2s" : "none")"#, "opacity"),
        ("transition=timing", "literal"),
        (r#"border-right-style="dashed""#, "solid"),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state on = false
  state timing = "none"
  action update(value: string):
    timing = value
  view:
    view {style}
"#
        ))
        .unwrap();
        let message = require_presenters(&plan, canvas).expect_err(style);
        assert!(message.contains(reason), "{style} received {message}");
    }
}

/// Check that the selected native target can present every admitted style and control.
pub(super) fn require_presenters(
    p: &Plan,
    native_target: Option<NativeTarget>,
) -> Result<(), String> {
    let scene = native_target.and_then(|target| target.scene_admission);
    if scene.is_none() && exact_core_plan::uses_text_selection(p) {
        return Err("selectable paragraphs require a native Apple text presenter".into());
    }
    if scene.is_none() && super::plan_uses_gradient(p) {
        return Err("linear backgrounds require a native LinearGradient presenter".into());
    }
    let host = native_target.map(|t| t.host);
    if host == Some(AdmissionHost::AndroidCanvas) {
        if let Some(issue) = android_style_refusals(p).next() {
            return Err(format!("{} {}", issue.message, issue.repair));
        }
    }
    // The metric column alone cannot supply a transform presenter.
    let presents_rotation = match host {
        Some(AdmissionHost::UIKit | AdmissionHost::AppKit) => scene.is_some(),
        Some(AdmissionHost::AndroidCanvas) => true,
        _ => false,
    };
    if !presents_rotation
        && p.bindings
            .iter()
            .any(|b| exact_core_plan::presentation::rotates(&b))
    {
        return Err("Select the native UIKit transform presenter, use a literal z rotation on AppKit or an Android canvas leaf, or remove `rotate`.".into());
    }
    if scene.is_none() && host != Some(AdmissionHost::UIKit) {
        if super::plan_uses_refresh(p) {
            return Err(
                "pull-to-refresh (`refresh=` / `refreshing=`) requires a native Table::Refresh presenter"
                    .into(),
            );
        }
        if super::plan_uses_press_feedback(p) {
            return Err(
                "press feedback (`-exact-press-opacity` / `:active` press styles) requires a native target with `Table::PressFeedback`; fix: target iOS or remove press-feedback styles"
                    .into(),
            );
        }
        if super::plan_uses_animations(p) {
            return Err(
                "CSS keyframe animations (`animation` / `-exact-exit-animation`) require a native target with `Table::KeyframeAnim`; fix: target iOS or remove animation declarations"
                    .into(),
            );
        }
    }
    Ok(())
}

/// Admission and the generated product must agree on which host readers are present.
pub(super) fn provider_mask(host: AdmissionHost, plan: &Plan) -> u32 {
    use exact_core_plan as core;
    use AdmissionHost::{AndroidCanvas, AppKit, UIKit};
    let mut mask = 0;
    if !matches!(host, UIKit | AppKit | AndroidCanvas) {
        return 0;
    }
    if core::clipboard_writer_required(plan) {
        mask |= core::CLIPBOARD_WRITER;
    }
    if core::wakelock_required(plan) {
        mask |= core::WAKELOCK;
    }
    if host == UIKit && core::orientationlock_required(plan) {
        mask |= core::ORIENTATIONLOCK;
    }
    mask
}
