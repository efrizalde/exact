//! File loading and source identity shared by Contract compilation and navigation.
//! @ref LLP 1017.000 P8; LLP 1035.005 D2/D3; LLP 1091 (module scope).

mod data;
mod entry_file;
mod helpers;
mod home;
mod library;
mod load;
mod members;
mod preflight;
pub(crate) use entry_file::{read_entry_source, read_relative, EntrySource};
use helpers::{builtin_types, compiler_call, declarations, described, unknown, use_error};
pub(crate) use helpers::{name_error, unreadable_target};
pub(crate) use members::standalone_members;
pub(crate) use preflight::{
    load_admitted, load_snapshot_entries, load_snapshot_entry, preflight_entries, preflight_saved,
};
pub(crate) mod packages;
mod refused;
mod static_data;
pub(crate) use static_data::check_text_data_decls;
mod tail;
pub(crate) use tail::graph_base_from_compiled;
mod uses;
pub use tail::GraphBase;
pub(crate) use uses::{apply as apply_use_lines, use_fixes as collect_use_fixes, UseLine};

pub(crate) use refused::Refused;

use crate::cx::CompileCx;
use crate::resolve::{resolve_reading_in, Origin, ResolveInputs, Unreadable};
use crate::CompileError;
use contract_syntax::scope::{rescope, Elsewhere, Kind, Scope, STATUS_CALLS};
use contract_syntax::{File, NameSpans, Span, UseDecl};
use load::digest;
pub(crate) use load::{load_partial_in, load_partial_with_sources};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// A file's scope by local name: each name a `use` of the file may write,
/// with every meaning it has there (its namespace and program-unique name).
type ByLocal = HashMap<String, Vec<(Kind, String)>>;

#[cfg(test)]
thread_local! {
    pub(crate) static LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone)]
pub(crate) struct Sources {
    pub(crate) allow_web_options: bool,
    /// Watch plans share GUI lowering but have their own root and tools.
    pub(crate) watch_entry: bool,
    paths: Vec<PathBuf>,
    /// Where each source came from, by source id (LLP 1091 D10).
    pub(crate) origins: Vec<Origin>,
    /// Every name a `use` brought, resolved, for navigation.
    pub(crate) imports: Vec<Import>,
    /// Every package a `use` reached, by each name it was reached by (one
    /// directory installed under two names is two), in order.
    pub(crate) packages: Vec<Package>,
    /// Every `package.json` a resolution read, refused or not.
    pub(crate) consulted: Vec<PathBuf>,
    /// Each source's text as compiled, its SHA-256 (hex), by source id: the
    /// source map says them, so a reader knows a file has not moved since
    /// (LLP 1122 D5, D6's fail-closed rule).
    pub(crate) digests: Vec<String>,
    /// Each source's home, by source id, as its components' identities
    /// name it (`home`; LLP 1121 D15): the source map says it, so a reader
    /// names a param by its full name from the file it reads it in.
    pub(crate) homes: Vec<Option<String>>,
    /// Each source's text as compiled, by source id: the source map checks
    /// a row's written place against it (LLP 1122 D6), never the disk.
    pub(crate) texts: Vec<std::sync::Arc<str>>,
    pub(crate) manifest: Option<crate::Manifest>,
    pub(crate) manifest_bytes: Vec<u8>,
    pub(crate) package_admission: Vec<crate::module_targets::SavedPackage>,
    pub(crate) linked_locals: std::collections::BTreeSet<String>,
    pub(crate) absent_package_designs: HashSet<PathBuf>,
    pub(crate) endorsed: HashMap<usize, Vec<crate::declaration::Endorsed>>,
    pub(crate) admission_importer: PathBuf,
    pub(crate) admission_root: PathBuf,
    pub(crate) admitted_watch: Option<Box<preflight::Loaded>>,
    entry_names: HashMap<(Kind, String), String>,
    pub(crate) views: std::collections::BTreeMap<String, crate::package_views::PackageView>,
    #[cfg(test)]
    pub(crate) declaration_opens: usize,
    /// The app's selected design, by source id.
    pub(crate) app_design_source: Option<usize>,
    /// The literals a motion token was written into, or that a component's
    /// argument names one in (LLP 1121 D3): what `uses` reports for one.
    pub(crate) motion: Vec<contract_lower::motion::Site>,
    /// Each `var()` whose fallback the loader dropped (LLP 1153 D6): one
    /// warning says them.
    pub(crate) var_fallbacks: Vec<(Span, String)>,
}

