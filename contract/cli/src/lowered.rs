//! The one path a source takes from its loaded file to its plan, for every target: the
//! ordinary compile, and the development session's, whose target carries the origin
//! collection port. Both run every check; they differ only in the lowering call and in the
//! shape of the result ([`LoweredPlan`]).

use super::*;
use crate::cx::CompileCx;
use contract_lower::{ComponentTier, DeclaredView, LowerOptions, LoweredPlan};
use exact_plan::collection::{Admission, CollectionPlan, SERVED_PAGED_DIGEST};
use std::collections::BTreeMap;

type FinalizeAccount<'a> = dyn FnMut(&mut Plan) -> Result<(), contract_lower::LowerError> + 'a;

type TypedHoles = std::collections::BTreeMap<(u32, u32, u32, u32), contract_types::HoleInfo>;

#[derive(Default)]
pub(crate) struct CheckedDiagnostics {
    pub(crate) holes: TypedHoles,
    pub(crate) texts: BTreeMap<PathBuf, std::sync::Arc<str>>,
}

pub(crate) fn compile_path_warned(
    path: &Path,
    src: &str,
    capture: CaptureSites,
    surfaces: bool,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    compile_path_warned_in(&mut cx, path, src, capture, surfaces, profile, warned)
}

pub(crate) fn compile_path_warned_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    capture: CaptureSites,
    surfaces: bool,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_lowered(
        cx,
        path,
        src,
        capture,
        surfaces,
        profile,
        warned,
        PathMode::Compile(ComponentTier::Frames),
    )
    .map(ordinary)
}

pub(crate) fn check_path_with_holes(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    warnings: &mut Vec<CompileError>,
) -> (Result<(), Vec<CompileError>>, CheckedDiagnostics) {
    let mut checked = CheckedDiagnostics::default();
    // Render diagnostics need the sites from lowering, but no development map.
    let res = compile_path_lowered(
        cx,
        path,
        src,
        CaptureSites::Mapped,
        false,
        contract_lower::Profile::Web,
        Some(warnings),
        PathMode::Check(&mut checked),
    );
    (res.map(|_| ()), checked)
}

pub(crate) fn compile_path_warned_inline(
    path: &Path,
    src: &str,
    capture: CaptureSites,
    surfaces: bool,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    compile_path_lowered(
        &mut cx,
        path,
        src,
        capture,
        surfaces,
        profile,
        warned,
        PathMode::Compile(ComponentTier::Inline),
    )
    .map(ordinary)
}

enum PathMode<'a> {
    Compile(ComponentTier),
    Check(&'a mut CheckedDiagnostics),
}

#[allow(clippy::too_many_arguments)]
fn compile_path_lowered(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    capture: CaptureSites,
    surfaces: bool,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
    mut mode: PathMode<'_>,
) -> Result<(LoweredPlan, Option<SourceMap>), Vec<CompileError>> {
    let app_root = app_root(path)?;
    // A file's syntax refusals do not stop the passes after it: they check
    // what parsed, and the refusals lead what they report (`Refused::join`).
    let mut refused = sources::Refused::default();
    let (loaded, mut sources) =
        sources::load_partial_with_sources(cx, path, src, &app_root, &mut refused);
    if let PathMode::Check(checked) = &mut mode {
        checked.texts.extend(
            sources
                .paths()
                .iter()
                .cloned()
                .zip(sources.texts.iter().cloned()),
        );
    }
    let mut own = Vec::new();
    let compiled = loaded.and_then(|file| {
        let warned = warned.is_some().then_some(&mut own);
        // A language check runs before the selected host admits collections and streams.
        let (tier, checking, holes) = match mode {
            PathMode::Compile(tier) => (tier, false, None),
            PathMode::Check(checked) => (ComponentTier::Frames, true, Some(&mut checked.holes)),
        };
        sources.allow_web_options = checking;
        let target = (capture, surfaces, profile, checking, tier);
        compile_loaded_lowered_with_holes(
            cx,
            path,
            &app_root,
            file,
            sources,
            target,
            warned,
            holes,
            &mut refused,
        )
    });
    // A warning about a program some of which was refused may be about what
    // is missing: none is said until the syntax is whole.
    if let Some(warned) = warned.filter(|_| refused.errors.is_empty()) {
        warned.extend(own);
    }
    refused.join(compiled)
}

