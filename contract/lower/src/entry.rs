use crate::cx::{LowerCapture, LowerCx, LowerOptions};
use crate::{
    bundled, check_collection_port, lower_with_sites, origin::Origin, termination, theme, warnings,
    CaptureSites, LowerError, Profile, Sites, MAX_REFUSALS,
};
use contract_analyze::Analysis;
use contract_types::Checked;
use exact_plan::{collection::CollectionPlan, Plan};
use std::path::Path;

/// Component compilation tier selected by the caller (`LLP 1243.002` §1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComponentTier {
    /// Full syntactic inlining (behavioral oracle).
    Inline,
    /// Format-6 `COMPONENTS_FORMAT_DIGEST` pure-display compiled-once components
    /// (Slice A1/A2; supported natively by `CoreEngine`, `web/`, and `runner/`).
    #[default]
    Defs,
    /// Format-6 `FRAMES_FORMAT_DIGEST` closed-interface framed components
    /// (Slice B; supported by `CoreEngine` and `web/`, refused by `runner/`).
    Frames,
}

impl ComponentTier {
    /// Whether this tier compiles eligible pure-display components into `component_defs`.
    pub const fn compiles_defs(self) -> bool {
        !matches!(self, Self::Inline)
    }

    /// Whether this tier admits Slice-B `FRAMES_FORMAT_DIGEST` framed component tables.
    pub const fn compiles_frames(self) -> bool {
        matches!(self, Self::Frames)
    }
}

/// Lower a checked file to a plan at an explicit [`ComponentTier`] (`LLP 1243.002` §1).
pub fn lower_at_tier(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    asset_root: Option<&Path>,
    tier: ComponentTier,
) -> Result<Plan, LowerError> {
    check_no_typed_holes(checked.file).map_err(|mut all| all.swap_remove(0))?;
    check_collection_port(checked.file)?;
    lower_for_port_tier(
        checked,
        (asset_root, None),
        CaptureSites::None,
        Profile::Web,
        None,
        None,
        tier,
        LowerOptions::default(),
        None,
    )
    .map(|(plan, _)| plan)
    .map_err(|mut all| all.swap_remove(0))
}

/// Lower a checked file to a plan.
pub fn lower(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
) -> Result<Plan, LowerError> {
    lower_all(checked, analysis, asset_root, false, Profile::Web, None)
        .map(|(plan, _)| plan)
        .map_err(|mut all| all.swap_remove(0))
}

/// Lower with full inline component expansion (the behavioral oracle, LLP 1191 S4a).
pub fn lower_inline(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
) -> Result<Plan, LowerError> {
    lower_all_inline(checked, analysis, asset_root, false, Profile::Web, None)
        .map(|(plan, _)| plan)
        .map_err(|mut all| all.swap_remove(0))
}

fn check_no_typed_holes(file: &contract_syntax::File) -> Result<(), Vec<LowerError>> {
    let holes = file.typed_holes();
    if holes.is_empty() {
        return Ok(());
    }
    Err(holes
        .iter()
        .map(|&span| LowerError {
            id: "lower-typed-hole",
            message: "typed hole `?` cannot be lowered into a plan: replace `?` with a concrete expression before release build (`P13`)".into(),
            span,
        })
        .collect())
}

/// Lower, reporting every independent refusal: each element and each of its
/// attributes is lowered whatever its siblings' fate (at most
/// [`MAX_REFUSALS`]). `capture` selects the source sites to return;
/// `profile` is the surface the plan is for. `warned` collects diagnostics using
/// the same control appearance decisions as the plan.
pub fn lower_all(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: impl Into<CaptureSites>,
    profile: Profile,
    warned: Option<&mut Vec<LowerError>>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    check_collection_port(checked.file).map_err(|error| vec![error])?;
    lower_for_port(
        checked,
        (asset_root, None),
        capture.into(),
        profile,
        warned,
        None,
        true,
    )
}

/// [`lower_all`] with full inline component expansion for targets not yet reading `component_defs`.
pub fn lower_all_inline(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: impl Into<CaptureSites>,
    profile: Profile,
    warned: Option<&mut Vec<LowerError>>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    check_collection_port(checked.file).map_err(|error| vec![error])?;
    lower_for_port(
        checked,
        (asset_root, None),
        capture.into(),
        profile,
        warned,
        None,
        false,
    )
}