/// One name a `use` brought: where it is written, and the declaration it
/// means, by namespace and program-unique name.
#[derive(Clone)]
pub(crate) struct Import {
    pub(crate) span: Span,
    pub(crate) kind: Kind,
    pub(crate) name: String,
}
impl Sources {
    /// Map each source from where it was captured to where it lives: the
    /// first `(captured, original)` pair whose captured directory holds it
    /// (a bake's stage, and each package mirrored into the stage's
    /// `node_modules`, listed first; LLP 1091 D10).
    /// Each source's path, by source id.
    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    pub(crate) fn relocate(&mut self, moves: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        let moves = moves
            .iter()
            .map(|(captured, original)| {
                let canonical = captured.canonicalize().map_err(|e| e.to_string())?;
                Ok((captured, canonical, original))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let paths = self
            .paths
            .iter()
            .zip(&self.origins)
            .map(|(path, origin)| {
                if !path.is_absolute() || matches!(origin, Origin::Builtin | Origin::Pinned(_)) {
                    // An `exact:` module or built-in declaration, outside the app root.
                    return Ok(path.clone());
                }
                moves
                    .iter()
                    .find_map(|(captured, canonical, original)| {
                        path.strip_prefix(captured)
                            .or_else(|_| path.strip_prefix(canonical))
                            .ok()
                            .map(|relative| original.join(relative))
                    })
                    .ok_or_else(|| {
                        format!(
                            "source {} is outside captured root {}",
                            path.display(),
                            moves
                                .last()
                                .map(|(captured, ..)| captured.display().to_string())
                                .unwrap_or_default()
                        )
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.paths = paths;
        Ok(())
    }

    /// Every source's path and the SHA-256 of its text as compiled.
    pub(crate) fn digested(&self) -> impl Iterator<Item = (&Path, &str)> + '_ {
        self.paths
            .iter()
            .map(PathBuf::as_path)
            .zip(self.digests.iter().map(String::as_str))
    }

    /// Source `id`'s home, as its components' identities name it.
    pub(crate) fn home(&self, id: usize) -> Option<&str> {
        self.homes.get(id).and_then(|h| h.as_deref())
    }

    pub(crate) fn path(&self, span: contract_syntax::Span) -> &Path {
        &self.paths[span.source_id as usize]
    }
    pub(crate) fn resolve(&self, mut error: CompileError) -> CompileError {
        error.file = Some(self.path(error.span).into());
        for related in error.related.iter_mut() {
            // A related location that already names its file is no source of this graph.
            related
                .file
                .get_or_insert_with(|| self.path(related.span).to_path_buf());
        }
        error
    }
}

/// Check authored component or declaration files without lowering a plan.
pub(crate) fn check_source_types(
    file: &File,
    strings: Option<Arc<contract_types::strings::Strings>>,
) -> Result<
    (contract_types::Types, Option<contract_syntax::Expanded>),
    Vec<contract_types::TypeError>,
> {
    if file.components.is_empty() {
        let shapes = contract_types::check_declarations(file, strings).map_err(|e| vec![e])?;
        if !shapes.refused.is_empty() {
            return Err(shapes.refused);
        }
        return Ok((
            contract_types::Types {
                shapes,
                components: Vec::new(),
            },
            None,
        ));
    }
    contract_types::check_all(file, false, contract_lower::tags::style, strings)
        .map(|checked| (checked.types, Some(checked.expanded)))
        .map_err(|errors| errors.into_iter().take(crate::MAX_DIAGNOSTICS).collect())
}

pub(crate) fn load(
    path: &Path,
    src: &str,
    app_root: &Path,
) -> Result<(File, Sources), Vec<CompileError>> {
    let mut cx = CompileCx::empty();
    load_in(&mut cx, path, src, app_root)
}

pub(crate) fn load_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    app_root: &Path,
) -> Result<(File, Sources), Vec<CompileError>> {
    let mut refused = Refused::default();
    let loaded = load_partial_in(cx, path, src, app_root, &mut refused);
    refused.join(loaded)
}

/// Every source [`load_partial`] would read, read on past a `use` or
/// `members` line that refuses, and none of them scoped: what navigation
/// reads file by file when the program does not load.
pub(crate) fn read_all_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    app_root: &Path,
) -> Sources {
    let root_key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut loader = Loader::new(cx, app_root, path, path.to_path_buf(), src, &root_key);
    loader.keep_going = true;
    let _ = loader.load_source(&root_key, src, 0);
    loader.sources
}

impl Loader<'_, '_> {
    fn observe_paths(&mut self) {
        if let Some(paths) = &mut self.cx.observed_paths {
            paths.extend_from_slice(&self.sources.paths);
            paths.extend_from_slice(&self.sources.consulted);
        }
    }

    fn check_collection_count<'b>(
        &self,
        units: impl Iterator<Item = &'b Unit>,
    ) -> Result<(), Vec<CompileError>> {
        let declarations = units.flat_map(|unit| unit.file.collections());
        if let Some((error, first)) = contract_types::collection_count_error(declarations) {
            let mut error = CompileError::from(error);
            let file = self.shown(first.source_id as usize);
            error
                .message
                .push_str(&format!(" (first declared in `{file}`)"));
            error.related = Box::new([crate::RelatedLocation {
                span: first,
                file: None,
                note: "first collection declared here".into(),
            }]);
            return Err(vec![self.sources.resolve(error)]);
        }
        Ok(())
    }

    /// The program rooted at `path` (canonically `root_key`), loaded and scoped.
    fn finish(
        &mut self,
        path: &Path,
        authored: Result<(), Vec<CompileError>>,
    ) -> Result<File, Vec<CompileError>> {
        let resolve = |sources: &Sources, all: Vec<CompileError>| {
            all.into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>()
        };
        if let Err(all) = authored.and_then(|()| self.load_implicit_packages()) {
            return Err(resolve(&self.sources, all));
        }
        if let Err(all) = self.load_static_data() {
            return Err(resolve(&self.sources, all));
        }
        self.check_collection_count(self.units.iter())?;
        // Each component's `param.` names, as their tokens (LLP 1121 D15),
        // before anything reads a row.
        let mut params_refused: Vec<CompileError> = Vec::new();
        let mut owned = Vec::new();
        for unit in &mut self.units {
            owned.extend(contract_lower::params::owned(&unit.file));
            params_refused.extend(
                contract_lower::params::rewrite(&mut unit.file)
                    .into_iter()
                    .map(CompileError::from),
            );
            // Read by a row, before a motion param is written into it.
            params_refused.extend(
                contract_lower::params::unused(&unit.file)
                    .into_iter()
                    .map(CompileError::from),
            );
        }
        let params: Vec<_> = self
            .units
            .iter()
            .flat_map(|u| contract_lower::params::tokens(&u.file))
            .collect();
        params_refused.extend(
            contract_lower::params::collisions(&params)
                .into_iter()
                .map(CompileError::from),
        );
        if !params_refused.is_empty() {
            return Err(resolve(&self.sources, params_refused));
        }
        // The design, read before scoping: its motion tokens, and the params of
        // those kinds, are written into the views first (`contract_lower::motion`).
        let bindable = self.sources.manifest.as_ref().map_or_else(
            || code_beside(path),
            |manifest| code_beside_manifest(path, &manifest.json),
        );
        let design = design(self.cx, path, &mut self.sources, bindable).map_err(|e| vec![e])?;
        let package_designs = packages::designs(
            self.cx.policy.as_mut(),
            &mut self.sources,
            bindable,
            self.cx.observed_paths.as_deref_mut(),
        )
        .map_err(|e| vec![e])?;
        // The design's components that aren't Contract, and its packages'
        // designs' (stage 12 B1), named and checked as Contract params are
        // (D15).
        if design.is_some() || !package_designs.is_empty() {
            let (mut designed, mut refused) = (Vec::new(), Vec::new());
            for d in design.iter().chain(&package_designs) {
                let (tokens, errors) = contract_lower::params::design_tokens(d);
                designed.extend(tokens);
                refused.extend(errors);
            }
            let all: Vec<_> = params.iter().chain(&designed).cloned().collect();
            refused.extend(contract_lower::params::collisions(&all));
            if !refused.is_empty() {
                return Err(resolve(
                    &self.sources,
                    refused.into_iter().map(CompileError::from).collect(),
                ));
            }
        }
        let identities: Vec<String> = self
            .units
            .iter()
            .flat_map(|u| contract_lower::params::identities(&u.file))
            .collect();
        let (motion, vars) = contract_lower::motion::tokens_and_var_tokens(
            design.as_ref().map(|d| d.text.as_str()),
            &package_designs,
            &params,
            &identities,
            self.units.first().and_then(|u| u.file.theme.as_ref()),
        );
        self.motion = motion;
        self.vars = Some(vars);
        let library = library::read(&self.sources, self.app_root);
        match self.scope() {
            Ok((mut file, mut scopes)) => {
                contract_syntax::normalize_merged(&mut file)
                    .map_err(|e| resolve(&self.sources, vec![e.into()]))?;
                let escaped = contract_lower::params::escaped(&file, &owned);
                if !escaped.is_empty() {
                    let all = escaped.into_iter().map(CompileError::from).collect();
                    return Err(resolve(&self.sources, all));
                }
                file.library = library.components;
                file.library_packages = library.packages;
                file.design = design;
                file.package_designs = package_designs;
                crate::modules::desugar(&mut file, &scopes)
                    .map_err(|all| resolve(&self.sources, all))?;
                self.sources.entry_names = std::mem::take(&mut scopes[0].names);
                Ok(file)
            }
            Err(all) => Err(resolve(&self.sources, all)),
        }
    }
}

/// The refusal of a component file outside the app in no named package.
const UNNAMED: &str = "contract-package-unnamed";

/// [`UNNAMED`]'s words: the package as its `use` named it, never its path.
fn unnamed(package: &str) -> String {
    format!("the package `{package}` is outside the app and its `package.json` has no `name`: a package outside the app needs a name in its package.json")
}

/// Where the app's design is (LLP 1121 D2): the file `app.json`'s
/// `"forma"` names, else `app.forma` beside the app's `app.contract`.
pub fn design_path(root: &Path) -> Option<PathBuf> {
    let cx = CompileCx::empty();
    design_path_in(&cx, root)
}

pub(crate) fn design_path_in(cx: &CompileCx<'_>, root: &Path) -> Option<PathBuf> {
    let dir = root.parent()?;
    let manifest = read_design_manifest(dir);
    design_path_from(cx, root, manifest.as_ref())
}

fn read_design_manifest(dir: &Path) -> Option<serde_json::Value> {
    std::fs::read_to_string(dir.join("app.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn design_path_from(
    cx: &CompileCx<'_>,
    root: &Path,
    manifest: Option<&serde_json::Value>,
) -> Option<PathBuf> {
    let dir = root.parent()?;
    let named = manifest.and_then(|app| app.get("forma")?.as_str().map(|p| dir.join(p)));
    named.or_else(|| {
        let beside = dir.join("app.forma");
        (root.file_name()? == "app.contract"
            && (beside.is_file() || cx.has_design_overlay(&beside)))
        .then_some(beside)
    })
}

fn read_design(cx: &CompileCx<'_>, path: &Path) -> std::io::Result<String> {
    cx.design_text(path)
        .map_or_else(|| std::fs::read_to_string(path), Ok)
}

/// The app's design, read (LLP 1121 D2), and a source of its own, so a
/// refusal in it names it.
fn design(
    cx: &CompileCx<'_>,
    root: &Path,
    sources: &mut Sources,
    bindable: bool,
) -> Result<Option<contract_syntax::DesignSource>, CompileError> {
    let path = sources.manifest.as_ref().map_or_else(
        || design_path_in(cx, root),
        |manifest| design_path_from(cx, root, Some(&manifest.json)),
    );
    let Some(path) = path else {
        return Ok(None);
    };
    let key = path.canonicalize().unwrap_or_else(|_| path.clone());
    let text = read_design(cx, &path).map_err(|e| CompileError {
        pass: "use",
        id: "forma-unreadable".into(),
        message: format!("the app's design `{}`: {e}", path.display()),
        span: Span::default(),
        file: Some(path.clone().into()),
        related: Box::new([]),
    })?;
    sources.app_design_source = Some(sources.paths.len());
    sources.paths.push(path.clone());
    sources.origins.push(Origin::App);
    sources.digests.push(digest(&text));
    sources.texts.push(text.as_str().into());
    let home = root
        .parent()
        .and_then(|dir| {
            let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
            key.strip_prefix(dir).ok()
        })
        .map_or_else(
            || {
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            },
            |p| p.to_string_lossy().replace('\\', "/"),
        );
    sources.homes.resize(sources.paths.len(), None);
    *sources.homes.last_mut().expect("the design is a source") = Some(home.clone());
    Ok(Some(contract_syntax::DesignSource {
        path: path.display().to_string(),
        home,
        text,
        source_id: (sources.paths.len() - 1) as u32,
        bindable,
        package: None,
        root: None,
    }))
}

/// @ref LLP 1121 D7 — whether the app at `root` (its `app.contract`) has code
/// beside it that can name a design token outside its views: a TypeScript
/// data module (`app.ts`), a Rust data crate (`data/Cargo.toml`), or native
/// modules or hatches its `app.json` declares. The driver's half of
/// `contract_lower::names_tokens_outside_views`.
pub fn code_beside(root: &Path) -> bool {
    let dir = root.parent().unwrap_or(Path::new("."));
    if dir.join("app.ts").is_file() || dir.join("data/Cargo.toml").is_file() {
        return true;
    }
    read_design_manifest(dir).is_some_and(|manifest| code_beside_manifest(root, &manifest))
}

fn code_beside_manifest(root: &Path, manifest: &serde_json::Value) -> bool {
    let dir = root.parent().unwrap_or(Path::new("."));
    let declared = |key: &str| match &manifest[key] {
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(o) => !o.is_empty(),
        _ => false,
    };
    dir.join("app.ts").is_file()
        || dir.join("data/Cargo.toml").is_file()
        || declared("modules")
        || declared("hatches")
}

use home::{home, linked_home, named_home};
pub(crate) use uses::{apply as apply_uses, unreached, use_fixes};

/// One source a compilation reads (LLP 1091 D10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its canonical path, or its `exact:` name.
    pub path: PathBuf,
    /// Where it came from.
    pub origin: Origin,
}

/// A package a `use` reached: the name it was reached by, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    /// The name `use` wrote.
    pub name: String,
    /// Its version, as its `package.json` says.
    pub version: String,
    /// Its directory, canonical.
    pub root: PathBuf,
    /// Its `package.json`, canonical.
    pub manifest: PathBuf,
}

/// Every source a compilation of one root reads, in load order, and why it
/// stopped, if it did: a watcher needs the files read before a failure too.
#[derive(Debug, Clone)]
pub struct SourceGraph {
    /// The sources, the root first.
    pub sources: Vec<Source>,
    /// Every package reached, by each name it was reached by.
    pub packages: Vec<Package>,
    /// Every `package.json` resolution read, including one whose `exports`
    /// then refused: what a fix would edit; and an icon's SVG the build
    /// looked for and did not find (LLP 1121 D10).
    pub consulted: Vec<PathBuf>,
    /// The loader's refusals; empty when every source loaded and scoped.
    pub errors: Vec<CompileError>,
    /// Each named package whose `assets/` an icon's SVG is read from (LLP
    /// 1121 stage 13), the SVG there or not (one vendored in the app
    /// included): what a watcher watches and digests for it.
    pub owners: Vec<Package>,
}

/// [`graph`]'s Contract half: every source loaded and scoped, which reads no design file (the design server's walk keeps
/// it across a design-only edit and re-runs [`GraphBase::tail`] alone: the third hands-on pass's latency).
pub(crate) fn graph_base_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    app_root: &Path,
) -> GraphBase {
    let root_key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut loader = Loader::new(cx, app_root, path, root_key.clone(), src, &root_key);
    let loaded = loader
        .load_source(&root_key, src, 0)
        .and_then(|()| loader.load_implicit_packages())
        .and_then(|()| loader.load_static_data());
    // The components' params (LLP 1121 D15), named as the build names them
    // (an icon param naming another): an icon param's SVG is read too.
    for unit in &mut loader.units {
        let _ = contract_lower::params::rewrite(&mut unit.file);
    }
    // The Contract components' params (D15), before scoping: the tail adds its package designs' (and so reads none here).
    let contract_params: Vec<_> = loader
        .units
        .iter()
        .flat_map(|u| contract_lower::params::tokens(&u.file))
        .collect();
    // And their identities before scoping, as the compile load reads them for its motion tokens.
    let loaded_identities: Vec<String> = loader
        .units
        .iter()
        .flat_map(|u| contract_lower::params::identities(&u.file))
        .collect();
    let mut images = Vec::new();
    let errors = match loaded {
        Err(all) => all,
        Ok(()) if loader.refused.errors.is_empty() => loader
            .scope()
            .map(|(file, _)| {
                images = contract_lower::image_svg_paths(&file);
            })
            .err()
            .unwrap_or_default(),
        Ok(()) => Vec::new(),
    };
    let errors = std::mem::take(&mut loader.refused.errors)
        .into_iter()
        .chain(errors.into_iter().map(|e| loader.sources.resolve(e)))
        .collect();
    let base: Vec<Source> = loader
        .sources
        .paths
        .iter()
        .zip(&loader.sources.origins)
        .map(|(path, origin)| Source {
            path: path.clone(),
            origin: origin.clone(),
        })
        .collect();
    // The components' identities, read after scoping as the icons' fold always read them (a lone unit scoped is gone).
    let identities: Vec<String> = loader
        .units
        .iter()
        .flat_map(|u| contract_lower::params::identities(&u.file))
        .collect();
    GraphBase {
        root_key,
        sources: loader.sources,
        base,
        images: images.into_iter().map(|path| app_root.join(path)).collect(),
        params: contract_params,
        loaded_identities,
        identities,
        errors,
        app_root: app_root.to_path_buf(),
    }
}

/// One loaded file and, for each of its `use` lines, the file it names.
struct Unit {
    file: File,
    summary: Option<Arc<contract_syntax::scope::FileRefSummary>>,
    targets: Vec<usize>,
    /// What its components' `members` lines loaded (LLP 1091.002).
    parts: Vec<members::Part>,
}

struct Loader<'a, 'b> {
    cx: &'a mut CompileCx<'b>,
    file_load: crate::cache::FileLoad,
    app_root: &'a Path,
    /// The root file as it was named: one linked into the app's tree is
    /// named where the link sits ([`linked_home`]).
    root_given: PathBuf,
    sources: Sources,
    // Each file is loaded once, whichever paths reach it; a unit's index is
    // its source id. Only the active stack decides cycles.
    active: Vec<PathBuf>,
    units: Vec<Unit>,
    cache: HashMap<PathBuf, usize>,
    /// What `scope` found each file lacks, when it refused for that.
    fixes: Vec<uses::UseFix>,
    /// Every `use` edge §21's fixes would add, `(from, to)`: a cycle may be
    /// two new edges, neither on disk yet.
    proposed: Vec<(usize, usize)>,
    /// Each unit's declarations as written, before renaming, for §21's
    /// fixes to judge what a `use` would bring.
    declared: Vec<Vec<(Kind, String)>>,
    /// The app's duration and easing tokens (LLP 1121 D3), written into the
    /// motion rows before scoping.
    motion: Vec<(String, String)>,
    /// The app's tokens as a `var()` names them (LLP 1153 D6), once its
    /// design is read: each file's style rows are written with them before
    /// scoping.
    vars: Option<contract_lower::var_tokens::Tokens>,
    /// The syntax refusals of the files read so far, resolved.
    refused: Refused,
    /// Whether a file's `use` or `members` line that refuses is passed over,
    /// to read every file the others name ([`read_all`]).
    keep_going: bool,
    edge_errors: Vec<CompileError>,
    declaration_diagnostics: Vec<crate::PreflightDiagnostic>,
    declaration_files: crate::declaration::DeclarationFiles,
    package_metadata:
        std::collections::BTreeMap<usize, Option<crate::preflight::PackageRequirements>>,
    imports: Option<uses::ImportScopes>,
    package_paths: HashMap<usize, (usize, crate::module_targets::PackageStep)>,
}
impl<'a, 'b> Loader<'a, 'b> {
    /// A loader of the root `src`, the file `first` names, canonically `root_key`.
    fn new(
        cx: &'a mut CompileCx<'b>,
        app_root: &'a Path,
        path: &Path,
        first: PathBuf,
        src: &str,
        root_key: &Path,
    ) -> Self {
        let file_load = cx
            .cache
            .as_deref()
            .map_or_else(Default::default, |cache| cache.file_load());
        Loader {
            cx,
            file_load,
            app_root,
            root_given: path.to_path_buf(),
            sources: Sources {
                allow_web_options: false,
                watch_entry: false,
                paths: vec![first],
                origins: vec![Origin::App],
                digests: vec![digest(src)],
                homes: Vec::new(),
                texts: vec![src.into()],
                manifest: None,
                manifest_bytes: Vec::new(),
                package_admission: Vec::new(),
                linked_locals: Default::default(),
                absent_package_designs: HashSet::new(),
                endorsed: HashMap::new(),
                admission_importer: PathBuf::new(),
                admission_root: PathBuf::new(),
                admitted_watch: None,
                entry_names: HashMap::new(),
                views: Default::default(),
                #[cfg(test)]
                declaration_opens: 0,
                app_design_source: None,
                imports: Vec::new(),
                packages: Vec::new(),
                consulted: Vec::new(),
                motion: Vec::new(),
                var_fallbacks: Vec::new(),
            },
            active: vec![root_key.to_path_buf()],
            units: Vec::new(),
            cache: HashMap::new(),
            fixes: Vec::new(),
            proposed: Vec::new(),
            declared: Vec::new(),
            motion: Vec::new(),
            vars: None,
            refused: Refused::default(),
            keep_going: false,
            edge_errors: Vec::new(),
            declaration_diagnostics: Vec::new(),
            declaration_files: Default::default(),
            package_metadata: Default::default(),
            imports: None,
            package_paths: HashMap::new(),
        }
    }