/// Compile an admitted publication using the same loader as the build CLI.
pub(crate) fn compile_publication(
    path: &Path,
    app: Option<&Path>,
    capture: CaptureSites,
    port: bool,
    target: Option<&str>,
    warned: Option<&mut Vec<CompileError>>,
    captured: Option<CapturedManifest<'_>>,
) -> Result<(LoweredPlan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    compile_publication_in(&mut cx, path, app, capture, port, target, warned, captured)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_publication_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    app: Option<&Path>,
    capture: CaptureSites,
    port: bool,
    target: Option<&str>,
    warned: Option<&mut Vec<CompileError>>,
    captured: Option<CapturedManifest<'_>>,
) -> Result<(LoweredPlan, Option<SourceMap>), Vec<CompileError>> {
    let source_dir = app_root(path)?;
    let root = match app {
        Some(app) => app.canonicalize().map_err(|error| {
            let mut diagnostic = sources::name_error(
                "contract-use-unreadable",
                format!("{}: {error}", app.display()),
                Span::default(),
            );
            diagnostic.file = Some(app.into());
            vec![diagnostic]
        })?,
        None => source_dir.clone(),
    };
    let written_inside = app.is_some_and(|app| {
        std::path::absolute(path).ok().is_some_and(|path| {
            let path = crate::resolve::lexical(&path);
            path.starts_with(&root)
                || std::path::absolute(app)
                    .ok()
                    .is_some_and(|app| path.starts_with(crate::resolve::lexical(&app)))
        })
    });
    let boundary = if source_dir.starts_with(&root) || written_inside {
        &root
    } else {
        &source_dir
    };
    let source = sources::read_entry_source(cx, boundary, path).map_err(|error| vec![error])?;
    let mut refused = sources::Refused::default();
    let loaded = sources::load_admitted(
        cx,
        path,
        &source,
        boundary,
        &root,
        &source_dir.join("app.ts"),
        &mut refused,
        target,
        captured,
    )
    .map_err(|errors| {
        errors
            .into_iter()
            .map(PreflightDiagnostic::compile_error)
            .collect::<Vec<_>>()
    })?;
    let mut own = Vec::new();
    let collect = warned.is_some().then_some(&mut own);
    let compiled = loaded.and_then(|(file, mut sources)| {
        if let Some(snapshot) = &mut cx.diagnostic_sources {
            snapshot.extend(
                sources
                    .paths()
                    .iter()
                    .cloned()
                    .zip(sources.texts.iter().cloned()),
            );
        }
        sources.allow_web_options = target == Some("web");
        // All shipping targets (`CoreEngine` on Apple/Android/Desktop and `exact-static-web`)
        // execute Format-6 `FRAMES_FORMAT_DIGEST` framed components natively (`LLP 1243.002` D2/D3).
        // Collection-port builds still keep components inline inside `CollectionPlan` (via
        // `origin.is_some()`), while ordinary apps on the ported path use the same `Frames` tier
        // as `compile_path_mapped`.
        let tier = ComponentTier::Frames;
        let options = (capture, true, contract_lower::Profile::Web, port, tier);
        compile_loaded_lowered(
            cx,
            path,
            &root,
            file,
            sources,
            options,
            collect,
            &mut refused,
        )
    });
    if let Some(warned) = warned.filter(|_| refused.errors.is_empty()) {
        warned.extend(own);
    }
    refused.join(compiled)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_loaded(
    path: &Path,
    app_root: &Path,
    file: File,
    sources: sources::Sources,
    capture: CaptureSites,
    surfaces: bool,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    let mut refused = sources::Refused::default();
    let target = (capture, surfaces, profile, false, ComponentTier::Frames);
    let compiled = compile_loaded_lowered(
        &mut cx,
        path,
        app_root,
        file,
        sources,
        target,
        warned,
        &mut refused,
    )
    .map(ordinary);
    refused.join(compiled)
}

/// What a compile is for: its sites' capture, whether surface arguments are checked, its
/// profile, whether its target carries the collection port, and its component lowering tier.
type Target = (
    CaptureSites,
    bool,
    contract_lower::Profile,
    bool,
    ComponentTier,
);

#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_loaded_lowered(
    cx: &mut CompileCx<'_>,
    path: &Path,
    app_root: &Path,
    file: File,
    sources: sources::Sources,
    target: Target,
    warned: Option<&mut Vec<CompileError>>,
    refused: &mut sources::Refused,
) -> Result<(LoweredPlan, Option<SourceMap>), Vec<CompileError>> {
    compile_loaded_lowered_with_holes(
        cx, path, app_root, file, sources, target, warned, None, refused,
    )
}

