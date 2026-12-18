//! Admission and compilation share their loaded sources and import scopes.

use super::{File, Loader, Origin, Refused, Sources};
use crate::preflight::{
    check_packages, source_diagnostic, Issues, PackageUse, PreflightDiagnostic,
};
use crate::{CompileError, Manifest, MODULE_TARGETS};
use contract_syntax::{BinOp, Expr, Node, TemplatePart};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{read_entry_source, uses::ImportScopes, EntrySource};
use std::path::Path;

pub(crate) type Loaded = Result<(File, Sources), Vec<CompileError>>;

pub(crate) fn load_admitted(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &Path,
    source: &EntrySource,
    source_root: &Path,
    app: &Path,
    data_module: &Path,
    refused: &mut Refused,
    target: Option<&str>,
    captured: Option<crate::CapturedManifest<'_>>,
) -> Result<Loaded, Vec<PreflightDiagnostic>> {
    #[cfg(test)]
    super::LOADS.with(|loads| loads.set(loads.get() + 1));
    let EntrySource { key, text } = source;
    let mut loader = Loader::new(cx, source_root, path, path.to_path_buf(), text, key);
    loader.sources.admission_root = crate::module_targets::relative_source_root(app, source_root)
        .ok_or_else(|| {
        vec![source_diagnostic(
            super::name_error(
                "contract-use-path",
                "keep the app and its Contract source on the same filesystem path root".into(),
                Default::default(),
            ),
            path,
        )]
    })?;
    let diagnostics = loader.admit_document(
        app,
        key,
        Some(text),
        Some(data_module),
        target,
        Manifest::inspect_captured(app, captured),
        &[],
        true,
        true,
    );
    if has_manifest_refusal(&diagnostics) {
        loader.observe_paths();
        return Err(diagnostics);
    }
    Ok(finish_admission(loader, path, refused))
}

fn has_manifest_refusal(diagnostics: &[PreflightDiagnostic]) -> bool {
    diagnostics
        .iter()
        .any(|issue| !issue.pointer.is_empty() || issue.code.starts_with("manifest-"))
}

fn finish_admission(mut loader: Loader<'_, '_>, path: &Path, refused: &mut Refused) -> Loaded {
    let edge_errors = std::mem::take(&mut loader.edge_errors);
    *refused = std::mem::take(&mut loader.refused);
    if !edge_errors.is_empty() {
        loader.observe_paths();
        return Err(edge_errors);
    }
    // Preserve partial checking of syntax failures without a package refusal.
    let loaded = loader.finish(
        path,
        if refused.whole {
            Err(Vec::new())
        } else {
            Ok(())
        },
    );
    loader.observe_paths();
    let later = std::mem::take(&mut loader.refused);
    refused.errors.extend(later.errors);
    refused.hidden.extend(later.hidden);
    refused.whole |= later.whole;
    #[cfg(test)]
    {
        loader.sources.declaration_opens = loader.declaration_files.opens;
    }
    loaded.map(|file| (file, loader.sources))
}

pub(crate) fn preflight_entries(
    app: &Path,
    target: Option<&str>,
) -> Result<(), Vec<PreflightDiagnostic>> {
    with_admitted_entry(app, target, None, |_| ())
}