    /// `link`'s result for one line: refused, unless the loader keeps going,
    /// when the active stack is put back as it was before the line, and a
    /// source read with no unit gets an empty one, so a unit's index stays
    /// its source id.
    fn kept(
        &mut self,
        depth: usize,
        linked: Result<(), Vec<CompileError>>,
    ) -> Result<(), Vec<CompileError>> {
        if self.keep_going {
            let Err(errors) = linked else { return Ok(()) };
            self.edge_errors.extend(errors);
            self.active.truncate(depth);
            while self.units.len() < self.sources.paths.len() {
                self.units.push(Unit {
                    file: File::default(),
                    summary: None,
                    targets: Vec::new(),
                    parts: Vec::new(),
                });
            }
            return Ok(());
        }
        linked
    }
}
impl Loader<'_, '_> {
    /// Parse `src` as unit `source_id`, then every file its uses name, depth
    /// first: the order today's merge put declarations in.
    fn load_source(
        &mut self,
        path: &Path,
        src: &str,
        source_id: u32,
    ) -> Result<(), Vec<CompileError>> {
        // Every syntax refusal in this file, not only its first; what parsed
        // is still loaded and checked, unless the file's declarations
        // cannot be told apart.
        let cached_parse = self
            .cx
            .try_parse_cached(&mut self.file_load, path, src, source_id);
        let (mut file, cached_summary) = match cached_parse {
            Some(Ok((file, summary))) => (file, Some(summary)),
            Some(Err(partial)) => {
                let sources = &self.sources;
                let errors = partial.errors.into_iter();
                (self.refused.errors).extend(errors.map(|e| sources.resolve(e.into())));
                let hidden = partial.hidden.into_iter();
                self.refused.hidden.extend(hidden.map(|h| (source_id, h)));
                match partial.file {
                    Some(file) => (*file, None),
                    None => {
                        self.refused.whole = true;
                        return Err(Vec::new());
                    }
                }
            }
            None => match contract_syntax::parse_source_partial_raw(src, source_id) {
                Ok(file) => (file, None),
                Err(partial) => {
                    let sources = &self.sources;
                    let errors = partial.errors.into_iter();
                    (self.refused.errors).extend(errors.map(|e| sources.resolve(e.into())));
                    let hidden = partial.hidden.into_iter();
                    self.refused.hidden.extend(hidden.map(|h| (source_id, h)));
                    match partial.file {
                        Some(file) => (*file, None),
                        None => {
                            self.refused.whole = true;
                            return Err(Vec::new());
                        }
                    }
                }
            },
        };
        // Each component's identity, its file relative to its root and its
        // name (LLP 1121 D15): what its params are named by.
        let origin = &self.sources.origins[source_id as usize];
        let found = named_home(
            path,
            origin,
            self.app_root,
            self.declaration_files.boundary.is_some(),
        );
        let linked = || match source_id {
            0 => linked_home(&self.root_given, origin, self.app_root).map(|h| (h, None)),
            _ => None,
        };
        let Some((home, owner)) = found.or_else(linked) else {
            // `link` refuses it at the `use` first; this is the backstop.
            let span = Span::at(0, 0, 0, source_id);
            let name = match origin {
                Origin::Package { name, .. } => name.as_str(),
                _ => "",
            };
            return Err(vec![name_error(UNNAMED, unnamed(name), span)]);
        };
        // A package's components know their package, whose `assets/` a literal icon default
        // reads (stage 13): the named package their identity names, vendored ones included.
        let (package, root) = match owner {
            Some((name, dir)) => (Some(name), Some(dir.display().to_string())),
            None => (None, None),
        };
        for c in &mut file.components {
            c.params.identity = Some(format!("{home}#{}", c.name));
            c.params.package = package.clone();
            c.params.root = root.clone();
        }
        let homes = &mut self.sources.homes;
        if homes.len() <= source_id as usize {
            homes.resize(source_id as usize + 1, None);
        }
        homes[source_id as usize] = Some(home);
        let routes = contract_analyze::check_routes_root(&file, self.active.len() == 1);
        if let Err(error) = routes {
            if !self.keep_going {
                return Err(vec![error.into()]);
            }
            self.edge_errors.push(error.into());
        }
        self.units.push(Unit {
            file,
            summary: cached_summary,
            targets: Vec::new(),
            parts: Vec::new(),
        });
        self.link(path, source_id as usize)
    }