/// [`lower_all`] with explicit per-compilation options and optional design-server capture
/// (`LLP 1243.003` D1).
#[allow(clippy::too_many_arguments)]
pub fn lower_all_with_options(
    checked: &Checked<'_>,
    _analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: impl Into<CaptureSites>,
    profile: Profile,
    warned: Option<&mut Vec<LowerError>>,
    tier: ComponentTier,
    options: LowerOptions,
    capture_out: Option<&mut LowerCapture>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    check_collection_port(checked.file).map_err(|error| vec![error])?;
    lower_for_port_tier(
        checked,
        (asset_root, None),
        capture.into(),
        profile,
        warned,
        None,
        tier,
        options,
        capture_out,
    )
}

/// Lower with the app manifest already read by the publication compiler.
#[allow(clippy::too_many_arguments)]
pub fn lower_admitted(
    checked: &Checked<'_>,
    (root, manifest): (&Path, &serde_json::Value),
    capture: CaptureSites,
    profile: Profile,
    port: bool,
    compile_components: bool,
    warned: Option<&mut Vec<LowerError>>,
    finalize_account: Option<&mut dyn FnMut(&mut Plan) -> Result<(), LowerError>>,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    let tier = if compile_components {
        ComponentTier::Frames
    } else {
        ComponentTier::Inline
    };
    lower_admitted_with_options(
        checked,
        (root, manifest),
        capture,
        profile,
        port,
        tier,
        warned,
        finalize_account,
        LowerOptions::default(),
        None,
    )
}

/// [`lower_admitted`] with explicit [`ComponentTier`], [`LowerOptions`], and optional
/// design-server [`LowerCapture`] (`LLP 1243.003` D1).
#[allow(clippy::too_many_arguments)]
pub fn lower_admitted_with_options(
    checked: &Checked<'_>,
    (root, manifest): (&Path, &serde_json::Value),
    capture: CaptureSites,
    profile: Profile,
    port: bool,
    tier: ComponentTier,
    warned: Option<&mut Vec<LowerError>>,
    finalize_account: Option<&mut dyn FnMut(&mut Plan) -> Result<(), LowerError>>,
    options: LowerOptions,
    capture_out: Option<&mut LowerCapture>,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    let assets = (Some(root), Some(manifest));
    if port && !checked.file.collections().is_empty() {
        return lower_admitted_port(
            checked,
            assets,
            capture,
            profile,
            tier,
            warned,
            finalize_account,
            options,
            capture_out,
        );
    }
    check_collection_port(checked.file)?;
    lower_for_port_tier(
        checked,
        assets,
        capture,
        profile,
        warned,
        None,
        tier,
        options,
        capture_out,
    )
    .map(|(plan, sites)| (LoweredPlan::Ordinary(plan), sites))
}

#[allow(clippy::too_many_arguments)]
fn lower_admitted_port(
    checked: &Checked<'_>,
    assets: (Option<&Path>, Option<&serde_json::Value>),
    capture: CaptureSites,
    profile: Profile,
    tier: ComponentTier,
    warned: Option<&mut Vec<LowerError>>,
    finalize_account: Option<&mut dyn FnMut(&mut Plan) -> Result<(), LowerError>>,
    options: LowerOptions,
    capture_out: Option<&mut LowerCapture>,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    let mut origin = Origin::new(checked.file)?;
    if let Some(origin) = origin.as_mut() {
        origin.finalize_account = finalize_account;
    }
    let (plan, sites) = lower_for_port_tier(
        checked,
        assets,
        capture,
        profile,
        warned,
        origin.as_mut(),
        tier,
        options,
        capture_out,
    )?;
    let plan = if let Some(mut origin) = origin {
        let (plan, bytes) = origin.encode(plan)?;
        LoweredPlan::Collection(plan, bytes)
    } else {
        LoweredPlan::Ordinary(plan)
    };
    Ok((plan, sites))
}