// Carried entries supply their retained operations. A declared watch that
// is not carried still participates in the source roster check.
pub(crate) fn preflight_saved(
    root: &Path,
    document: crate::manifest::Inspected,
    target: &str,
    saved: &[PackageUse<'_>],
    carried_watch: bool,
) -> Result<Manifest, Vec<PreflightDiagnostic>> {
    let entry = root.join("app.contract");
    let mut cx = crate::cx::CompileCx::empty();
    let mut loader = Loader::new(&mut cx, root, &entry, entry.clone(), "", &entry);
    let diagnostics = loader.admit_document(
        root,
        &entry,
        None,
        None,
        Some(target),
        document,
        saved,
        false,
        !carried_watch,
    );
    if diagnostics.is_empty() {
        Ok(loader
            .sources
            .manifest
            .expect("admission holds the manifest"))
    } else {
        Err(diagnostics)
    }
}

pub(crate) fn load_snapshot_entry(
    app: &Path,
    kind: &str,
    target: Option<&str>,
) -> Result<(Manifest, Loaded), Vec<PreflightDiagnostic>> {
    load_snapshot_entries(app, Some(kind), target, None)
}

pub(crate) fn load_snapshot_entries(
    app: &Path,
    kind: Option<&str>,
    target: Option<&str>,
    manifest: Option<&Manifest>,
) -> Result<(Manifest, Loaded), Vec<PreflightDiagnostic>> {
    with_admitted_entry(app, target, Some((kind, manifest)), |loader| {
        let path = loader.root_given.clone();
        let manifest = loader
            .sources
            .manifest
            .as_ref()
            .expect("admission holds the manifest")
            .clone();
        let mut refused = Refused::default();
        let loaded = finish_admission(loader, &path, &mut refused);
        (manifest, refused.join(loaded))
    })
}

fn with_admitted_entry<T>(
    app: &Path,
    target: Option<&str>,
    snapshot: Option<(Option<&str>, Option<&Manifest>)>,
    accepted: impl FnOnce(Loader<'_, '_>) -> T,
) -> Result<T, Vec<PreflightDiagnostic>> {
    let root = app.canonicalize().map_err(|error| {
        vec![source_diagnostic(
            super::name_error(
                "contract-use-unreadable",
                format!("{}: {error}", app.display()),
                Default::default(),
            ),
            app,
        )]
    })?;
    let (kind, supplied_manifest) = snapshot.unwrap_or_default();
    let document = supplied_manifest.map_or_else(
        || Manifest::inspect(&root),
        |manifest| {
            (
                manifest.clone(),
                root.join("app.json"),
                Vec::new(),
                Vec::new(),
            )
        },
    );
    let manifest = &document.0;
    let watch = watch_source(manifest);
    let selected = match kind {
        Some(crate::manifest::WATCH_KIND) => watch.as_deref().unwrap_or("app.contract"),
        _ => "app.contract",
    };
    let entry = app.join(selected);
    let mut cx = crate::cx::CompileCx::empty();
    let (source, read_error) = match read_entry_source(&mut cx, &root, &entry) {
        Ok(source) => (source, None),
        Err(error) => (
            EntrySource {
                key: root.join(selected),
                text: String::new(),
            },
            Some(error),
        ),
    };
    let EntrySource { key, text } = source;
    let mut loader = Loader::new(&mut cx, &root, &entry, entry.clone(), &text, &key);
    let src = read_error.is_none().then_some(text.as_str());
    loader.edge_errors.extend(read_error);
    let diagnostics = loader.admit_document(
        &root,
        &key,
        src,
        Some(&root.join("app.ts")),
        target,
        document,
        &[],
        snapshot.is_some() && kind != Some(crate::manifest::WATCH_KIND),
        true,
    );
    if diagnostics.is_empty() || (snapshot.is_some() && !has_manifest_refusal(&diagnostics)) {
        Ok(accepted(loader))
    } else {
        Err(diagnostics)
    }
}

fn watch_source(manifest: &Manifest) -> Option<String> {
    manifest.watch().ok().flatten().map(|watch| watch.source)
}

// Follow possible source values only. A path in a condition need not be an image.
fn check_android_image(src: &Expr, errors: &mut Vec<CompileError>) {
    match src {
        Expr::Str(path, span)
            if path.trim_start_matches("./").starts_with("assets/")
                && Path::new(path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("svg")) =>
        {
            errors.push(super::name_error(
                "android-svg-image",
                format!(
                    "Android cannot load `{path}` as an image. Use an inline `svg` or a PNG asset."
                ),
                *span,
            ));
        }
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => {
            check_android_image(yes, errors);
            check_android_image(no, errors);
        }
        Expr::Let { body, .. } => check_android_image(body, errors),
        _ => {}
    }
}

// Only the header needs to be known. The payload may depend on the current row.
fn refused_data_header(prefix: &str) -> bool {
    use contract_types::url::{admit_url_scheme, UrlRefusal, UrlSink};
    prefix.find(',').is_some_and(|end| {
        admit_url_scheme(&prefix[..=end], UrlSink::ImageSrc, &[])
            == Err(UrlRefusal::DisallowedDataUrl)
    })
}

// Follow possible prefixes of the result, skipping conditions and payloads.
// Preflight runs before type checking, so a cycle of calls must terminate.
fn refused_image_data_url<'a>(
    unit: usize,
    src: &'a Expr,
    imports: Option<&ImportScopes>,
    body: impl Fn(&str) -> Option<(usize, &'a Expr)>,
) -> bool {
    let mut pending = vec![(unit, src)];
    let mut called = BTreeSet::new();
    while let Some((unit, expr)) = pending.pop() {
        match expr {
            Expr::Str(text, _) if refused_data_header(text) => return true,
            Expr::Template(parts, _) => match parts.first() {
                Some(TemplatePart::Text(text)) if refused_data_header(text) => return true,
                Some(TemplatePart::Expr(first)) => pending.push((unit, first)),
                _ => {}
            },
            Expr::Binary(BinOp::Add, first, _, _) | Expr::Let { body: first, .. } => {
                pending.push((unit, first));
            }
            Expr::Ternary(_, yes, no, _)
            | Expr::Match {
                some: yes,
                none: no,
                ..
            } => {
                pending.push((unit, yes));
                pending.push((unit, no));
            }
            Expr::EnumMatch { arms, .. } => {
                pending.extend(arms.iter().map(|arm| (unit, &arm.body)));
            }
            Expr::Call(name, _, _) => {
                let key = scoped(imports, unit, super::Kind::Call, name);
                if called.insert(key) {
                    pending.extend(body(key));
                }
            }
            _ => {}
        }
    }
    false
}

impl Loader<'_, '_> {
    fn admit_document(
        &mut self,
        app_root: &Path,
        key: &Path,
        src: Option<&str>,
        data_module: Option<&Path>,
        target: Option<&str>,
        document: crate::manifest::Inspected,
        saved: &[PackageUse<'_>],
        capture_watch: bool,
        check_watch: bool,
    ) -> Vec<PreflightDiagnostic> {
        let (manifest, path, mut diagnostics, bytes) = document;
        let mut issues = Issues::new(&path, &mut diagnostics);
        if let Some(target) = target.filter(|target| !MODULE_TARGETS.contains(target)) {
            issues.named(
                "manifest-target-unknown",
                "",
                target,
                format!(
                    "Choose a target from {} instead of `{target}`.",
                    MODULE_TARGETS.join(", ")
                ),
            );
        }
        if let (Some("ios"), Some(parts)) = (target, manifest.json["launch"].as_array()) {
            for (index, part) in parts.iter().enumerate() {
                let Some(name) = part.as_str() else { continue };
                issues.named(
                    "contract-module-target-unsupported",
                    format!("/launch/{index}"),
                    name,
                    format!(
                        "iOS cannot run the `{name}` launch module or read `moduleConfig.{name}`. \
                         Remove `{name}` from `launch` in app.json for iOS."
                    ),
                );
            }
        }
        self.declaration_files.boundary = Some(self.app_root.to_path_buf());
        let app = app_root.join("app.contract");
        let watch = check_watch
            .then(|| manifest.watch().ok().flatten())
            .flatten();
        let watch_path = watch.as_ref().map(|watch| app_root.join(&watch.source));
        let mut app_roots: Vec<_> = manifest
            .widgets()
            .unwrap_or_default()
            .into_iter()
            .map(|w| w.component)
            .collect();
        app_roots.extend(
            manifest
                .live_activities()
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.component),
        );
        let app_key = app.canonicalize().unwrap_or_else(|_| app.clone());
        let watch_key = watch_path
            .as_ref()
            .map(|path| path.canonicalize().unwrap_or_else(|_| path.clone()));
        let roots = |entry: &Path| {
            let wrist = watch
                .as_ref()
                .filter(|_| watch_key.as_deref() == Some(entry));
            let primary = entry == app_key || (entry == key && wrist.is_none());
            let mut names = if primary {
                app_roots.clone()
            } else {
                Vec::new()
            };
            names.extend(wrist.map(|watch| watch.component.clone()));
            (primary || wrist.is_none(), names)
        };
        let calls = src.map_or_else(BTreeSet::new, |src| {
            self.load_for_admission(key, src, roots(key), data_module, &manifest, target)
        });
        let mut other_results = Vec::new();
        let mut provider_lookups = self.cx.observed_paths.as_ref().map(|_| Vec::new());
        let mut roster_complete = self.complete();
        let mut entry_paths = BTreeSet::new();
        if src.is_some() && watch_key.as_deref() == Some(key) {
            entry_paths.insert(app.clone());
        }
        entry_paths.extend(watch_path.iter().cloned());
        let admitted = src.map_or(app_key.as_path(), |_| key);
        for entry in entry_paths {
            let other_key = entry.canonicalize().unwrap_or_else(|_| entry.clone());
            if other_key == admitted {
                continue;
            }
            match read_entry_source(self.cx, app_root, &entry) {
                Ok(EntrySource {
                    key: other_key,
                    text: src,
                }) => {
                    let mut decl_files = std::mem::take(&mut self.declaration_files);
                    let (
                        pkgs,
                        providers,
                        admitted_watch,
                        edge_errors,
                        refused_errors,
                        decl_diags,
                        complete,
                    ) = {
                        let mut loader =
                            Loader::new(self.cx, app_root, &entry, entry.clone(), &src, &other_key);
                        std::mem::swap(&mut loader.declaration_files, &mut decl_files);
                        let boundary = loader
                            .declaration_files
                            .boundary
                            .replace(app_root.to_path_buf());
                        let calls = loader.load_for_admission(
                            &other_key,
                            &src,
                            roots(&other_key),
                            Some(&app_root.join("app.ts")),
                            &manifest,
                            target,
                        );
                        let complete = loader.complete();
                        let borrowed_pkgs = loader.packages(&calls);
                        let providers = crate::module_targets::source_web_providers(
                            app_root,
                            &manifest,
                            &loader.sources,
                            borrowed_pkgs.iter().map(|(index, _)| *index),
                            provider_lookups.as_mut(),
                        );
                        let pkgs: Vec<(
                            usize,
                            String,
                            BTreeSet<String>,
                            Option<crate::preflight::PackageRequirements>,
                        )> = borrowed_pkgs
                            .iter()
                            .map(|(idx, p)| {
                                (
                                    *idx,
                                    p.name.to_owned(),
                                    p.operations.iter().map(|s| (*s).to_owned()).collect(),
                                    p.metadata.cloned(),
                                )
                            })
                            .collect();
                        let admitted_watch = if capture_watch
                            && watch_path.as_ref() == Some(&loader.root_given)
                            && complete
                        {
                            loader.sources.package_admission =
                                loader.package_records(&borrowed_pkgs, &providers);
                            loader.sources.admission_importer = loader.sources.paths[0]
                                .canonicalize()
                                .ok()
                                .and_then(|path| {
                                    path.parent()?
                                        .strip_prefix(app_root)
                                        .ok()
                                        .map(Path::to_path_buf)
                                })
                                .unwrap_or_default();
                            loader.sources.manifest = Some(manifest.clone());
                            let path = loader.root_given.clone();
                            let loaded = loader.finish(&path, Ok(()));
                            let refused = std::mem::take(&mut loader.refused);
                            Some(Box::new(
                                refused.join(loaded).map(|file| (file, loader.sources)),
                            ))
                        } else {
                            None
                        };
                        loader.declaration_files.boundary = boundary;
                        std::mem::swap(&mut loader.declaration_files, &mut decl_files);
                        (
                            pkgs,
                            providers,
                            admitted_watch,
                            loader.edge_errors,
                            loader.refused.errors,
                            loader.declaration_diagnostics,
                            complete,
                        )
                    };
                    self.declaration_files = decl_files;
                    roster_complete &= complete;
                    if let Some(watch_loaded) = admitted_watch {
                        self.sources.admitted_watch = Some(watch_loaded);
                    }
                    self.edge_errors.extend(edge_errors);
                    self.edge_errors.extend(refused_errors);
                    self.declaration_diagnostics.extend(decl_diags);
                    other_results.push((pkgs, providers));
                }
                Err(mut error) => {
                    roster_complete = false;
                    error.file = Some(entry.into_boxed_path());
                    self.edge_errors.push(error);
                }
            }
        }
        self.check_local_tags(&manifest);
        let own = self.packages(&calls);
        // Each loaded interface's web provider is selected once: admission
        // checks its requirements and the package record keeps the same one.
        let own_providers = crate::module_targets::source_web_providers(
            app_root,
            &manifest,
            &self.sources,
            own.iter().map(|(index, _)| *index),
            provider_lookups.as_mut(),
        );
        let admission = self.package_records(&own, &own_providers);
        let others: Vec<Vec<(usize, PackageUse<'_>)>> = other_results
            .iter()
            .map(|(pkgs, _)| {
                pkgs.iter()
                    .map(|(idx, name, ops, meta)| {
                        (
                            *idx,
                            PackageUse {
                                name: name.as_str(),
                                metadata: meta.as_ref(),
                                operations: ops.iter().map(String::as_str).collect(),
                            },
                        )
                    })
                    .collect()
            })
            .collect();
        // The provider's requirements apply to what the interface reaches
        // wherever web is among the targets the requirements are checked for.
        let targets = crate::preflight::selected_targets(&manifest.json, target);
        let web = targets.is_empty() || targets.contains(&"web");
        let providers: Vec<_> = std::iter::once((&own, &own_providers))
            .chain(
                others
                    .iter()
                    .zip(other_results.iter().map(|(_, provs)| provs)),
            )
            .filter(|_| web)
            .flat_map(|(packages, selected)| {
                packages.iter().filter_map(|(index, package)| {
                    let selected = selected.get(index)?.clone();
                    let requirements = selected.and_then(|provider| provider.requirements());
                    Some((package.name, package.operations.clone(), requirements))
                })
            })
            .collect();
        let mut selected: Vec<_> = own
            .into_iter()
            .chain(others.iter().flat_map(|packages| packages.iter().cloned()))
            .map(|(_, package)| package)
            .collect();
        for (name, operations, provider) in &providers {
            match provider {
                Ok(requirements) => selected.push(PackageUse {
                    name,
                    metadata: Some(requirements),
                    operations: operations.clone(),
                }),
                Err(message) => {
                    let (code, remedy) = message
                        .split_once(": ")
                        .unwrap_or(("bake-implementation-missing", message));
                    issues.named(
                        code,
                        format!("/implementations/{}/web", crate::preflight::segment(name)),
                        name,
                        remedy.to_owned(),
                    );
                }
            }
        }
        check_packages(
            &mut issues,
            &manifest,
            target,
            &selected,
            saved,
            roster_complete,
        );
        issues.diagnostics.append(&mut self.declaration_diagnostics);
        issues.diagnostics.extend(
            self.refused
                .errors
                .iter()
                .chain(&self.edge_errors)
                .cloned()
                .map(|error| source_diagnostic(error, &self.root_given)),
        );
        diagnostics.sort_unstable();
        diagnostics.dedup();
        if let (Some(paths), Some(lookups)) = (&mut self.cx.observed_paths, provider_lookups) {
            paths.extend(lookups);
        }
        self.sources.package_admission = admission;
        self.sources.admission_importer = key
            .parent()
            .and_then(|dir| dir.strip_prefix(self.app_root).ok())
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        self.sources.manifest = Some(manifest);
        self.sources.manifest_bytes = bytes;
        diagnostics
    }

    fn complete(&self) -> bool {
        self.edge_errors.is_empty()
            && self.refused.errors.is_empty()
            && self.declaration_diagnostics.is_empty()
    }

    fn load_for_admission(
        &mut self,
        key: &Path,
        src: &str,
        (primary, names): (bool, Vec<String>),
        data_module: Option<&Path>,
        manifest: &Manifest,
        target: Option<&str>,
    ) -> BTreeSet<String> {
        let clipboard = crate::preflight::lists_package(manifest, "@exact/clipboard");
        self.keep_going = true;
        if let Err(errors) = self.load_source(key, src, 0) {
            self.edge_errors.extend(errors);
        }
        if self.units.is_empty() {
            self.keep_going = false;
            return BTreeSet::new();
        }
        if let Err(errors) = self.prepare_members() {
            self.edge_errors.extend(errors);
        }
        if primary {
            if let Err(errors) = self.link_locals(manifest) {
                self.edge_errors.extend(errors);
            }
        }
        if let Some(module) = data_module.filter(|_| primary) {
            if let Err(errors) = self.load_data_packages(module) {
                self.edge_errors.extend(errors);
            }
        }
        let mut imports = self.admission_scopes();
        let (roots, reached) = self.reached(imports.as_ref(), primary, &names);
        let mut tags = BTreeSet::new();
        let functions = std::cell::LazyCell::new(|| {
            let mut bodies = HashMap::new();
            for (unit, source) in self.units.iter().enumerate() {
                for f in &source.file.fns {
                    let key = scoped(imports.as_ref(), unit, super::Kind::Call, &f.name);
                    bodies.insert(key, (unit, &f.body));
                }
            }
            bodies
        });
        for &(unit, index) in &reached {
            for node in Node::walk(&self.units[unit].file.components[index].view) {
                let Node::Element {
                    tag, positional, ..
                } = node
                else {
                    continue;
                };
                if contract_lower::is_module_tag(tag) {
                    tags.insert(
                        scoped(imports.as_ref(), unit, super::Kind::Component, tag).to_owned(),
                    );
                }
                if !primary || tag != "image" {
                    continue;
                }
                let Some(src) = positional.first() else {
                    continue;
                };
                match target {
                    Some("android") => check_android_image(src, &mut self.edge_errors),
                    Some("ios")
                        if refused_image_data_url(unit, src, imports.as_ref(), |name| {
                            functions.get(name).copied()
                        }) =>
                    {
                        self.edge_errors.push(super::name_error(
                            "ios-image-data-url",
                            "iOS cannot load this image data URL. For SVG, bind `d` and `fill` on a `path` inside an inline `svg`. For raster images, use a PNG asset.".into(),
                            src.span(),
                        ));
                    }
                    _ => {}
                }
            }
        }
        let before = self.units.len();
        if let Err(errors) = self.load_view_packages(&tags) {
            self.edge_errors.extend(errors);
        }
        if self.units.len() != before {
            imports = self.admission_scopes();
        }
        let (mut calls, writes_clipboard) =
            self.operations(imports.as_ref(), &roots, &reached, clipboard);
        if writes_clipboard {
            let before = self.units.len();
            match self.load_clipboard_writer() {
                Ok(unit) => {
                    if self.units.len() != before {
                        imports = self.admission_scopes();
                        calls = self.operations(imports.as_ref(), &roots, &reached, false).0;
                    }
                    if let Some((unique, _)) = &imports {
                        match unique[unit].get(&(super::Kind::Call, "writeText".into())) {
                            Some(name) => { calls.insert(name.clone()); }
                            None => self.edge_errors.push(super::name_error("contract-use-declaration",
                                "The installed clipboard declaration has no `writeText` operation. Restore the SDK declaration.".into(), Default::default())),
                        }
                    }
                }
                Err(errors) => self.edge_errors.extend(errors),
            }
        }
        calls.extend(tags);
        calls.extend(
            self.sources
                .views
                .values()
                .filter(|view| self.sources.linked_locals.contains(&view.package))
                .map(|view| view.tag.clone()),
        );
        self.imports = imports;
        self.keep_going = false;
        let sources = &self.sources;
        for error in &mut self.edge_errors {
            if error.file.is_none() {
                *error = sources.resolve(error.clone());
            }
        }
        calls
    }

    // Match admission's reachable, unshadowed copyText calls before allocating plan names.
    pub(super) fn load_implicit_clipboard(&mut self) -> Result<(), Vec<CompileError>> {
        let imports = (self.units.len() > 1)
            .then(|| self.import_scopes())
            .transpose()?;
        let (roots, reached) = self.reached(imports.as_ref(), true, &[]);
        let (_, writes) = self.operations(imports.as_ref(), &roots, &reached, true);
        if writes {
            self.load_clipboard_writer()?;
        }
        Ok(())
    }

    /// The built-in command uses the SDK writer even without a named Contract import.
    fn load_clipboard_writer(&mut self) -> Result<usize, Vec<CompileError>> {
        let name = "@exact/clipboard";
        let span = Default::default();
        let resolved = crate::resolve::resolve_within_in(
            self.cx.policy.as_mut(),
            name,
            self.app_root,
            &Origin::App,
            self.app_root,
            &mut self.sources.consulted,
            true,
        )
        .map_err(|(id, message)| vec![super::name_error(id, message, span)])?;
        if !matches!(resolved.origin, Origin::Pinned(_)) {
            return Err(vec![super::name_error("contract-use-declaration",
                "`copyText` requires the SDK clipboard writer. Import the installed package's write operation to use it.".into(), span)]);
        }
        self.load_resolved(
            resolved,
            crate::module_targets::PackageStep::data(name, String::new()),
            "the clipboard writer used by `copyText`",
            span,
        )
    }

    fn admission_scopes(&mut self) -> Option<ImportScopes> {
        if self.units.len() <= 1 {
            return None;
        }
        match self.import_scopes() {
            Ok(imports) => Some(imports),
            Err(errors) => {
                self.edge_errors.extend(errors);
                None
            }
        }
    }

    // The merged program starts with the first component in source load order.
    pub(super) fn primary_component_unit(&self) -> Option<usize> {
        self.units
            .iter()
            .position(|unit| !unit.file.components.is_empty())
    }

    fn reached(
        &self,
        imports: Option<&ImportScopes>,
        primary: bool,
        names: &[String],
    ) -> (BTreeSet<(usize, usize)>, BTreeSet<(usize, usize)>) {
        let components: HashMap<_, _> = self
            .units
            .iter()
            .enumerate()
            .flat_map(|(unit, file)| {
                file.file
                    .components
                    .iter()
                    .enumerate()
                    .map(move |(index, c)| {
                        let key = imports
                            .and_then(|(unique, _)| {
                                unique[unit].get(&(super::Kind::Component, c.name.clone()))
                            })
                            .unwrap_or(&c.name);
                        (key.as_str(), (unit, index))
                    })
            })
            .collect();
        let mut roots: BTreeSet<_> = names
            .iter()
            .filter_map(|name| {
                components
                    .get(scoped(imports, 0, super::Kind::Component, name))
                    .copied()
            })
            .collect();
        if let Some(unit) = primary.then(|| self.primary_component_unit()).flatten() {
            roots.insert((unit, 0));
        }
        let mut pending: Vec<_> = roots.iter().copied().collect();
        let mut reached = BTreeSet::new();
        while let Some((unit, index)) = pending.pop() {
            if !reached.insert((unit, index)) {
                continue;
            }
            let component = &self.units[unit].file.components[index];
            pending.extend(Node::walk(&component.view).filter_map(|node| {
                let Node::Use { name, .. } = node else {
                    return None;
                };
                components
                    .get(scoped(imports, unit, super::Kind::Component, name))
                    .copied()
            }));
        }
        (roots, reached)
    }

    fn operations(
        &mut self,
        imports: Option<&ImportScopes>,
        roots: &BTreeSet<(usize, usize)>,
        reached: &BTreeSet<(usize, usize)>,
        clipboard: bool,
    ) -> (BTreeSet<String>, bool) {
        let mut writes_clipboard = false;
        let mut calls = BTreeSet::new();
        if !clipboard && self.package_metadata.is_empty() {
            return (calls, false);
        }
        let Some(entry) = self.units.first_mut() else {
            return (calls, false);
        };
        let mut routing = File {
            routes: entry.file.routes.take(),
            ..File::default()
        };
        calls.extend(
            contract_syntax::scope::sources(&mut routing)
                .into_iter()
                .map(|call| scoped(imports, 0, super::Kind::Call, &call).to_owned()),
        );
        entry.file.routes = routing.routes;
        let events: BTreeSet<_> = self
            .units
            .iter()
            .enumerate()
            .flat_map(|(unit, loaded)| {
                loaded
                    .file
                    .modules
                    .iter()
                    .filter(|m| m.kind == contract_syntax::ModuleKind::Event)
                    .map(move |m| scoped(imports, unit, super::Kind::Call, &m.name).to_owned())
            })
            .collect();
        let clipboard_aliases: BTreeSet<_> = (0..self.units.len())
            .filter(|&unit| clipboard && self.names_module(unit, "copyText"))
            .collect();
        for &(unit, index) in reached {
            let loaded = &mut self.units[unit];
            let component = &mut loaded.file.components[index];
            let mut names = |unit: usize, component: &mut contract_syntax::Component| {
                let shadowed = clipboard_aliases.contains(&unit)
                    || component.actions.iter().any(|a| a.name == "copyText");
                contract_syntax::scope::component_sources_with_commands(component, |name| {
                    writes_clipboard |= clipboard && name == "copyText" && !shadowed;
                })
                .into_iter()
                .map(move |call| scoped(imports, unit, super::Kind::Call, &call).to_owned())
            };
            calls.extend(names(unit, component));
            if roots.contains(&(unit, index)) && !events.is_empty() {
                calls.extend(
                    crate::module_events::outer_event_names(component)
                        .map(|attr| scoped(imports, unit, super::Kind::Call, attr))
                        .filter(|name| events.contains(*name))
                        .map(str::to_owned),
                );
            }
            let members: Vec<_> = loaded
                .parts
                .iter()
                .filter(|part| part.component == index)
                .map(|part| part.unit)
                .collect();
            for member in members {
                if let Some(component) = &mut self.units[member].file.members {
                    calls.extend(names(member, component));
                }
            }
        }
        (calls, writes_clipboard)
    }

    fn package_records(
        &self,
        packages: &[(usize, PackageUse<'_>)],
        providers: &BTreeMap<usize, Result<crate::module_targets::WebProvider, String>>,
    ) -> Vec<crate::module_targets::SavedPackage> {
        let mut packages: Vec<_> = packages.iter().collect();
        packages.sort_by_key(|(index, _)| *index);
        packages
            .into_iter()
            .map(|(index, package)| crate::module_targets::SavedPackage {
                name: package.name.to_owned(),
                digest: self.sources.digests[*index].clone(),
                operations: package
                    .operations
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect(),
                events: self.units[*index]
                    .file
                    .modules
                    .iter()
                    .filter(|module| {
                        module.kind == contract_syntax::ModuleKind::Event
                            && package.operations.contains(module.declared.as_str())
                    })
                    .map(|module| (module.package.clone(), module.declared.clone()))
                    .collect(),
                path: self.package_path(*index),
                implementations: self
                    .sources
                    .endorsed
                    .get(index)
                    .into_iter()
                    .flatten()
                    .map(|implementation| {
                        (
                            implementation.subpath.clone(),
                            implementation.digest.clone(),
                        )
                    })
                    .collect(),
                web_provider: providers
                    .get(index)
                    .and_then(|provider| provider.as_ref().ok())
                    .map(crate::module_targets::WebProvider::identity),
                selected_provider: providers.get(index).cloned(),
                owner: self.units[*index]
                    .file
                    .modules
                    .iter()
                    .find_map(|module| crate::module_targets::operation_owner(&module.substitute)),
            })
            .collect()
    }

    fn check_local_tags(&mut self, manifest: &Manifest) {
        let Some((_, scopes)) = &self.imports else {
            return;
        };
        if !self
            .sources
            .views
            .values()
            .any(|v| v.package.starts_with("local/"))
        {
            return;
        }
        let legacy = crate::native::roster(manifest).unwrap_or_default();
        for (unit, scope) in self.units.iter().zip(scopes) {
            for (tag, span) in contract_lower::module_tags(&unit.file) {
                let binding = scope.names.get(&(super::Kind::Component, tag.clone()));
                let bound = binding.unwrap_or(&tag);
                if self
                    .sources
                    .views
                    .get(bound)
                    .is_some_and(|v| v.package.starts_with("local/"))
                {
                    let why = if binding.is_none() {
                        format!("`{tag}` is a generated tag. Import the view by its declared name.")
                    } else if legacy.contains(&tag)
                        || (tag != *bound && self.sources.views.contains_key(&tag))
                    {
                        format!("`{tag}` already names another view. Rename the import with `as`.")
                    } else {
                        continue;
                    };
                    self.edge_errors
                        .push(self.sources.resolve(super::name_error(
                            "contract-use-view-tag",
                            why,
                            span,
                        )));
                }
            }
        }
    }

    fn packages<'a>(&'a self, calls: &BTreeSet<String>) -> Vec<(usize, PackageUse<'a>)> {
        self.package_metadata
            .iter()
            .filter_map(|(&index, metadata)| {
                let name = match &self.sources.origins[index] {
                    Origin::Pinned(name) | Origin::Package { name, .. } => name,
                    _ => return None,
                };
                let mut operations: BTreeSet<_> = self.units[index]
                    .file
                    .modules
                    .iter()
                    .filter(|m| {
                        m.imported
                            || self.imports.as_ref().is_some_and(|(unique, _)| {
                                unique[index]
                                    .get(&(super::Kind::Call, m.name.clone()))
                                    .is_some_and(|name| calls.contains(name))
                            })
                    })
                    .map(|m| m.declared.as_str())
                    .collect();
                if name.starts_with("local/") {
                    if let Some((unique, _)) = &self.imports {
                        operations.extend(unique[index].iter().filter_map(
                            |((kind, declared), tag)| {
                                (*kind == super::Kind::Component && calls.contains(tag))
                                    .then_some(declared.as_str())
                            },
                        ));
                    }
                }
                Some((
                    index,
                    PackageUse {
                        name,
                        metadata: metadata.as_ref(),
                        operations,
                    },
                ))
            })
            .collect()
    }
}

fn scoped<'a>(
    imports: Option<&'a ImportScopes>,
    unit: usize,
    kind: super::Kind,
    name: &'a str,
) -> &'a str {
    imports
        .and_then(|(_, scopes)| scopes[unit].names.get(&(kind, name.to_owned())))
        .map_or(name, String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_source;
    use std::time::Instant;

    #[test]
    fn published_builds_open_only_each_named_declaration() {
        let sdk = crate::root::sdk_root();
        for (fixture, expected) in [
            ("apps/hello", 0),
            ("contract/cli/tests/fixtures/preflight", 3),
        ] {
            let path = sdk.join(fixture).join("app.contract");
            let start = Instant::now();
            let built =
                crate::compile_path_for_build(&path, contract_lower::Profile::Web, Some("ios"))
                    .unwrap();
            let (_, map) = built.compiled.0.unwrap();
            let (_, sources) = map.as_ref().unwrap().parts();
            assert_eq!(sources.declaration_opens, expected);
            println!(
                "{fixture}: {expected} declaration opens, {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn admitting_named_declarations_refuses_a_seeded_extra_open() {
        const IMPORTS: [(&str, &str); 8] = [
            ("readText", "clipboard"),
            ("startAudioRecording", "media"),
            ("getInfo", "device"),
            ("dismiss", "keyboard"),
            ("pickMedia", "photos"),
            ("authenticate", "local-auth"),
            ("scheduleLocal", "notifications"),
            ("deletePartition", "webview"),
        ];
        let root = crate::root::sdk_root()
            .join("apps/hello")
            .canonicalize()
            .unwrap();
        let path = root.join("app.contract");
        let hello = read_source(&path).unwrap();
        let bound = |opens, named| (opens <= named).then_some(()).ok_or((opens, named));
        for named in [0, 1, 8] {
            let mut source = String::new();
            for (operation, package) in &IMPORTS[..named] {
                source.push_str(&format!("use {operation} from \"@exact/{package}\"\n"));
            }
            source.push_str(&hello);
            let start = Instant::now();
            let mut cx = crate::cx::CompileCx::empty();
            let mut loader = Loader::new(&mut cx, &root, &path, path.clone(), &source, &path);
            assert_eq!(
                loader
                    .admit_document(
                        &root,
                        &path,
                        Some(&source),
                        Some(&root.join("app.ts")),
                        Some("ios"),
                        Manifest::inspect(&root),
                        &[],
                        false,
                        true
                    )
                    .len(),
                named
            );
            let opens = loader.declaration_files.opens;
            assert_eq!(opens, named);
            assert!(bound(opens, named).is_ok());
            println!("{named} names, {opens} opens, {:?}", start.elapsed());
            let registry = crate::resolve::pinned_declarations();
            loader
                .declaration_files
                .read_at(&registry, &registry.join("background.json"))
                .unwrap();
            assert_eq!(
                bound(loader.declaration_files.opens, named),
                Err((named + 1, named))
            );
        }
    }
}