    /// Load each file unit `index`'s `use` lines name, depth first.
    fn link(&mut self, path: &Path, index: usize) -> Result<(), Vec<CompileError>> {
        let uses = std::mem::take(&mut self.units[index].file.uses);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let from = self.sources.origins[index].clone();
        for u in uses {
            let depth = self.active.len();
            let linked = self.link_use(&u, &dir, &from, index);
            if linked.is_ok() {
                self.units[index].file.uses.push(u);
            }
            self.kept(depth, linked)?;
        }
        self.link_members(path, index)
    }

    /// Load the file unit `index`'s `use` line `u` names.
    fn link_use(
        &mut self,
        u: &UseDecl,
        dir: &Path,
        from: &Origin,
        index: usize,
    ) -> Result<(), Vec<CompileError>> {
        let (root, consulted, mut unreadable) = (self.app_root, &mut self.sources.consulted, None);
        let bounded = self.declaration_files.boundary.is_some();
        let resolved = resolve_reading_in(
            ResolveInputs {
                policy: self.cx.policy.as_mut(),
                contract_overlays: Some(&self.cx.contract_overlays),
            },
            &u.path,
            dir,
            from,
            root,
            consulted,
            bounded,
            &mut unreadable,
        )
        .map_err(|(id, message)| {
            let error = use_error(id, format!("{}: {message}", described(u)), u);
            let target = unreadable
                .and_then(|target| match target {
                    Unreadable::Path(path) => home(&path, from, root),
                    Unreadable::Export(name) => Some(name),
                })
                .filter(|name| crate::map::public_path(name));
            vec![unreadable_target(error, target)]
        })?;
        if let Origin::Package { name, .. } = &resolved.origin {
            if named_home(
                &resolved.key,
                &resolved.origin,
                self.app_root,
                self.declaration_files.boundary.is_some(),
            )
            .is_none()
            {
                let message = format!("{}: {}", described(u), unnamed(name));
                return Err(vec![use_error(UNNAMED, message, u)]);
            }
        }
        if let Origin::Package {
            name,
            version,
            root,
            manifest,
        } = &resolved.origin
        {
            let package = Package {
                name: name.clone(),
                version: version.clone(),
                root: root.clone(),
                manifest: manifest.clone(),
            };
            if !self.sources.packages.contains(&package) {
                self.sources.packages.push(package);
            }
        }
        if self.active.contains(&resolved.key) {
            let to = self.sources.paths.iter().position(|p| *p == resolved.key);
            if let Some(to) = to.filter(|&to| self.declaration_shapes(index, to, u)) {
                self.units[index].targets.push(to);
                return Ok(());
            }
        }
        let step = crate::module_targets::PackageStep::source(&u.path);
        let used = self.load_resolved(resolved, step, &described(u), u.span)?;
        if !self.declaration_shapes(index, used, u) {
            for m in &mut self.units[used].file.modules {
                m.view_only = false;
            }
        }
        self.units[index].targets.push(used);
        Ok(())
    }