fn lower_for_port(
    checked: &Checked<'_>,
    assets: (Option<&Path>, Option<&serde_json::Value>),
    capture: CaptureSites,
    profile: Profile,
    warned: Option<&mut Vec<LowerError>>,
    origin: Option<&mut Origin>,
    compile_components: bool,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let tier = if compile_components {
        ComponentTier::Frames
    } else {
        ComponentTier::Inline
    };
    lower_for_port_tier(
        checked,
        assets,
        capture,
        profile,
        warned,
        origin,
        tier,
        LowerOptions::default(),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn lower_for_port_tier(
    checked: &Checked<'_>,
    (asset_root, manifest): (Option<&Path>, Option<&serde_json::Value>),
    capture: CaptureSites,
    profile: Profile,
    warned: Option<&mut Vec<LowerError>>,
    origin: Option<&mut Origin>,
    tier: ComponentTier,
    options: LowerOptions,
    capture_out: Option<&mut LowerCapture>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let compile_components = tier.compiles_defs();
    let _allow_frames = tier.compiles_frames();
    let mut cx = LowerCx::from_options(options);
    check_no_typed_holes(checked.file)?;
    if capture.is_mapped() && checked.expanded.instances.is_empty() {
        return Err(vec![LowerError {
            id: "lower-source-sites",
            message: "mapped lowering needs source provenance from `check_all(file, true)`".into(),
            span: checked.expanded.root.span,
        }]);
    }
    let full_expanded_owned;
    let checked_ref: &Checked<'_> =
        if !compile_components && !checked.expanded.unexpanded.is_empty() {
            // Explicit `ComponentTier::Inline` lowering on a file whose closed-interface components
            // were checked unexpanded in the frontend (`LLP 1243.002` Wave 4): expand fully on demand
            // for the inline behavioral oracle.
            full_expanded_owned = check_inline(checked, capture)?;
            &full_expanded_owned
        } else {
            checked
        };
    let mut var_tokens = crate::var_tokens::FileTokens::new(checked_ref.file);
    let (carried, carried_fallbacks) = crate::var_tokens::carry(checked_ref, &mut var_tokens);
    let checked = carried.as_ref().unwrap_or(checked_ref);
    let needs_chrome = crate::chrome::needs_pass(checked.file);
    let needs_a11y = crate::a11y_merge::needs_pass(&checked.expanded.root.view);
    let transformed_ex: Option<contract_syntax::Expanded> = if needs_chrome || needs_a11y {
        let mut ex = checked.expanded.clone();
        if needs_chrome {
            crate::chrome::lower_chrome(&mut ex.root.view, checked.file)?;
        }
        if needs_a11y {
            crate::a11y_merge::lower_a11y_merge(&mut ex.root.view)?;
        }
        Some(ex)
    } else {
        None
    };
    let full_ex = transformed_ex.as_ref().unwrap_or(&checked.expanded);
    let targets = crate::icons::targets(asset_root, manifest);
    let (asset_errors, asset_warnings) = asset_root
        .filter(|_| !cx.stops_at_retention())
        .map(|root| {
            bundled::check(
                &full_ex.root.view,
                root,
                targets.iter().any(|target| target.name != "web"),
            )
        })
        .unwrap_or_default();
    let mut text_styles = warnings::TextStyles::new();
    let env_census = crate::components_census::env_enabled();
    let mut census =
        (env_census || cx.capture_framing_census).then(|| crate::FramingCensus::new(checked.file));
    let mut selective = if compile_components && origin.is_none() {
        crate::components::prepare_with_expanded_tier(
            checked.file,
            &checked.types,
            full_ex,
            capture != CaptureSites::Verification,
            tier.compiles_frames(),
            census.as_mut(),
            #[cfg(test)]
            &mut crate::components::AdmissionWork::default(),
        )
    } else {
        if let Some(c) = &mut census {
            c.reject_all_unset(if !compile_components {
                "tier-inline"
            } else {
                "collection-origin"
            });
        }
        None
    };
    // Hardening fallback (`LLP 1243.002` D4): if frontend checking kept closed components
    // unexpanded in `full_ex`, and lowering later disqualified all of them (so `selective` is
    // `None`, e.g., due to a theme/design style refusal or a future lowering restriction),
    // re-expand fully on demand instead of failing with `lower-uninlined-use`. This keeps
    // `contract/types/src/closed.rs` a soft optimization rather than a hard coupling hazard.
    let fallback_checked;
    let fallback_ex;
    let (checked, full_ex, used_fallback) = if selective.is_none() && !full_ex.unexpanded.is_empty()
    {
        fallback_checked = check_inline(checked, capture)?;
        let mut ex = fallback_checked.expanded.clone();
        if !var_tokens.carried_rows().is_empty() {
            crate::var_tokens::carry_view(&mut ex.root.view, &var_tokens);
        }
        if needs_chrome {
            crate::chrome::lower_chrome(&mut ex.root.view, checked.file)?;
        }
        if needs_a11y {
            crate::a11y_merge::lower_a11y_merge(&mut ex.root.view)?;
        }
        fallback_ex = ex;
        (&fallback_checked, &fallback_ex, true)
    } else {
        (checked, full_ex, false)
    };
    if used_fallback {
        if let Some(c) = &mut census {
            c.mark_entry_fallback();
        }
    }
    if let Some(prep) = &mut selective {
        if !var_tokens.carried_rows().is_empty() {
            crate::var_tokens::carry_view(&mut prep.expanded.root.view, &var_tokens);
        }
        if needs_chrome {
            crate::chrome::lower_chrome(&mut prep.expanded.root.view, checked.file)?;
        }
        if needs_a11y {
            crate::a11y_merge::lower_a11y_merge_with_templates(
                &mut prep.expanded.root.view,
                Some(&prep.a11y_templates),
            )?;
        }
    }
    let ordinary = origin.is_none();
    let result = lower_with_sites(
        checked.file,
        &checked.types,
        full_ex,
        var_tokens.carried_rows(),
        (asset_root, targets),
        capture,
        profile,
        warned.as_ref().map(|_| &mut text_styles),
        origin,
        selective.as_ref(),
        &mut cx,
        #[cfg(test)]
        None,
        #[cfg(test)]
        None,
    );
    if let Some(c) = &mut census {
        if let Ok((ref plan, _)) = result {
            c.finalize(plan, full_ex, selective.as_ref(), used_fallback);
            if env_census {
                crate::components_census::emit_env_report(c);
            }
        }
        if cx.capture_framing_census {
            cx.framing_census = census;
        }
    }
    if let Some(cap) = capture_out {
        *cap = cx.take_capture();
    }
    let unnamed = if let Some(out) = warned {
        let mut extra_warnings = asset_warnings;
        if let Some(w) = crate::var_tokens::fallback_warning(&carried_fallbacks) {
            extra_warnings.push(w);
        }
        let warn_checked = if used_fallback {
            Some(Checked {
                file: checked.file,
                types: checked.types.clone(),
                expanded: full_ex.clone(),
            })
        } else {
            transformed_ex.map(|ex| Checked {
                file: checked.file,
                types: checked.types.clone(),
                expanded: ex,
            })
        };
        let warn_ref = warn_checked.as_ref().unwrap_or(checked);
        out.extend(warnings::with_text_styles(
            &cx,
            warn_ref,
            &text_styles,
            extra_warnings,
        ));
        termination::append_warnings(&result, warn_ref, out);
        warnings::refusals_view(&warn_ref.expanded.root.view)
    } else {
        warnings::refusals_view(&full_ex.root.view)
    };
    let (mut plan, mut sites) = finish_lower_result(&cx, result, asset_errors, unnamed)?;
    // Check every declaration before dropping private entries. Collection
    // envelopes also refer to actions by id outside the ordinary plan.
    if ordinary {
        let ex = selective
            .as_ref()
            .map_or(&checked.expanded, |p| &p.expanded);
        crate::action_bodies::prune(&mut plan, sites.as_mut(), &ex.action_instances);
    }
    Ok((plan, sites))
}

/// A fallback expansion takes its declarations and types from the same check.
fn check_inline<'a>(
    checked: &Checked<'a>,
    capture: CaptureSites,
) -> Result<Checked<'a>, Vec<LowerError>> {
    let shapes = &checked.types.shapes;
    contract_types::check_all_expanded(
        checked.file,
        capture.is_mapped(),
        shapes.style_attr.unwrap_or(crate::tags::style),
        shapes.strings.clone(),
    )
    .map_err(|errors| {
        errors
            .into_iter()
            .map(|error| LowerError {
                id: error.id,
                message: error.message,
                span: error.span,
            })
            .collect()
    })
}