#[allow(clippy::too_many_arguments)]
fn compile_loaded_lowered_with_holes(
    cx: &mut CompileCx<'_>,
    path: &Path,
    app_root: &Path,
    file: File,
    mut sources: sources::Sources,
    (capture, surfaces, profile, port, tier): Target,
    mut warned: Option<&mut Vec<CompileError>>,
    holes_out: Option<&mut TypedHoles>,
    refused: &mut sources::Refused,
) -> Result<(LoweredPlan, Option<SourceMap>), Vec<CompileError>> {
    if sources.manifest.is_none() {
        let (manifest, bytes) = Manifest::read_with_source(app_root).map_err(|message| {
            vec![CompileError {
                pass: "app",
                id: "app-manifest".into(),
                message,
                file: Some(path.into()),
                span: Span::default(),
                related: Box::new([]),
            }]
        })?;
        sources.manifest = Some(manifest);
        sources.manifest_bytes = bytes;
    }
    let manifest = sources
        .manifest
        .as_ref()
        .expect("compiler holds its manifest");
    if !sources.allow_web_options && manifest.json.get("event_streams").is_some() {
        return Err(vec![CompileError {
            pass: "app",
            id: "event-stream-target".into(),
            message: "Declared event_streams require the web publisher. Use a web entry or a separate one-answer source on this target.".into(),
            file: Some(app_root.join("app.json").into()),
            span: Span::default(),
            related: Box::new([]),
        }]);
    }
    // A target without the port refuses a collection: what it reports first is the
    // types' refusals, then the port's.
    if !port && !file.collections().is_empty() {
        if let Some(ret) = cx.retention.as_mut() {
            ret.keep_paths(sources.paths());
        }
        let strings = strings::load_with_manifest(app_root, manifest)?;
        let (plan, sites) = compile_file_lowered_with_holes(
            cx,
            &file,
            (Some(app_root), None),
            strings,
            (capture, profile, false, ComponentTier::Defs),
            None,
            None,
            None,
            BTreeMap::new(),
        )
        .map(ordinary)
        .map_err(|all| {
            all.into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>()
        })?;
        let map = sites.map(|sites| SourceMap::new(sites, sources, app_root, file));
        return Ok((LoweredPlan::Ordinary(plan), map));
    }
    let app_root = app_root.to_path_buf();
    debug_assert!(refused.data_words.is_empty());
    let views = native::check(
        &file,
        manifest,
        &sources.views,
        &sources,
        &mut refused.data_words,
    )?;
    let declared_views: BTreeMap<String, DeclaredView> = views
        .iter()
        .map(|v| (v.tag.clone(), v.declared.clone()))
        .collect();
    picker::check_manifest(&file, manifest)
        .and(orientationlock::check_manifest(&file, manifest))
        .map_err(|all| {
            all.into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>()
        })?;
    // Surface findings join the compile's own refusals; neither hides the other.
    let surface: Vec<CompileError> = match surfaces.then(|| surface::arguments(&app_root)) {
        Some(declared) => match declared.map_err(|e| vec![e])? {
            Some(declared) => contract_analyze::check_surface_arguments(&file, &declared)
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| sources.resolve(e.into()))
                .collect(),
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let joined = |mut all: Vec<CompileError>| {
        all.extend(surface.iter().cloned());
        cap_diagnostics(all)
    };
    if let Some(ret) = cx.retention.as_mut() {
        ret.keep_paths(sources.paths());
    }
    let strings = strings::load_with_manifest(&app_root, manifest).map_err(joined)?;
    let checking = holes_out.is_some();
    let finish = |plan: &mut Plan| -> Result<(), Vec<CompileError>> {
        if let Some(routes) = &file.routes {
            let options = &manifest.json["web_routes"];
            let reserved = options["reserved_literals"] == true;
            if reserved && sources.allow_web_options {
                if let Some(why) = crate::reserved_literals_refusal(plan) {
                    let err = contract_lower::LowerError {
                        id: "route-pattern",
                        message: why.into(),
                        span: routes.span,
                    };
                    return Err(vec![sources.resolve(err.into())]);
                }
                contract_types::routes::check_reserved_paths(&file)
                    .map_err(|error| vec![sources.resolve(error.into())])?;
            }
            let client_shell = sources.allow_web_options && options["client_shell"] == true;
            let check_table = checking || client_shell;
            // Separate documents can use Unicode literals. Check captures for
            // overlap and leave output path conflicts to the publisher.
            let documents = sources.allow_web_options && !check_table && !reserved;
            let checked = if plan.routes.iter().any(|r| {
                plan.str(r.pages) == exact_plan::STATIC_PAGES
                    || (documents && plan.str(r.pattern).contains(':'))
            }) {
                exact_core_route::check_open_patterns(plan)
            } else if sources.allow_web_options && reserved {
                let patterns: Vec<_> = routes
                    .rows
                    .iter()
                    .filter(|r| !r.notfound)
                    .map(|r| exact_route::loc::PathPattern {
                        name: &r.name,
                        pattern: &r.pattern,
                        params: &[],
                    })
                    .collect();
                exact_route::loc::check_reserved_path_patterns(&patterns)
            } else if check_table || (reserved && !sources.allow_web_options) {
                exact_core_route::canonical_url(plan, None).map(drop)
            } else {
                Ok(())
            };
            if let Err(e) = checked {
                let row = routes.rows.iter().find(|row| row.name == e.detail);
                let err = contract_lower::LowerError {
                    id: "route-pattern",
                    message: e.to_string(),
                    span: row.map_or(routes.span, |row| row.span),
                };
                return Err(vec![sources.resolve(err.into())]);
            }
        }
        let placed = package_views::placed(plan);
        let linked = sources
            .views
            .values()
            .filter(|v| !placed.contains(&v.tag) && sources.linked_locals.contains(&v.package));
        for v in views
            .iter()
            .filter(|v| placed.contains(&v.tag))
            .chain(linked)
        {
            let binds: Vec<&str> = v.binds.iter().map(String::as_str).collect();
            plan.add_view(
                &v.tag,
                (&v.extension, &v.package),
                v.displayed,
                &binds,
                &v.agent,
            );
        }
        native::implementation_imports(path, &app_root, plan, &manifest.json)?;
        reach::from_manifest(path, &app_root, &file, plan, manifest, &sources)
    };
    let mut finalization_errors = None;
    let mut finish_account = |plan: &mut Plan| {
        finish(plan).map_err(|errors| {
            finalization_errors = Some(errors);
            contract_lower::LowerError {
                id: "lower-account-admission",
                message: "the account plan did not pass app admission".into(),
                span: Span::default(),
            }
        })
    };
    let target = (capture, profile, port, tier);
    let json = if manifest.declared {
        &manifest.json
    } else {
        &serde_json::Value::Null
    };
    let assets = (Some(app_root.as_path()), Some(json));
    let compiled = match warned.as_deref_mut() {
        Some(warned) => {
            let mut own = grants::check(&file, &app_root, strings.as_deref());
            own.extend(shortcut_warnings_with_manifest(
                &file,
                &app_root,
                Some(manifest),
            ));
            let fallbacks = contract_lower::var_tokens::fallback_warning(&sources.var_fallbacks);
            own.extend(fallbacks.map(CompileError::warning));
            let compiled = compile_file_lowered_with_holes(
                cx,
                &file,
                assets,
                strings,
                target,
                Some(&mut own),
                Some(&mut finish_account),
                holes_out,
                declared_views,
            );
            warned.extend(own.into_iter().map(|e| sources.resolve(e)));
            compiled
        }
        None => compile_file_lowered_with_holes(
            cx,
            &file,
            assets,
            strings,
            target,
            None,
            Some(&mut finish_account),
            holes_out,
            declared_views,
        ),
    };
    if let Some(errors) = finalization_errors {
        return Err(joined(errors));
    }
    let (lowered, sites) = compiled.map_err(|mut all| {
        if all.iter().any(|e| e.id == "type-child-resource") {
            if let Some(error) = manifest::auth::missing_imported_account(&app_root, &file) {
                all.insert(0, error);
            }
        }
        joined(
            all.into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>(),
        )
    })?;
    if !surface.is_empty() {
        return Err(cap_diagnostics(surface));
    }
    let lowered = match lowered {
        LoweredPlan::Ordinary(mut plan) => {
            finish(&mut plan)?;
            if let (Some(warnings), Some(grants)) = (warned, &sources.fetch_grants) {
                warnings.extend(grants.warning(&file, &plan, &app_root));
            }
            LoweredPlan::Ordinary(plan)
        }
        LoweredPlan::Collection(collection, envelope)
            if collection.account_partition().is_none() =>
        {
            let mut plan = collection.plan().clone();
            finish(&mut plan)?;
            match plan == *collection.plan() {
                true => LoweredPlan::Collection(collection, envelope),
                false => enveloped(path, plan, &collection, envelope)?,
            }
        }
        account => account,
    };
    Ok((
        lowered,
        sites
            .filter(|_| !checking)
            .map(|sites| SourceMap::new(sites, sources, &app_root, file)),
    ))
}

/// The collection envelope of `plan`, which the checks after lowering changed.
fn enveloped(
    path: &Path,
    plan: Plan,
    collection: &CollectionPlan,
    original: Vec<u8>,
) -> Result<LoweredPlan, Vec<CompileError>> {
    let refused = |e: exact_plan::collection::Error| CompileError {
        pass: "lower",
        id: "lower-collection-envelope".into(),
        message: format!("{e:?}"),
        span: Span::default(),
        file: Some(path.into()),
        related: Box::new([]),
    };
    let declaration = collection.declaration();
    if original.get(4..12) == Some(&SERVED_PAGED_DIGEST.to_le_bytes()) {
        let (_, paging) =
            CollectionPlan::decode_paged(&original, Admission::Open).map_err(refused)?;
        let (collection, envelope) =
            CollectionPlan::from_plan_paged(plan, declaration.clone(), &paging).map_err(refused)?;
        return Ok(LoweredPlan::Collection(collection, envelope));
    }
    let declarations = std::slice::from_ref(declaration);
    let envelope = CollectionPlan::encode(&plan, declarations).map_err(refused)?;
    let collection =
        CollectionPlan::decode_extended(&envelope, Admission::Open).map_err(refused)?;
    Ok(LoweredPlan::Collection(collection, envelope))
}

/// The plan of a compile whose target has no collection port: such a compile refuses a
/// collection before lowering.
pub(super) fn ordinary<T>((lowered, rest): (LoweredPlan, T)) -> (Plan, T) {
    match lowered {
        LoweredPlan::Ordinary(plan) => (plan, rest),
        LoweredPlan::Collection(..) => unreachable!("a target without the port lowered one"),
    }
}

/// [`compile_file_output`], adding to `warned`, when given, the warnings of
/// a file the type checker accepts (LLP 1116 D6). After analysis succeeds,
/// warnings use lowering's typography and control decisions, even if lowering
/// refuses. An analysis failure uses the checked tree alone. A compile nobody
/// reads warnings from does not look for them.
pub(crate) fn compile_file_once(
    file: &File,
    asset_root: Option<&Path>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    capture: CaptureSites,
    profile: contract_lower::Profile,
    warned: Option<&mut Vec<CompileError>>,
) -> Result<(Plan, Option<contract_lower::Sites>), Vec<CompileError>> {
    compile_file_lowered(
        file,
        (asset_root, None),
        strings,
        (capture, profile, false, ComponentTier::Frames),
        warned,
        None,
    )
    .map(ordinary)
}

pub(crate) fn compile_file_inline(
    file: &File,
    asset_root: Option<&Path>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    capture: CaptureSites,
    profile: contract_lower::Profile,
) -> Result<(Plan, Option<contract_lower::Sites>), Vec<CompileError>> {
    compile_file_lowered(
        file,
        (asset_root, None),
        strings,
        (capture, profile, false, ComponentTier::Inline),
        None,
        None,
    )
    .map(ordinary)
}

/// [`compile_file_once`] for a target that carries the collection port when `port`: the
/// lowering call is the port's, and nothing else differs.
pub(crate) fn compile_file_lowered<'a>(
    file: &File,
    assets: (Option<&Path>, Option<&serde_json::Value>),
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    target: (CaptureSites, contract_lower::Profile, bool, ComponentTier),
    warned: Option<&mut Vec<CompileError>>,
    finalize_account: Option<&'a mut FinalizeAccount<'a>>,
) -> Result<(LoweredPlan, Option<contract_lower::Sites>), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    compile_file_lowered_with_holes(
        &mut cx,
        file,
        assets,
        strings,
        target,
        warned,
        finalize_account,
        None,
        BTreeMap::new(),
    )
}