    /// @ref LLP 1153 D6 — `file`'s style rows with each `var()` that names a
    /// token written as the name, before a motion token is written in or a
    /// keyframes name is scoped; a row naming none is refused beside the
    /// syntax's refusals, and dropped.
    fn vars(&mut self, file: &mut File) {
        let Some(tokens) = &self.vars else { return };
        let found = contract_lower::var_tokens::rewrite(file, tokens);
        let sources = &self.sources;
        let refused = found.refused.into_iter();
        (self.refused.errors).extend(refused.map(|e| sources.resolve(e.into())));
        self.sources.var_fallbacks.extend(found.fallbacks);
    }

    /// Give every declaration its program-unique name (D4), rewrite each
    /// file through its own scope (D1, D5), and merge the files into the one
    /// `File` every later pass reads. Keep the scopes for module event attributes.
    fn scope(&mut self) -> Result<(File, Vec<Scope>), Vec<CompileError>> {
        if self.imports.is_none() {
            self.prepare_members()?;
        }
        if self.units.len() == 1 {
            let mut file = self.units.pop().unwrap().file;
            self.vars(&mut file);
            self.sources.motion =
                contract_lower::motion::substitute(&mut file, &self.motion, self.vars.as_ref());
            contract_syntax::resolve_clock_timelines(&mut file).map_err(|e| vec![e.into()])?;
            file.uses.clear();
            return Ok((file, vec![Scope::default()]));
        }
        let (unique, mut scopes) = match self.imports.take() {
            Some(imports) if imports.0.len() == self.units.len() => imports,
            _ => self.import_scopes()?,
        };
        let elsewhere = Arc::new(self.declared_elsewhere(&unique));
        self.declared = self
            .units
            .iter()
            .map(|unit| {
                declarations(&unit.file)
                    .map(|(k, n)| (k, n.to_owned()))
                    .collect()
            })
            .collect();
        // Every file's references to names it does not see, refused together.
        let mut missing = Vec::new();
        let mut refused: Vec<CompileError> = Vec::new();
        let mut foreign_shapes: HashMap<String, Vec<(usize, String)>> = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            let path = &self.sources.paths[index];
            let shown = path
                .strip_prefix(self.app_root)
                .unwrap_or(path)
                .display()
                .to_string();
            for s in &unit.file.shapes {
                let generated = unique[index]
                    .get(&(Kind::Call, s.name.clone()))
                    .cloned()
                    .unwrap_or_else(|| s.name.clone());
                for name in [s.name.clone(), generated] {
                    let owners = foreign_shapes.entry(name).or_default();
                    owners.push((index, shown.clone()));
                }
            }
        }
        let foreign_shapes = Arc::new(foreign_shapes);
        let unique_of = &unique;
        let shapes: Arc<HashSet<String>> = Arc::new(
            self.units
                .iter()
                .enumerate()
                .flat_map(|(u, unit)| {
                    unit.file
                        .shapes
                        .iter()
                        .map(|s| &s.name)
                        .chain(unit.file.enums.iter().map(|e| &e.name))
                        .chain(
                            unit.file
                                .names
                                .vnext()
                                .into_iter()
                                .flat_map(|v| v.enum_vocabs.keys()),
                        )
                        .filter_map(move |name| unique_of[u].get(&(Kind::Call, name.clone())))
                })
                .cloned()
                .collect(),
        );
        let modules: Arc<HashSet<String>> = Arc::new(
            self.units
                .iter()
                .enumerate()
                .flat_map(|(u, unit)| {
                    unit.file
                        .modules
                        .iter()
                        .filter_map(move |m| unique_of[u].get(&(Kind::Call, m.name.clone())))
                })
                .cloned()
                .collect(),
        );
        let data_bindings: Arc<HashSet<String>> = Arc::new(
            self.units
                .iter()
                .enumerate()
                .flat_map(|(u, unit)| {
                    unit.file.data_decls().iter().flat_map(move |d| {
                        let declared = d.name.clone();
                        let unique = unique_of[u].get(&(Kind::Call, d.name.clone())).cloned();
                        std::iter::once(declared).chain(unique)
                    })
                })
                .collect(),
        );
        let builtin_types = Arc::new(builtin_types());
        // @ref LLP 1121 D3 — the design's duration and easing tokens are
        // written into each motion row before scoping reads an animation's
        // keyframes name (the root's design, the app's).
        let motion = std::mem::take(&mut self.motion);
        let mut units = std::mem::take(&mut self.units);
        for unit in units.iter_mut() {
            self.vars(&mut unit.file);
            let sites =
                contract_lower::motion::substitute(&mut unit.file, &motion, self.vars.as_ref());
            self.sources.motion.extend(sites);
        }
        self.units = units;
        for (index, unit) in self.units.iter_mut().enumerate() {
            let scope = &mut scopes[index];
            scope.unit = index;
            scope.elsewhere = Arc::clone(&elsewhere);
            scope.foreign_shapes = Arc::clone(&foreign_shapes);
            scope.shapes = Arc::clone(&shapes);
            scope.modules = Arc::clone(&modules);
            scope.data_bindings = Arc::clone(&data_bindings);
            scope.builtin_types = Arc::clone(&builtin_types);
            let mut aliases: Vec<_> = scope
                .names
                .iter()
                .filter(|((kind, _), _)| *kind == Kind::Decoration)
                .map(|((_, alias), target)| (alias.clone(), target.clone()))
                .collect();
            aliases.sort();
            unit.file.decoration_scopes.insert(index as u32, aliases);
            let mut atoms: Vec<_> = scope
                .names
                .iter()
                .filter(|((kind, _), _)| *kind == Kind::Atom)
                .map(|((_, alias), target)| (alias.clone(), target.clone()))
                .collect();
            atoms.sort();
            unit.file.atom_scopes.insert(index as u32, atoms);
            rescope(&mut unit.file, scope).map_err(|e| vec![e.into()])?;
            // Refusals that are no `use` line's to fix, reported with the rest.
            refused.extend(scope.refused.take().into_iter().map(CompileError::from));
            let misses = scope.missing.take();
            if !misses.is_empty() {
                let found: Vec<_> = misses
                    .into_iter()
                    .map(|m| {
                        let e = scope
                            .elsewhere(m.kind, &m.name)
                            .expect("a missing name is another file's")
                            .clone();
                        (m, e)
                    })
                    .collect();
                missing.push((index, found));
                continue;
            }
            let timelines = scope
                .names
                .iter()
                .filter(|((kind, _), _)| *kind == Kind::Timeline)
                .map(|((_, local), to)| (local.clone(), to.clone()))
                .collect();
            contract_syntax::resolve_clock_timelines_in(&mut unit.file, &timelines)
                .map_err(|e| vec![e.into()])?;
        }
        if !missing.is_empty() || !refused.is_empty() {
            // Only the edges a fix would write: one declarer, no clash, a
            // specifier that reaches it.
            self.proposed = missing
                .iter()
                .flat_map(|(index, found)| {
                    found
                        .iter()
                        .filter(|(m, e)| {
                            e.declared == m.name
                                && e.declaring.iter().filter(|&&u| u != *index).count() == 1
                                && self.clash(*index, e.unit, &m.name).is_none()
                                && self.specifier(*index, e.unit).is_some()
                        })
                        .map(move |(_, e)| (*index, e.unit))
                })
                .collect();
            self.fixes = missing
                .into_iter()
                .map(|(index, found)| self.use_fix(index, found))
                .collect();
            return Err(self
                .fixes
                .iter()
                .map(|f| f.error.clone())
                .chain(refused)
                .collect());
        }
        if let Some(s) = (self.units.iter().skip(1)).find_map(|u| u.file.sources.first()) {
            let why = format!("`source {}` is declared outside the app's root file: a declared source is `app.contract`'s, as its resources are (LLP 1162.001 D1)", s.name);
            return Err(vec![name_error("contract-source-root", why, s.span)]);
        }
        let mut shared = HashSet::new();
        for (unit, origin) in self.units.iter_mut().zip(&self.sources.origins) {
            if matches!(origin, Origin::Pinned(id) if id.starts_with("local/")) {
                unit.file.shapes.retain(|s| shared.insert(s.name.clone()));
            }
        }
        self.splice_members();
        Ok((self.merge(), scopes))
    }