fn finish_lower_result(
    cx: &LowerCx,
    result: Result<(Plan, Option<Sites>), Vec<LowerError>>,
    asset_errors: Vec<LowerError>,
    unnamed: Vec<LowerError>,
) -> Result<(Plan, Option<Sites>), Vec<LowerError>> {
    let result = match result {
        Ok(built) if asset_errors.is_empty() && unnamed.is_empty() => Ok(built),
        Ok(_) => Err(Vec::new()),
        Err(errors) => Err(errors),
    }
    .map_err(|errors| {
        crate::error::merge_refusals(
            asset_errors,
            errors.into_iter().chain(unnamed).collect(),
            MAX_REFUSALS,
        )
    });
    result.map_err(|errors| theme::shown_errors(cx, errors))
}
/// The output of compiling for a target with the origin collection port.
#[derive(Debug)]
pub enum LoweredPlan {
    /// Ordinary v6 plan, for a source with no collection declaration.
    Ordinary(Plan),
    /// Validated collection plan and its encoded selected envelope.
    Collection(CollectionPlan, Vec<u8>),
}

/// Lower a checked GUI source for a target with the origin collection port.
pub fn lower_with_collection_port(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
) -> Result<LoweredPlan, Vec<LowerError>> {
    lower_selected(checked, analysis, asset_root, CaptureSites::None).map(|(plan, _)| plan)
}