#[allow(clippy::too_many_arguments)]
fn compile_file_lowered_with_holes<'a>(
    cx: &mut CompileCx<'_>,
    file: &File,
    (asset_root, manifest): (Option<&Path>, Option<&serde_json::Value>),
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    (capture, profile, port, tier): (CaptureSites, contract_lower::Profile, bool, ComponentTier),
    warned: Option<&mut Vec<CompileError>>,
    finalize_account: Option<&'a mut FinalizeAccount<'a>>,
    holes_out: Option<&mut TypedHoles>,
    declared_views: BTreeMap<String, DeclaredView>,
) -> Result<(LoweredPlan, Option<contract_lower::Sites>), Vec<CompileError>> {
    let mapped = capture.is_mapped();
    // Each pass runs on what the one before it accepted, and reports all of
    // its own refusals.
    fn each<E: Into<CompileError>>(
        all: Vec<E>,
        hint: impl Fn(CompileError) -> CompileError,
    ) -> Vec<CompileError> {
        cap_diagnostics(all.into_iter().map(|e| hint(e.into())).collect())
    }
    let hint = |error| symbols::authored_action_hint(file, error);
    // Lowering needs what types and analysis establish; when either refuses,
    // what it would find without them (tags, attribute names, literal values)
    // is reported in the same run.
    let with_lint = |mut all: Vec<CompileError>| {
        all.extend(
            contract_lower::lint_with_views(file, &declared_views)
                .into_iter()
                .map(CompileError::from),
        );
        cap_diagnostics(all)
    };
    contract_analyze::check_routes_root(file, true).map_err(CompileError::from)?;
    // The design server's retention build reuses the last types and
    // expansion when the program is what they were checked from
    // (`retained`); any other build checks them.
    let held = strings.clone();
    let verification = capture == CaptureSites::Verification;
    let reused = if verification {
        None
    } else {
        cx.retention
            .as_mut()
            .and_then(|ret| ret.reuse(file, &held, mapped))
    };
    let checked = match reused {
        Some((types, expanded)) if !retained::verifying() => contract_types::Checked {
            file,
            types,
            expanded,
        },
        reused => {
            let fresh_result = if verification {
                contract_types::check_all_for_verification(
                    file,
                    contract_lower::tags::style,
                    strings,
                )
            } else if let Some(out) = holes_out {
                let (res, holes) = contract_types::check_all_with_holes(
                    file,
                    mapped,
                    contract_lower::tags::style,
                    strings,
                );
                for (sp, info) in holes {
                    out.insert((sp.source_id, sp.line, sp.col, sp.end_col), info);
                }
                res
            } else {
                contract_types::check_all(file, mapped, contract_lower::tags::style, strings)
            };
            let fresh = fresh_result.map_err(|all| {
                // Reused types where checking again refuses: stale.
                if reused.is_some() {
                    if let Some(ret) = cx.retention.as_mut() {
                        ret.refused_fresh();
                    }
                }
                with_lint(each(all, hint))
            })?;
            if let Some((types, expanded)) = &reused {
                if let Some(ret) = cx.retention.as_mut() {
                    ret.verify((&fresh.types, &fresh.expanded), (types, expanded));
                }
            }
            fresh
        }
    };
    if !port {
        contract_lower::check_collection_port(file).map_err(CompileError::from)?;
    }
    let analysis = contract_analyze::check_all(&checked);
    let mut lower_warnings = Vec::new();
    let lower_options = LowerOptions {
        declared_views: declared_views.clone(),
        stop: cx.retention.as_ref().map(|r| r.stop),
        keep_design_scan: cx.retention.is_some(),
        offered_design_scan: cx.retention.as_mut().and_then(|r| r.offered_scan.take()),
        observe_icon_paths: cx.observed_paths.is_some(),
        capture_framing_census: false,
    };
    let mut capture_slot = (cx.retention.is_some() || cx.observed_paths.is_some())
        .then(contract_lower::LowerCapture::default);
    let result = match analysis {
        Ok(analysis) => {
            vnext::eval_asserts(&checked)?;
            crate::assert_scenarios::eval_scenarios(&checked)?;
            let evaluated_pages = crate::route_pages::eval_route_pages(&checked)?;
            let cloned_file;
            let lower_checked;
            let lower_ref = if let Some(map) = evaluated_pages {
                let mut cloned = file.clone();
                cloned.names.vnext_mut().route_static_pages = map;
                cloned_file = cloned;
                lower_checked = contract_types::Checked {
                    file: &cloned_file,
                    types: checked.types.clone(),
                    expanded: checked.expanded.clone(),
                };
                &lower_checked
            } else {
                &checked
            };
            match (asset_root.zip(manifest), port, finalize_account) {
                (Some(assets), _, finalize) => contract_lower::lower_admitted_with_options(
                    lower_ref,
                    assets,
                    capture,
                    profile,
                    port,
                    tier,
                    warned.as_ref().map(|_| &mut lower_warnings),
                    finalize,
                    lower_options,
                    capture_slot.as_mut(),
                ),
                (None, true, Some(finalize)) => {
                    contract_lower::lower_with_collection_port_finalizing_account(
                        lower_ref, &analysis, asset_root, capture, finalize,
                    )
                }
                (None, true, None) => contract_lower::lower_with_collection_port_captured(
                    lower_ref, &analysis, asset_root, capture,
                ),
                (None, false, _) => contract_lower::lower_all_with_options(
                    lower_ref,
                    &analysis,
                    asset_root,
                    capture,
                    profile,
                    warned.as_ref().map(|_| &mut lower_warnings),
                    tier,
                    lower_options,
                    capture_slot.as_mut(),
                )
                .map(|(plan, sites)| (LoweredPlan::Ordinary(plan), sites)),
            }
            .map_err(|all| each(all, |e| e))
            .and_then(|built| {
                let plan = match &built.0 {
                    LoweredPlan::Ordinary(p) => p,
                    LoweredPlan::Collection(p, _) => p.plan(),
                };
                for row in plan.resources.iter() {
                    if plan.str(row.source) != exact_plan_analysis::page::SOURCE {
                        continue;
                    }
                    if let Err(message) = bake::page_answer(plan, row.ty) {
                        let root = &checked.expanded.root;
                        let decl = root.resources.iter().find(|r| r.name == plan.str(row.name));
                        return Err(vec![contract_lower::LowerError {
                            id: "bake-page-field",
                            message,
                            span: decl.map_or(root.span, |r| r.span),
                        }
                        .into()]);
                    }
                }
                // A component nothing uses is not lowered; its literal values
                // are checked as the lint checks them (LLP 1156.005 D3).
                let unused = contract_lower::lint_unused_with_views(file, Some(&declared_views));
                match unused.is_empty() {
                    true => Ok(built),
                    false => Err(each(unused, |e| e)),
                }
            })
        }
        Err(all) => {
            if warned.is_some() {
                lower_warnings = contract_lower::warnings(&checked);
            }
            Err(with_lint(each(all, hint)))
        }
    };
    if let Some(warned) = warned {
        warned.extend(lower_warnings.into_iter().map(CompileError::warning));
    }
    if let (Some(paths), Some(cap)) = (&mut cx.observed_paths, &mut capture_slot) {
        paths.append(&mut cap.icon_paths);
    }
    if let Some(ret) = cx.retention.as_mut() {
        if let Some(cap) = capture_slot {
            ret.capture = cap;
        }
        ret.keep(file, &held, mapped, checked);
    }
    result
}