    /// Each unit's own declarations, by namespace and name, to their
    /// program-unique names: the declared name when no earlier file (the root
    /// first, then depth-first `use` order) has it in that namespace, else
    /// `{name}__{file stem}`, numbered until unique. One file's two
    /// declarations of a name keep it, so the passes that refuse that refuse it.
    fn unique_names(&self) -> Vec<HashMap<(Kind, String), String>> {
        // Note: `self.vars()` may rewrite `var(...)` in place before `unique_names()`, so
        // use the cached raw summary when no var/motion rewrites occurred, otherwise compute
        // directly from `&unit.file` (single read-only pass, zero File clones).
        let use_cached = self.vars.is_none() && self.motion.is_empty();
        let summaries: Vec<std::borrow::Cow<'_, contract_syntax::scope::FileRefSummary>> = self
            .units
            .iter()
            .map(|unit| {
                if use_cached {
                    if let Some(s) = &unit.summary {
                        return std::borrow::Cow::Borrowed(s.as_ref());
                    }
                }
                std::borrow::Cow::Owned(contract_syntax::scope::summary(&unit.file))
            })
            .collect();
        let owned_summaries: Vec<contract_syntax::scope::FileRefSummary> =
            summaries.iter().map(|s| s.as_ref().clone()).collect();
        let mut taken: HashSet<(Kind, String)> = self
            .data_sources_from(&owned_summaries)
            .into_iter()
            .map(|name| (Kind::Call, name))
            .collect();
        // Each file's local bindings: another file's `fn` or shape of one of
        // these names is renamed, or the binding's calls would reach it. A
        // members block's are its listing file's (LLP 1091.002 D4).
        let listed = self.listed_by();
        let (bound, in_blocks) = self.bindings_by_file_from(&owned_summaries);
        // Collision checks need only the files that bind this spelling.
        let by_name = |files: &[&HashSet<String>]| {
            let mut by: HashMap<String, Vec<usize>> = HashMap::new();
            for (file, names) in files.iter().enumerate() {
                for name in *names {
                    by.entry(name.clone()).or_default().push(file);
                }
            }
            by
        };
        let (bound_by, in_blocks_by) = (by_name(&bound), by_name(&in_blocks));
        let called: Vec<&HashSet<String>> = owned_summaries.iter().map(|s| &s.called).collect();
        self.units
            .iter()
            .enumerate()
            .map(|(index, unit)| {
                let stem: String = self.sources.paths[index]
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("file")
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                    .collect();
                let mut own = HashMap::new();
                for (kind, name) in declarations(&unit.file) {
                    let key = (kind, name.to_owned());
                    if own.contains_key(&key) {
                        continue;
                    }
                    let mut unique = name.to_owned();
                    let mut n = 1;
                    // A used file's shape named like a roster function is
                    // renamed, or every file's call of the roster function
                    // would construct it.
                    // A name the compiler answers (`length`, `path`, …) that
                    // another file calls without declaring or naming it: this
                    // file's declaration would capture that call.
                    let captures = |name: &str| {
                        compiler_call(name)
                            && self.units.iter().enumerate().any(|(other, unit)| {
                                other != index
                                    && called[other].contains(name)
                                    // Named by a use of a callable: a shape or `fn`
                                    // the used file declares (a style of the name
                                    // is not one).
                                    && !unit.file.uses.iter().zip(&unit.targets).any(|(u, &t)| {
                                        u.names.iter().any(|n| {
                                            n.local() == name
                                                && declarations(&self.units[t].file).any(
                                                    |(kind, d)| kind == Kind::Call && d == n.name,
                                                )
                                        })
                                    })
                                    && !unit.file.fns.iter().any(|f| f.name == name)
                                    && !unit.file.shapes.iter().any(|s| s.name == name)
                            })
                    };
                    // A shape named `action` would be what every other file's bare
                    // `action` type reads (the checker prefers a shape).
                    let roster = |name: &str| {
                        kind == Kind::Call
                            // An intrinsic's spelling: a `fn` of it is never
                            // what a call of the name reads, so one imported
                            // under another name must not take it back.
                            && (name == "action"
                                || STATUS_CALLS.contains(&name)
                                // A shape spelled `path`: its constructor is
                                // the router's `path()` under any alias.
                                || (name == "path"
                                    && unit.file.shapes.iter().any(|s| s.name == name))
                                || (index > 0 && exact_plan::Stdlib::from_name(name).is_some())
                                || captures(name)
                                || bound_by
                                    .get(name)
                                    .is_some_and(|files| files.iter().any(|&other| other != index))
                                || in_blocks_by.get(name).is_some_and(|files| {
                                    files.iter().any(|&other| listed[other] != Some(index))
                                }))
                    };
                    // A generated name is no binding's in any file either, or
                    // the binding's calls (in its own file too) would reach it.
                    let bound_anywhere = |unique: &str| {
                        unique != name
                            && (bound_by.contains_key(unique) || in_blocks_by.contains_key(unique))
                    };
                    while taken.contains(&(kind, unique.clone()))
                        || roster(&unique)
                        || bound_anywhere(&unique)
                    {
                        n += 1;
                        unique = if n == 2 {
                            format!("{name}__{stem}")
                        } else {
                            format!("{name}__{stem}_{}", n - 1)
                        };
                    }
                    taken.insert((kind, unique.clone()));
                    own.insert(key, unique);
                }
                own
            })
            .collect()
    }