/// Lower for the collection port and retain development provenance beside the plan.
/// Call with source sites enabled in the type pass.
pub fn lower_with_collection_port_mapped(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
) -> Result<(LoweredPlan, Sites), Vec<LowerError>> {
    let capture = CaptureSites::WithOmissions;
    let (plan, sites) =
        lower_with_collection_port_captured(checked, analysis, asset_root, capture)?;
    Ok((plan, sites.expect("mapped lowering produces source sites")))
}

/// Lower for the collection port with `capture` selected as the ordinary entries select it:
/// a mapped compile records the style rows it omits.
pub fn lower_with_collection_port_captured(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: CaptureSites,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    lower_selected(checked, analysis, asset_root, capture)
}

fn lower_selected(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: CaptureSites,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    let Some(mut origin) = Origin::new(checked.file)? else {
        return lower_all(checked, analysis, asset_root, capture, Profile::Web, None)
            .map(|(plan, sites)| (LoweredPlan::Ordinary(plan), sites));
    };
    lower_origin(checked, asset_root, capture, &mut origin)
}

/// Lower a collection target, finalizing an account plan before it is encoded.
pub fn lower_with_collection_port_finalizing_account(
    checked: &Checked<'_>,
    analysis: &Analysis,
    asset_root: Option<&Path>,
    capture: CaptureSites,
    finalize_account: &mut dyn FnMut(&mut Plan) -> Result<(), LowerError>,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    check_no_typed_holes(checked.file)?;
    let Some(mut origin) = Origin::new(checked.file)? else {
        return lower_with_collection_port_captured(checked, analysis, asset_root, capture);
    };
    origin.finalize_account = Some(finalize_account);
    lower_origin(checked, asset_root, capture, &mut origin)
}

pub(super) fn lower_origin(
    checked: &Checked<'_>,
    asset_root: Option<&Path>,
    capture: CaptureSites,
    origin: &mut Origin,
) -> Result<(LoweredPlan, Option<Sites>), Vec<LowerError>> {
    let (plan, sites) = lower_for_port(
        checked,
        (asset_root, None),
        capture,
        Profile::Web,
        None,
        Some(origin),
        false,
    )?;
    let (plan, bytes) = origin.encode(plan)?;
    Ok((LoweredPlan::Collection(plan, bytes), sites))
}