    /// Every declared name, by namespace, to the first unit that declares it
    /// and that unit's path, for refusing a name a file does not see — the
    /// generated ones too, so `Helper__ui` is no way around a `use`.
    fn declared_elsewhere(
        &self,
        unique: &[HashMap<(Kind, String), String>],
    ) -> HashMap<(Kind, String), Elsewhere> {
        let mut declaring: HashMap<(Kind, &str), Vec<usize>> = HashMap::new();
        for (index, own) in unique.iter().enumerate() {
            for (kind, declared) in own.keys() {
                declaring.entry((*kind, declared)).or_default().push(index);
            }
        }
        let mut out = HashMap::new();
        for (index, unit) in self.units.iter().enumerate() {
            let file = self.shown(index);
            let at = |kind: Kind, declared: &str| Elsewhere {
                file: file.clone(),
                unit: index,
                declared: declared.to_owned(),
                declaring: declaring
                    .get(&(kind, declared))
                    .cloned()
                    .unwrap_or_default(),
            };
            for (kind, name) in declarations(&unit.file) {
                out.entry((kind, name.to_owned()))
                    .or_insert_with(|| at(kind, name));
            }
            for ((kind, declared), generated) in &unique[index] {
                out.entry((*kind, generated.clone()))
                    .or_insert_with(|| at(*kind, declared));
            }
        }
        out
    }

    fn merge(&mut self) -> File {
        let first = self.primary_component_unit().unwrap_or(self.units.len());
        let mut files: Vec<File> = self.units.drain(..).map(|unit| unit.file).collect();
        let mut names = NameSpans::default();
        for file in &mut files {
            names
                .extend(std::mem::take(&mut file.names))
                .expect("loader assigns distinct source IDs");
        }
        let faces = |font: &contract_syntax::FontDecl| {
            let mut faces: Vec<_> = font
                .faces
                .iter()
                .map(|f| (f.weight, f.italic, f.source.clone()))
                .collect();
            faces.sort();
            faces
        };
        // Fonts stay app-global, as `@font-face` is (D6): one family declared
        // alike in two files is one; declared differently, lowering refuses it.
        let mut fonts: Vec<contract_syntax::FontDecl> = Vec::new();
        for font in files
            .iter_mut()
            .flat_map(|file| std::mem::take(&mut file.fonts))
        {
            let alike = |prior: &contract_syntax::FontDecl| {
                prior.name == font.name && faces(prior) == faces(&font)
            };
            if !fonts.iter().any(alike) {
                fonts.push(font);
            }
        }
        // A module's `sound` lines join its user's (LLP 1096 D1), one per path.
        let mut sounds: Vec<contract_syntax::SoundDecl> = Vec::new();
        for sound in files
            .iter_mut()
            .flat_map(|file| std::mem::take(&mut file.sounds))
        {
            if !sounds.iter().any(|prior| prior.source == sound.source) {
                sounds.push(sound);
            }
        }
        macro_rules! all {
            ($field:ident) => {
                files
                    .iter_mut()
                    .flat_map(|file| std::mem::take(&mut file.$field))
                    .collect()
            };
        }
        File {
            names,
            routes: files[0].routes.take(),
            tests: std::mem::take(&mut files[0].tests),
            properties: std::mem::take(&mut files[0].properties),
            launch: std::mem::take(&mut files[0].launch),
            uses: Vec::new(),
            fonts,
            sounds,
            shapes: all!(shapes),
            enums: all!(enums),
            styles: all!(styles),
            decorations: all!(decorations),
            decoration_scopes: files
                .iter_mut()
                .flat_map(|file| std::mem::take(&mut file.decoration_scopes))
                .collect(),
            atoms: all!(atoms),
            atom_scopes: files
                .iter_mut()
                .flat_map(|file| std::mem::take(&mut file.atom_scopes))
                .collect(),
            keyframes: all!(keyframes),
            timelines: all!(timelines),
            // CSS `@color-profile`s are global by name too (LLP 1100 D3).
            color_profiles: all!(color_profiles),
            // The app's theme is its root file's (LLP 1095 D4).
            theme: files[0].theme.take(),
            // The design is the app's, read beside its root (`design`).
            design: None,
            package_designs: Vec::new(),
            library: Vec::new(),
            library_packages: Vec::new(),
            fns: all!(fns),
            // A declared source is the root file's (LLP 1162.001 D1).
            sources: std::mem::take(&mut files[0].sources),
            modules: all!(modules),
            view_events: all!(view_events),
            components: load::take_components(&mut files[first..]),
            // Each block is spliced into its component (LLP 1091.002 D4).
            members: None,
            deferred: Vec::new(),
        }
    }
}
