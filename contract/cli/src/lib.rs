//! The compiler as one call.
//!
//! @ref LLP 1004 D2 (the driver) / D4 (constant resources are compiled data)
//! / D6 (the corpus)
//!
//! `compile` runs the four passes and returns a validated plan whose bytes
//! are a pure function of the source. `bake` then boots the runner once
//! against the app's data source and writes every resource's boot value into
//! the plan, so the first frame on a device needs no host and no seam. The
//! compiler is, for one frame, a host.
#![forbid(unsafe_code)]
#![deny(missing_docs)]
mod cache;
pub use cache::CacheStats;
mod cx;
mod session;
pub use session::CompileSession;
mod build_advice;
mod collection;
pub use build_advice::{
    compile_path_advised, compile_path_for_build, resource_clock_warnings, surface_findings,
    Advised,
};
pub use collection::{
    compile_path_collection_mapped, compile_path_ported, compile_path_ported_for_target,
    CompiledCollection, PortCompiled,
};
mod activities;
/// Build-time agent capability manifest and platform projections (LLP 1213.001).
pub mod agent_manifest;
mod assert_scenarios;
/// Multi-file check and machine-applicable `exact_diag::Fix` edit harvesting (`LLP 1223.003` D2).
pub mod edits;
pub mod workspace_policy;
pub use edits::{
    check_and_fix_path, check_path, check_path_source, check_path_source_with_policy,
    CheckDiagnostic, CheckReport, DiagnosticFix, FileReplacement, FixApplicability,
    TextReplacement,
};
pub use workspace_policy::WorkspacePolicy;
mod excerpt;
mod formatting;
pub use formatting::format_source_at;
#[doc(hidden)]
pub mod testing;
pub use excerpt::{cap_diagnostics, excerpt};
mod declaration;
/// A faced tool's signature and digest (LLP 1133.023 D8).
pub mod faces;
pub mod functions;
pub mod gallery;
mod grants;
pub use grants::kept_names as kept_secret_names;
/// The Lean backend: a program as a term of `semantics/` (LLP-free; see
/// `semantics/README.md`).
pub mod lean;
mod lowered;
use lowered::{
    compile_file_inline, compile_file_once, compile_loaded, compile_path_warned,
    compile_path_warned_inline,
};
mod manifest;
mod migrate_styles;
pub use migrate_styles::migrate_source;
mod preflight;
pub use preflight::{preflight, PreflightDiagnostic};
/// Multi-file preview listing and hostless layout + a11y verification (`LLP 1223.003` D3).
pub mod previews;
pub use previews::{previews_path_json, verify_previews_path_json};
mod fact_enums;
mod map;
mod midi;
mod module_events;
mod module_rust;
mod modules;
pub mod native;
mod orientationlock;
mod package_views;
pub mod picker;
mod resolve;
pub mod resolved_use;
mod retained;
pub mod root;
mod route_pages;
mod shape_schema;
pub use retained::{check_path_reusing, retention_build, Check, Kept, Retained, Stop};
mod properties;
mod publication;
pub use publication::{publish_plan, publish_plan_output};
mod reach;
mod rust;
mod sources;
mod strings;
mod surface;
pub use surface::SURFACE_ARGUMENTS_FILE;
mod symbols;
mod termination;
pub use contract_analyze::SuggestionCheck;
pub use properties::{
    check_properties_path, check_suggestions_path, load_program, load_program_for_verification,
    properties, standalone_root, tests,
};
use termination::compile_file_warned;
pub use termination::{
    check_app_termination, check_app_termination_omitting_bindings,
    check_app_termination_without_entry_maps, check_termination, AppTermination, EntryTermination,
    Termination,
};
pub use watch::compile_watch;
mod tests_json;
pub use tests_json::{authored_json, tests_json};
pub mod forma_levels;
pub mod forma_params;
/// `uses` (LLP 1121 stage 4, commit 6): where the app reads a token.
pub mod forma_uses;
pub mod snapshot;
pub mod terminal;
mod typescript;
mod vnext;
pub mod watch;
pub use contract_lower::vocab::collection_edge_refusal;
use contract_lower::CaptureSites;
pub use contract_lower::ComponentTier;
pub use contract_types::strings::Strings;
/// The data seam, re-exported for an app's build script: the bake asks the
/// crate its grants for the compatibility id (`Caltrain.grants()`).
pub use exact_data_seam::DataSource;
pub use manifest::{
    reserved_literals_refusal, web_auth, Activity, AuthManifest, CapturedManifest, Configuration,
    EventStream, Manifest, Parameter, WebAuth, Widget, WEB_FIX, WEB_PATHS,
};
pub use map::{
    compile_path_mapped_inline, compile_path_mapped_with_omissions,
    compile_path_mapped_with_omissions_and_warnings, contract_revision, contract_revision_label,
    paint_row, plan_digest, ComponentLocations, DevelopmentLocation, DevelopmentTable, SourceMap,
};
pub use module_rust::module_rust;
pub use resolve::Origin;
pub use rust::{
    compile_path_for_rust, rust, rust_json, rust_with_options, RustOptions, ValueCrate,
};
pub use sources::{code_beside, design_path, GraphBase, Package, Source, SourceGraph};
pub use symbols::{editor_symbols_json, symbols_json, PartialSymbols};
pub use typescript::{design_exports, typescript, typescript_exporting};
pub use vnext::{previews_json, why_json, why_path_json};
/// The app's strings tables (LLP 1060 D1), `None` for an app without a
/// `strings` directory, every refusal in one message: the bake reads grant
/// purposes from them (LLP 1069.008 D1).
pub fn strings_tables(app_root: &Path) -> Result<Option<std::sync::Arc<Strings>>, String> {
    strings::load(app_root, &app_root.join("app.contract")).map_err(|all| {
        all.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })
}
mod bake;
pub use bake::BakeRunError;
use contract_syntax::{File, Span};
use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, ResourcesId};
use std::path::{Path, PathBuf};
/// A refusal from `bake`: the build-time evaluator's, or the layout lint's (LLP 1017 P1d).
#[derive(Debug)]
pub enum BakeError {
    /// Build-time boot or settlement refused the plan.
    Runner(BakeRunError),
    /// The first frame, laid out at [`LINT_VIEWPORT`], shows a layout that
    /// cannot be what the author meant.
    Lint {
        /// Stable id: `bake-scroll-unbounded`, `bake-zero-size`, `bake-layout`,
        /// `bake-binding-trap`.
        id: &'static str,
        /// What and where — the node by its `testId` when it has one.
        message: String,
        /// The offending plan node, when a measured node caused the refusal.
        /// A development source map resolves it to the authored declaration.
        site: Option<exact_plan::NodesId>,
    },
}
impl std::fmt::Display for BakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // A source that reads storage at build receives the prelude's refusal on
            // native and web builds alike, so a native bake does not panic after a web
            // build passes.
            BakeError::Runner(BakeRunError::Data {
                resource,
                error: exact_data_seam::DataError::Unavailable(m),
            }) if m == "storage is unavailable during bake" => write!(
                f,
                "`{resource}` read storage while baking, where there is none ({m}): catch \
                 the refusal in the source (`e.code === 'bake'` in TypeScript) and answer a \
                 placeholder; every host asks the source again at launch"
            ),
            BakeError::Runner(e) => write!(f, "{e:?}"),
            BakeError::Lint { id, message, .. } => write!(f, "[{id}] {message}"),
        }
    }
}
impl std::error::Error for BakeError {}
impl From<BakeRunError> for BakeError {
    fn from(e: BakeRunError) -> Self {
        BakeError::Runner(e)
    }
}
/// The viewport the lint lays the first frame out at: a phone, in points.
pub const LINT_VIEWPORT: (f32, f32) = (390.0, 844.0);
/// A related authored location, with its own independently resolved file.
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedLocation {
    /// Original token range and compilation-local file identity.
    pub span: Span,
    /// Resolved source path, absent for standalone source text.
    pub file: Option<PathBuf>,
    /// Why this declaration or binding is relevant.
    pub note: String,
}
/// Any rejection from any pass, with its stable id and span.
#[derive(Debug, Clone, PartialEq)]
pub struct CompileError {
    /// Which pass.
    pub pass: &'static str,
    /// Stable id.
    pub id: String,
    /// What went wrong.
    pub message: String,
    /// Original token range, including its compilation-local source identity.
    pub span: Span,
    /// Resolved file path, absent for standalone source text or a failure outside a source file.
    pub file: Option<Box<Path>>,
    /// Other authored declarations or bindings involved in this rejection.
    pub related: Box<[RelatedLocation]>,
}
impl CompileError {
    /// A warning (LLP 1116 D6): lowering's non-fatal diagnostic, which fails
    /// no build and no test and is reported after the refusals.
    pub fn warning(e: contract_lower::LowerError) -> CompileError {
        CompileError {
            pass: "warning",
            ..CompileError::from(e)
        }
    }
    /// Whether this is a warning, not a refusal.
    pub fn is_warning(&self) -> bool {
        self.pass == "warning"
    }
    /// A machine-readable diagnostic (LLP 1035.005 D2). Columns are one-based
    /// UTF-8 byte offsets with an exclusive end; zero means no source range.
    /// Standalone source has a null file. Every related location owns its file;
    /// no location is guessed from message text. `severity` is `"error"` for
    /// a refusal and `"warning"` for a warning (LLP 1116 D6).
    pub fn to_json(&self) -> String {
        self.json_with_edits(None, &crate::edits::fixes_for_compile_error(self))
            .to_string()
    }

    pub(crate) fn json_with_edits(
        &self,
        hole: Option<&contract_types::HoleInfo>,
        fixes: &[crate::edits::DiagnosticFix],
    ) -> serde_json::Value {
        let mut obj = serde_json::json!({
            "id": self.id,
            "severity": if self.is_warning() { "warning" } else { "error" },
            "message": self.message,
            "file": self.file.as_ref().map(|file| file.to_string_lossy()),
            "line": self.span.line,
            "col": self.span.col,
            "end_col": self.span.end_col,
            "related": self.related.iter().map(|related| serde_json::json!({
                "file": related.file.as_ref().map(|file| file.to_string_lossy()),
                "line": related.span.line,
                "col": related.span.col,
                "end_col": related.span.end_col,
                "note": related.note,
            })).collect::<Vec<_>>(),
        });
        let from_message;
        let info = match hole {
            None if self.id == "type-hole" => {
                from_message = contract_types::HoleInfo::from_message(&self.message);
                from_message.as_ref()
            }
            other => other,
        };
        if let Some(info) = info {
            obj["hole"] = crate::edits::hole_info_json(info);
        }
        if !fixes.is_empty() {
            obj["fixes"] = serde_json::Value::Array(
                fixes
                    .iter()
                    .map(crate::edits::DiagnosticFix::to_json_value)
                    .collect(),
            );
        }
        obj
    }
}
/// Render all findings in their compiler order.
pub fn format_compile_errors(errors: &[CompileError]) -> String {
    errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}:", file.display())?;
        }
        let severity = if self.is_warning() { "warning " } else { "" };
        write!(f, "{} {severity}[{}] {}", self.span, self.id, self.message)?;
        for related in self.related.iter() {
            write!(f, "\n  ")?;
            if let Some(file) = &related.file {
                write!(f, "{}:", file.display())?;
            }
            write!(f, "{}: {}", related.span, related.note)?;
        }
        Ok(())
    }
}
impl std::error::Error for CompileError {}
macro_rules! from_pass {
    ($ty:path, $pass:expr) => {
        impl From<$ty> for CompileError {
            fn from(e: $ty) -> Self {
                CompileError {
                    pass: $pass,
                    id: e.id.to_string(),
                    message: e.message,
                    span: e.span,
                    file: None,
                    related: Box::new([]),
                }
            }
        }
    };
}
from_pass!(contract_syntax::SyntaxError, "syntax");
from_pass!(contract_types::TypeError, "types");
impl From<contract_analyze::AnalyzeError> for CompileError {
    fn from(error: contract_analyze::AnalyzeError) -> Self {
        Self {
            pass: "analyze",
            id: error.id.into(),
            message: error.message,
            span: error.span,
            file: None,
            related: error
                .related
                .into_iter()
                .map(|related| RelatedLocation {
                    span: related.span,
                    file: None,
                    note: related.note,
                })
                .collect(),
        }
    }
}
from_pass!(contract_lower::LowerError, "lower");
/// A source text's components' `param.` names as their tokens (LLP 1121
/// D15), as the loader writes them for a file; a text with no path is
/// `app.contract`, as an app's root is. A text with no path has no members
/// files either, so one that names any is refused.
pub(crate) fn params(file: &mut contract_syntax::File) -> Result<(), CompileError> {
    sources::standalone_members(file)?;
    for c in &mut file.components {
        c.params
            .identity
            .get_or_insert_with(|| format!("app.contract#{}", c.name));
    }
    let mut refused = contract_lower::params::rewrite(file);
    refused.extend(contract_lower::params::unused(file));
    match refused.into_iter().next() {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}
/// A source text's `var()`s as its tokens (LLP 1153 D6), as the loader
/// writes them for a file, from the one design a text has, its inline
/// `theme`: the first row refused, or the warning for a fallback dropped.
fn vars(file: &mut contract_syntax::File) -> Result<Vec<CompileError>, CompileError> {
    let tokens = contract_lower::var_tokens::Tokens::of(None, &[], file.theme.as_ref());
    let found = contract_lower::var_tokens::rewrite(file, &tokens);
    if let Some(e) = found.refused.into_iter().next() {
        return Err(e.into());
    }
    let warning = contract_lower::var_tokens::fallback_warning(&found.fallbacks);
    Ok(warning.map(CompileError::warning).into_iter().collect())
}
/// Compile one source text to a validated plan. A text has no path, so a
/// `use … from "./file.contract"` in it cannot be resolved: compile a file
/// that uses others with [`compile_path`].
pub fn compile(src: &str) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    sources::check_text_data_decls(&file)?;
    if let Some(u) = file.uses.first() {
        return Err(CompileError {
            pass: "use",
            id: "contract-use-unresolved".into(),
            message: format!(
                "`use {} from \"{}\"` needs this file's own path to resolve: compile it with `contract build <file>` (`compile_path`)",
                u.names.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "),
                u.path
            ),
            span: u.span,
            file: None,
            related: Box::new([]),
        });
    }
    compile_file(file, None)
}

/// [`compile`] at an explicit [`ComponentTier`] (`LLP 1243.002` D1).
pub fn compile_at_tier(src: &str, tier: ComponentTier) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    sources::check_text_data_decls(&file)?;
    check_text_profile(&file)?;
    let checked = contract_types::check(&file, contract_lower::tags::style)?;
    let analysis = contract_analyze::check(&checked)?;
    contract_lower::lower_at_tier(&checked, &analysis, None, tier).map_err(CompileError::from)
}

/// [`compile`] with full inline component expansion for targets not yet reading `component_defs`.
pub fn compile_inline(src: &str) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    sources::check_text_data_decls(&file)?;
    check_text_profile(&file)?;
    compile_file_inline(
        &file,
        None,
        None,
        CaptureSites::None,
        contract_lower::Profile::Web,
    )
    .map(|(plan, _)| plan)
    .map_err(first)
}
/// [`compile`], with the warnings beside its result (LLP 1116 D6): every
/// one the text earns once it type-checks, whether it then compiled or not.
pub fn compile_warned(src: &str) -> (Result<Plan, CompileError>, Vec<CompileError>) {
    let mut warned = Vec::new();
    let result = contract_syntax::parse(src)
        .map_err(CompileError::from)
        .and_then(|mut file| {
            contract_syntax::resolve_clock_timelines(&mut file)?;
            params(&mut file)?;
            warned.extend(vars(&mut file)?);
            sources::check_text_data_decls(&file)?;
            check_text_profile(&file)?;
            compile_file_warned(
                &file,
                None,
                None,
                CaptureSites::None,
                contract_lower::Profile::Web,
                &mut warned,
            )
            .map(|(plan, _)| plan)
            .map_err(first)
        });
    (result, warned)
}
/// [`compile`] for a terminal entry (LLP 1101): the terminal admission
/// profile first, then the plan with the terminal's field sheet — what
/// [`compile_path_terminal`] does for a file, for a test's source text.
pub fn compile_terminal(src: &str) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    sources::check_text_data_decls(&file)?;
    terminal::check(&file).map_err(first)?;
    picker::check_manifest(&file, &Manifest::default())
        .and(orientationlock::check_manifest(&file, &Manifest::default()))
        .map_err(first)?;
    compile_file_output(&file, None, None, false, contract_lower::Profile::Terminal)
        .map(|(plan, _)| plan)
        .map_err(first)
}
/// Compile a file by path, resolving every `use … from "./other.contract"`
/// (LLP 1017 P8): the used file is loaded the same way, transitively, and
/// all of its declarations — shapes, styles, components — are merged into
/// the using file after its own, each file's names its own (LLP 1091), so
/// the using file's first component stays the root and a used component is
/// a child. The named declaration must exist in the used file; one name
/// brought from two files' declarations, however alike, is refused; a cycle
/// is refused.
pub fn compile_path(path: &Path) -> Result<Plan, CompileError> {
    let mut cx = cx::CompileCx::empty();
    compile_path_in(&mut cx, path)
}

pub(crate) fn compile_path_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
) -> Result<Plan, CompileError> {
    let src = read_source_in(cx, path)?;
    compile_path_output_in(cx, path, &src, false)
        .map(|(plan, _)| plan)
        .map_err(first)
}

/// Compile a file with the development map of the nodes it produces.
pub fn compile_path_mapped(path: &Path) -> Result<(Plan, SourceMap), CompileError> {
    let mut cx = cx::CompileCx::empty();
    compile_path_mapped_in(&mut cx, path)
}

pub(crate) fn compile_path_mapped_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
) -> Result<(Plan, SourceMap), CompileError> {
    if cx.is_verification_edit(path) {
        compile_path_for_verification_in(cx, path)
    } else {
        let src = read_source_in(cx, path)?;
        compile_path_output_in(cx, path, &src, true)
            .map(|(plan, map)| (plan, map.expect("map requested")))
            .map_err(first)
    }
}

/// Compile with declaration sites for verification, omitting component caller locations.
pub fn compile_path_for_verification(path: &Path) -> Result<(Plan, SourceMap), CompileError> {
    let mut cx = cx::CompileCx::empty();
    compile_path_for_verification_in(&mut cx, path)
}

pub(crate) fn compile_path_for_verification_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
) -> Result<(Plan, SourceMap), CompileError> {
    let source = read_source_in(cx, path)?;
    lowered::compile_path_warned_in(
        cx,
        path,
        &source,
        CaptureSites::Verification,
        true,
        contract_lower::Profile::Web,
        None,
    )
    .map(|(plan, map)| {
        let map = map.expect("verification requests a map");
        debug_assert_eq!(
            map.caller_record_count(),
            0,
            "verification omits caller records"
        );
        (plan, map)
    })
    .map_err(first)
}

/// Check and publish a token edit with verification's declaration-only capture.
pub fn edit_design_token_for_verification(
    app: &Path,
    name: &str,
    value: &str,
    publish: impl FnOnce(Plan, SourceMap) -> Result<(), String>,
) -> Result<exact_forma::FileEdit, String> {
    let mut cx = cx::CompileCx::empty();
    cx.verification_entry = Some(app.to_owned());
    forma_params::edit_design_token_in(&mut cx, app, name, value, publish)
}

fn read_source(path: &Path) -> Result<String, CompileError> {
    let cx = cx::CompileCx::empty();
    read_source_in(&cx, path)
}

pub(crate) fn read_source_in(cx: &cx::CompileCx<'_>, path: &Path) -> Result<String, CompileError> {
    let read = cx
        .contract_text(path)
        .map_or_else(|| std::fs::read_to_string(path), Ok);
    let src = read.map_err(|e| CompileError {
        pass: "use",
        id: "contract-use-unreadable".into(),
        message: e.to_string(),
        span: Span::default(),
        file: Some(path.into()),
        related: Box::new([]),
    })?;
    Ok(src)
}
/// Compile source bytes with their file path for relative `use` and font
/// resolution. Unlike [`compile_path`], this never re-reads the root file;
/// callers that watch a file can compile the exact snapshot they observed.
pub fn compile_path_source(path: &Path, src: &str) -> Result<Plan, CompileError> {
    compile_path_output(path, src, false)
        .map(|(plan, _)| plan)
        .map_err(first)
}
/// At most this many diagnostics from one compile, except retired spellings.
pub const MAX_DIAGNOSTICS: usize = 20;
/// Compile a file by path, as [`compile_path`] does, and report every
/// independent refusal rather than the first: within a pass each
/// declaration, statement, element and attribute is checked whatever its
/// neighbours' fate, a misspelled or mistyped call site comes before what
/// it broke, and a pass runs only when the ones before it succeeded. At
/// most [`MAX_DIAGNOSTICS`], except retired spellings and read-after-write
/// sites, which are all reported.
/// `mapped` also returns the development map.
pub fn compile_path_all(
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = cx::CompileCx::empty();
    compile_path_all_in(&mut cx, path, mapped)
}

pub(crate) fn compile_path_all_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let src = read_source_in(cx, path).map_err(|e| vec![e])?;
    compile_path_output_in(cx, path, &src, mapped)
}

/// [`compile_path_all`] with inline expansion for a host without component frames.
pub fn compile_path_all_inline(
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    compile_path_warned_inline(
        path,
        &src,
        mapped.into(),
        true,
        contract_lower::Profile::Web,
        None,
    )
}

/// [`compile_path_all`] over the exact observed root source snapshot, as
/// [`compile_path_source`] is over the first refusal: a watcher reports every
/// refusal of the bytes it saw without reading the file again.
pub fn compile_path_source_all(
    path: &Path,
    src: &str,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_output(path, src, mapped)
}

fn first(mut all: Vec<CompileError>) -> CompileError {
    all.swap_remove(0)
}

/// Compile the exact observed root source snapshot and retain its source map.
/// Relative imports and fonts resolve as in [`compile_path_source`].
pub fn compile_path_source_mapped(
    path: &Path,
    src: &str,
) -> Result<(Plan, SourceMap), CompileError> {
    compile_path_output(path, src, true)
        .map(|(plan, map)| (plan, map.expect("map requested")))
        .map_err(first)
}

/// Every source compiling `path` reads, the root first, with where each came
/// from, and the loader's refusals if it stopped (LLP 1091 D10): what a
/// capture copies, a watcher watches, and a deploy freezes.
pub fn source_graph(path: &Path) -> SourceGraph {
    source_graph_base(path).map_or_else(|refused| refused, |base| base.tail())
}

/// [`source_graph`]'s Contract half ([`sources::GraphBase`]), which reads no design file, or its refusal (the root
/// unreadable) as the whole graph: the design server's walk keeps it across a design-only edit.
pub fn source_graph_base(path: &Path) -> Result<GraphBase, SourceGraph> {
    let mut cx = cx::CompileCx::empty();
    source_graph_base_in(&mut cx, path)
}

pub(crate) fn source_graph_base_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
) -> Result<GraphBase, SourceGraph> {
    // The server's planned text of the root, where it has one (stage 8 D).
    let refused = |message: String| SourceGraph {
        sources: Vec::new(),
        packages: Vec::new(),
        consulted: Vec::new(),
        owners: Vec::new(),
        errors: vec![CompileError {
            pass: "use",
            id: "contract-use-unreadable".into(),
            message,
            span: Span::default(),
            file: Some(path.into()),
            related: Box::new([]),
        }],
    };
    let src = match cx
        .contract_text(path)
        .map_or_else(|| std::fs::read_to_string(path), Ok)
    {
        Ok(src) => src,
        Err(e) => return Err(refused(format!("{}: {e}", path.display()))),
    };
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match source_root.canonicalize() {
        Ok(app_root) => Ok(sources::graph_base_in(cx, path, &src, &app_root)),
        Err(e) => Err(refused(format!("{}: {e}", source_root.display()))),
    }
}

/// The `.contract` files beside the root at `path` (not tests) that no
/// `use` from it reaches: another entry, or a file nothing uses yet.
pub fn unreached(path: &Path) -> Vec<PathBuf> {
    let graph = source_graph(path);
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    sources::unreached(&root, None, |p| graph.sources.iter().any(|s| s.path == p))
}

/// A file [`fix_uses`] wrote, and the `use` lines it wrote there.
pub type WrittenUses = (PathBuf, Vec<String>);

/// Write the `use` lines each file of the program rooted at `path` lacks
/// (LLP 1091 D1), as `contract-use-missing` names them: each file written,
/// with its lines, and the refusals no line answers (a name two files
/// declare, a generated name), which stay the author's.
pub fn fix_uses(path: &Path) -> Result<(Vec<WrittenUses>, Vec<CompileError>), Vec<CompileError>> {
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let unreadable = |p: &Path, e: std::io::Error| CompileError {
        pass: "use",
        id: "contract-use-unreadable".into(),
        message: format!("{}: {e}", p.display()),
        span: Span::default(),
        file: Some(p.into()),
        related: Box::new([]),
    };
    let app_root = source_root
        .canonicalize()
        .map_err(|e| vec![unreadable(source_root, e)])?;
    let mut written: Vec<WrittenUses> = Vec::new();
    // A written line can only bring names, never hide one, so a second
    // pass finds nothing new; the third is a bound, not a loop.
    for _ in 0..3 {
        let mut cx = cx::CompileCx::empty();
        let src = read_source_in(&cx, path).map_err(|e| vec![e])?;
        let fixes = sources::use_fixes(&mut cx, path, &src, &app_root)?;
        let mut wrote = false;
        let mut refused = Vec::new();
        for fix in fixes {
            // Never a file outside the app, whatever path reached it.
            let inside = fix
                .path
                .canonicalize()
                .is_ok_and(|p| p.starts_with(&app_root));
            if !fix.unresolved.is_empty() || fix.lines.is_empty() || !inside {
                refused.push(fix.error.clone());
            }
            if fix.lines.is_empty() || !inside {
                continue;
            }
            let before =
                std::fs::read_to_string(&fix.path).map_err(|e| vec![unreadable(&fix.path, e)])?;
            let after = sources::apply_uses(&before, &fix.lines);
            if after != before {
                std::fs::write(&fix.path, &after).map_err(|e| vec![unreadable(&fix.path, e)])?;
                written.push((fix.path, fix.lines.into_iter().map(|l| l.text).collect()));
                wrote = true;
            }
        }
        if !wrote {
            return Ok((written, refused));
        }
    }
    Ok((written, Vec::new()))
}

/// For a build script: `cargo:rerun-if-changed` for every source compiling
/// `path` reads, and each package's `package.json` (LLP 1091 D10), so an
/// edit to a used file or a library rebuilds the plan, not only an edit to
/// the root.
pub fn rerun_if_changed(path: &Path) {
    // The builder also detects restored bytes whose mtime predates the bake.
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS");
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR");
    println!("cargo:rerun-if-changed={}", path.display());
    let graph = source_graph(path);
    for source in &graph.sources {
        if source.path.is_absolute() {
            println!("cargo:rerun-if-changed={}", source.path.display());
        }
    }
    // Cargo reruns a script whose path is missing on every build. The bake
    // builder tracks its selected package's optional designs by existence;
    // a linked bake records them before Cargo. Dependencies and direct Cargo
    // watch the existing parent so an unchanged package stays warm.
    let managed = bake_manages_package();
    for consulted in graph.consulted.iter().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", consulted.display());
    }
    // A nearer `node_modules` an install could create or fill: installing
    // edits the `package.json` and lockfile beside it, which exist.
    for consulted in graph.consulted.iter().filter(|path| !path.exists()) {
        // A package design or bundled SVG image not there yet.
        if consulted
            .extension()
            .is_some_and(|e| e == "forma" || e.eq_ignore_ascii_case("svg"))
        {
            println!(
                "cargo:metadata=exact-optional-input={}",
                consulted.display()
            );
            if !managed {
                if let Some(dir) = consulted.ancestors().skip(1).find(|dir| dir.is_dir()) {
                    println!("cargo:rerun-if-changed={}", dir.display());
                }
            }
            continue;
        }
        let Some(modules) = consulted
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "node_modules"))
        else {
            continue;
        };
        for file in ["package.json", "bun.lock", "package-lock.json"] {
            let beside = modules.with_file_name(file);
            if beside.is_file() {
                println!("cargo:rerun-if-changed={}", beside.display());
            }
        }
    }
}

/// Whether the bake builder selected the package whose build script runs
/// (`EXACT_BAKE_PACKAGE_DIR` is its `CARGO_MANIFEST_DIR`), so it tracks the
/// script's `exact-optional-input` paths by existence. Otherwise the script
/// runs under direct Cargo or as a dependency, and Cargo alone decides.
pub(crate) fn bake_manages_package() -> bool {
    std::env::var_os("EXACT_BAKE_PACKAGE_DIR")
        .zip(std::env::var_os("CARGO_MANIFEST_DIR"))
        .is_some_and(|(selected, current)| {
            std::fs::canonicalize(selected)
                .ok()
                .zip(std::fs::canonicalize(current).ok())
                .is_some_and(|(selected, current)| selected == current)
        })
}

/// Canvas surface arguments checked against a game's emitted declaration
/// (`.shells/surfaces.json`, written by its last GPU build), apart from the compile: the
/// author's commands report them as warnings while the game's Rust is newer than the
/// declaration, and `contract types`/`rust` never stop on them. A bake checks them as errors,
/// against the declaration its GPU build has just written.
pub struct SurfaceFindings {
    /// Every call the declaration refuses.
    pub findings: Vec<CompileError>,
    /// The game source newer than the declaration, when one is.
    pub newer: Option<PathBuf>,
}

/// Compile a terminal entry (LLP 1101 D2): the terminal profile's refusals,
/// every one, then the ordinary compile.
pub fn compile_path_terminal(path: &Path) -> Result<Plan, Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let app_root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &app_root)?;
    terminal::check(&file).map_err(|all| {
        all.into_iter()
            .map(|e| sources.resolve(e))
            .collect::<Vec<_>>()
    })?;
    compile_path_checked(path, &src, false, true, contract_lower::Profile::Terminal)
        .map(|(plan, _)| plan)
}

/// The buttons whose `aria-keyshortcuts` chord types a key the game's
/// `Actions` also bind (LLP 1132 D11), as warnings: on every host the
/// shortcut takes that press, the key with exactly the chord's modifiers,
/// first, so the world does not hear it while the button shows; the key
/// with other modifiers still reaches the world. With a stale or missing
/// `.shells/keys.json`, a warning saying so. In an app with a Windows host,
/// the chords that never reach it there (LLP 1115.004 D9.6). Empty for an
/// app that declares no shortcut.
pub fn shortcut_findings(path: &Path) -> Result<Vec<CompileError>, Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let app_root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &app_root)?;
    contract_lower::check_collection_port(&file).map_err(|e| sources.resolve(e.into()))?;
    Ok(shortcut_warnings(&file, &app_root)
        .into_iter()
        .map(|e| sources.resolve(e))
        .collect())
}

fn shortcut_warnings(file: &contract_syntax::File, app_root: &Path) -> Vec<CompileError> {
    shortcut_warnings_with_manifest(file, app_root, None)
}

fn shortcut_warnings_with_manifest(
    file: &contract_syntax::File,
    app_root: &Path,
    manifest: Option<&Manifest>,
) -> Vec<CompileError> {
    if !contract_analyze::declares_shortcuts(file) {
        return Vec::new();
    }
    let mut out: Vec<CompileError> = match windows_host(app_root, manifest) {
        true => contract_analyze::check_windows_shortcuts(file)
            .into_iter()
            .map(|e| CompileError {
                pass: "warning",
                ..e.into()
            })
            .collect(),
        false => Vec::new(),
    };
    out.extend(game_shortcut_warnings(file, app_root));
    out
}

/// Whether the app has a Windows host: `app.json` declares `host.windows`,
/// or the app has a Windows crate (`windows/Cargo.toml`) to build one.
fn windows_host(app_root: &Path, manifest: Option<&Manifest>) -> bool {
    app_root.join("windows/Cargo.toml").is_file()
        || manifest.map_or_else(
            || Manifest::read(app_root).is_ok_and(|m| m.json.pointer("/host/windows").is_some()),
            |m| m.json.pointer("/host/windows").is_some(),
        )
}

fn game_shortcut_warnings(file: &contract_syntax::File, app_root: &Path) -> Vec<CompileError> {
    let keys = app_root.join(".shells/keys.json");
    let stale = |message: String| CompileError {
        pass: "warning",
        id: "analyze-shortcut-keys-stale".into(),
        message,
        span: Span::default(),
        file: Some(keys.as_path().into()),
        related: Box::new([]),
    };
    // A game built before its GPU build wrote the keys: say so, rather
    // than check against none.
    if !keys.is_file() {
        return match app_root.join(".shells/surfaces.json").is_file() {
            true => vec![stale("no .shells/keys.json, so button shortcuts are not checked against the game's `Actions`; a web or native build writes it".into())],
            false => Vec::new(),
        };
    }
    let mut out: Vec<CompileError> =
        contract_analyze::check_shortcut_keys(file, &surface::keys(app_root))
            .into_iter()
            .map(|e| CompileError {
                pass: "warning",
                ..e.into()
            })
            .collect();
    if let Some(newer) = surface::newer_rust_than(app_root, ".shells/keys.json") {
        out.push(stale(format!(
            ".shells/keys.json is older than {}: it names the keys of the game's last GPU build; a web or native build rewrites it",
            newer.display()
        )));
    }
    out
}

/// [`compile_path_all`] without the surface-argument check, which the
/// author's commands make apart ([`surface_findings`]).
pub fn compile_path_all_unchecked(
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_all_warned(path, mapped).0
}

/// What a build's result and warnings are: the plan or the refusals, and
/// beside either the warnings (LLP 1116 D6), which never fail it.
pub type Warned = (
    Result<(Plan, Option<SourceMap>), Vec<CompileError>>,
    Vec<CompileError>,
);

/// [`compile_path_all_unchecked`], with the warnings beside the result
/// (LLP 1116 D6). Ordinary lowering advice has the
/// [`contract_lower::MAX_WARNINGS`] cap. Termination findings on admitted
/// plans are reported once per site. A file the type checker refuses has none.
pub fn compile_path_all_warned(path: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(path, mapped, false)
}

/// [`compile_path_all`], surface arguments checked, with the warnings beside
/// the result as [`compile_path_all_warned`] gives them: what a build (the
/// web's, a bake) prints, so they reach whoever ran it and not only
/// `contract build` (LLP 1116.004 D7).
pub fn compile_path_all_with_warnings(path: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(path, mapped, true)
}

/// Compile an admitted web publication with warnings and inline expansion.
pub fn compile_path_all_with_warnings_inline(path: &Path, mapped: bool) -> Warned {
    compile_web_source(path, None, mapped)
}

/// Compile the web entry against the selected application's manifest.
pub fn compile_web_source(path: &Path, app: Option<&Path>, mapped: bool) -> Warned {
    compile_web_source_captured(path, app, mapped, None)
}

/// Compile a web publication using the manifest bytes selected by its driver.
pub fn compile_web_source_captured(
    path: &Path,
    app: Option<&Path>,
    mapped: bool,
    captured: Option<CapturedManifest<'_>>,
) -> Warned {
    let mut warnings = Vec::new();
    let result = lowered::compile_publication(
        path,
        app,
        mapped.into(),
        false,
        Some("web"),
        Some(&mut warnings),
        captured,
    )
    .map(lowered::ordinary);
    warnings.sort_by_key(warning_rank);
    (result, warnings)
}

fn compile_path_all_warned_with(path: &Path, mapped: bool, surfaces: bool) -> Warned {
    let mut cx = cx::CompileCx::empty();
    compile_path_all_warned_in(&mut cx, path, mapped, surfaces)
}

pub(crate) fn compile_path_all_warned_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
    mapped: bool,
    surfaces: bool,
) -> Warned {
    let mut warned = Vec::new();
    let result = read_source_in(cx, path)
        .map_err(|e| vec![e])
        .and_then(|src| {
            lowered::compile_path_warned_in(
                cx,
                path,
                &src,
                mapped.into(),
                surfaces,
                contract_lower::Profile::Web,
                Some(&mut warned),
            )
        });
    warned.sort_by_key(warning_rank);
    (result, warned)
}

/// Where a warning stands among a build's: lowering's order
/// ([`contract_lower::warning_rank::rank`]), which also chose which warnings
/// its cap kept.
pub fn warning_rank(warning: &CompileError) -> u8 {
    contract_lower::warning_rank::rank(&warning.id, &warning.message)
}

/// A warning only the web's picture shows
/// ([`contract_lower::warning_rank::web_only`]).
pub fn web_only(warning: &CompileError) -> bool {
    contract_lower::warning_rank::web_only(&warning.id, &warning.message)
}

/// A warning that is information, not a problem
/// ([`contract_lower::warning_rank::information`]).
pub fn information(warning: &CompileError) -> bool {
    contract_lower::warning_rank::information(&warning.id)
}

/// [`web_only`] for a warning as it is said (`file:line:col warning [id] message`).
pub fn web_only_said(said: &str) -> bool {
    said.split_once(" warning [")
        .and_then(|(_, rest)| rest.split_once("] "))
        .is_some_and(|(id, message)| contract_lower::warning_rank::web_only(id, message))
}

/// Text output groups [`web_only`] warnings on one line at the first warning's place,
/// keeping its message and the total count so repeated warnings do not bury other
/// diagnostics. `contract build --json` lists each.
pub fn web_only_line(first: &str, count: usize) -> String {
    let at = first.split_once(" warning [").map_or("", |(at, _)| at);
    let one = count == 1;
    format!(
        "{at} warning [lower-symbol-platform] {count} SF Symbol use{} draw{} blank on the web, here first: an icon token or a role draws on every host (`contract build --json` says each, and how)",
        if one { "" } else { "s" },
        if one { "s" } else { "" },
    )
}

/// The entry path's own canonical parent directory (never widened to an enclosing app).
pub(crate) fn entry_parent(path: &Path) -> Result<PathBuf, Vec<CompileError>> {
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    source_root.canonicalize().map_err(|e| {
        vec![CompileError {
            pass: "use",
            id: "contract-use-unreadable".into(),
            message: format!("{}: {e}", source_root.display()),
            span: Span::default(),
            file: Some(path.into()),
            related: Box::new([]),
        }]
    })
}

pub(crate) fn app_root(path: &Path) -> Result<PathBuf, Vec<CompileError>> {
    let own = entry_parent(path)?;
    Ok(properties::enclosing_app(&own).unwrap_or(own))
}

fn compile_path_output(
    path: &Path,
    src: &str,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = cx::CompileCx::empty();
    compile_path_output_in(&mut cx, path, src, mapped)
}

pub(crate) fn compile_path_output_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
    src: &str,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_checked_in(cx, path, src, mapped, true, contract_lower::Profile::Web)
}

fn compile_path_checked(
    path: &Path,
    src: &str,
    mapped: bool,
    surfaces: bool,
    profile: contract_lower::Profile,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let mut cx = cx::CompileCx::empty();
    compile_path_checked_in(&mut cx, path, src, mapped, surfaces, profile)
}

pub(crate) fn compile_path_checked_in(
    cx: &mut cx::CompileCx<'_>,
    path: &Path,
    src: &str,
    mapped: bool,
    surfaces: bool,
    profile: contract_lower::Profile,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    lowered::compile_path_warned_in(cx, path, src, mapped.into(), surfaces, profile, None)
}

fn compile_file(file: File, asset_root: Option<&Path>) -> Result<Plan, CompileError> {
    check_text_profile(&file)?;
    compile_file_output(&file, asset_root, None, false, contract_lower::Profile::Web)
        .map(|(plan, _)| plan)
        .map_err(first)
}

fn check_text_profile(file: &File) -> Result<(), CompileError> {
    if !file.collections().is_empty() {
        return Ok(());
    }
    // A text has no app, so no `file_handlers` (LLP 1069.002 D1).
    picker::check_manifest(file, &Manifest::default())
        .and(orientationlock::check_manifest(file, &Manifest::default()))
        .map_err(first)
}

impl From<CompileError> for Vec<CompileError> {
    fn from(e: CompileError) -> Self {
        vec![e]
    }
}

fn compile_file_output(
    file: &File,
    asset_root: Option<&Path>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    mapped: bool,
    profile: contract_lower::Profile,
) -> Result<(Plan, Option<contract_lower::Sites>), Vec<CompileError>> {
    compile_file_once(file, asset_root, strings, mapped.into(), profile, None)
}

/// Boot the plan once against `data` and write eligible resource boot values
/// into the plan as compiled data. The result still validates and its bytes
/// are a pure function of (source, data).
pub fn bake<D: DataSource>(plan: Plan, data: D) -> Result<Plan, BakeError> {
    bake_with_warnings(plan, data).map(|(plan, _)| plan)
}

/// Bake the first frame and retain warnings about calls deferred until launch.
pub fn bake_with_warnings<D: DataSource>(
    mut plan: Plan,
    data: D,
) -> Result<(Plan, Vec<String>), BakeError> {
    // The manifest names the app. An unnamed stand-in source preserves it;
    // Runner::boot refuses a nonempty source identity that disagrees.
    if plan.app_id.is_empty() {
        plan.app_id = data.app_id().to_string();
    }
    let runner = first_frame(&plan, data, true)?;
    let sources = runner.resource_sources();
    plan.clear_account_initials(sources);
    let mut b = PlanBuilder::from_plan(plan);
    let pending: Vec<String> = runner.pending();
    let dated = runner.resources_reading_clock();
    // A list member or page gets its request arguments at launch.
    for (i, row) in runner.plan().resources.iter().enumerate() {
        if matches!(
            runner.plan().str(row.source),
            "exactGeometry" | "exactNativeChain"
        ) || sources.get(i).is_some_and(|source| source.account_scoped())
            || !row.each.is_empty()
            || runner.plan().pagination(ResourcesId(i as u32)).is_some()
        {
            continue;
        }
        let name = runner
            .plan()
            .str(runner.plan().resources[i].name)
            .to_string();
        // A resource that observed secrets or external storage is the device's to answer,
        // not the build's (LLP 1018 D4): the bake's store is empty by
        // construction, so what is compiled for it is the empty-store answer
        // — the fresh install's first frame, never a developer's session —
        // and the row says so (`reader`, LLP 1027 D4),
        // so the host treats that value as a placeholder: a kept answer
        // from the device beats it, and a data source not ready at boot is
        // asked again at `data_ready`.
        if runner.resource_reads_store(&name) {
            b.set_resource_reader(ResourcesId(i as u32), true);
        }
        // @ref LLP 1048.003 D6 — a source that answers later at build shows
        // its placeholder there; that is not its answer, so a launch asks it.
        // @ref LLP 1054.000.002 D4 — nor is any placeholder, even one shown
        // without a ticket (a source not ready).
        // @ref LLP 1069.005 D2 — nor is an answer that drew randomness: its
        // value would be one draw every install shares.
        // @ref LLP 1027.000.000 D2 — nor is an answer asked at the bake's
        // date, which is unknown (zero): a launch would show it as the
        // device's, as a fresh install's "edited 20743d ago".
        if pending.contains(&name)
            || runner.resource_is_placeholder(&name)
            || runner.resource_draws_entropy(&name)
            || dated.get(i) == Some(&true)
        {
            continue;
        }
        if let Some(v) = runner.resource(&name) {
            b.set_resource_initial(ResourcesId(i as u32), v);
            // @ref LLP 1038 D5 — the compiled value is keyed by evaluated arguments.
            b.set_resource_initial_args(
                ResourcesId(i as u32),
                runner.resource_args(&name).expect("settled resource"),
            );
        }
    }
    b.finish()
        .map(|plan| (plan, runner.bake_warnings().to_vec()))
        .map_err(|e| BakeError::Runner(BakeRunError::Plan(e)))
}

/// The bake's refusals for a build that does not bake — the web's JS target (LLP 1071), whose
/// page asks its data module after it boots: the same shape checks and the same layout lint,
/// at the same point, so the web loop fails where a native bake would. The frame linted is
/// the one that page shows first — every app source not yet answering, each resource at its
/// placeholder. What only an answer shows is the native bake's alone, and a boot that needs
/// an answer to finish (an `else source()` row) is not refused here: the page's own boot
/// reports it.
pub fn check(plan: &Plan) -> Result<(), BakeError> {
    struct Unanswered;
    impl DataSource for Unanswered {
        fn ready(&self) -> bool {
            false
        }
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_data_seam::DataError> {
            Err(exact_data_seam::DataError::Unavailable(format!(
                "{source} answers in the page, not at build"
            )))
        }
    }
    // Only the unanswered source is excused: a trap, a shape, a derive's type or anything
    // else the boot refuses fails here as a bake fails.
    match first_frame(plan, Unanswered, false) {
        Err(BakeError::Runner(BakeRunError::Data {
            error: exact_data_seam::DataError::Unavailable(_),
            ..
        }))
        | Ok(_) => Ok(()),
        Err(refused) => Err(refused),
    }
}

/// The checks every build runs before it uses a plan, ending at the first
/// frame laid out and linted: the settled session, booted on `data`, for the bake.
/// `answered` is false for [`check`]'s frame, whose placeholders say
/// nothing about the content a layout verdict may rest on.
fn first_frame<D: DataSource>(
    plan: &Plan,
    data: D,
    answered: bool,
) -> Result<bake::BakedSession, BakeError> {
    use exact_plan_analysis::{delivery, page, transport, viewport};
    fact_shape(
        plan,
        exact_plan_analysis::midi::SOURCE,
        exact_plan_analysis::midi::FIELDS,
        "bake-midi-field",
    )?;
    midi::shape(plan)?;
    fact_shape(
        plan,
        "exactActivities",
        &["activities", "frequentPushesEnabled", "linked"],
        "bake-activities-field",
    )?;
    activities::shape(plan)?;
    fact_shape(
        plan,
        delivery::SOURCE,
        &delivery::FIELDS,
        "bake-delivery-field",
    )?;
    fact_shape(
        plan,
        viewport::SOURCE,
        viewport::FIELDS,
        "bake-viewport-field",
    )?;
    fact_shape(plan, page::SOURCE, page::FIELDS, "bake-page-field")?;
    fact_shape(
        plan,
        transport::SOURCE,
        transport::FIELDS,
        "bake-transport-field",
    )?;
    surface::shape(plan)?;
    let mut runner = bake::BakedSession::boot(plan.clone(), data, bake::BootOptions::default())?;
    // A binding that traps on the baked answers fails the build, where runtime
    // would unset its row and go on (LLP 1017.003 D3).
    if let Some(line) = runner.journal().find(|l| l.contains(" trapped Trap(")) {
        let site = line
            .split("(site ")
            .nth(1)
            .and_then(|s| s.split(')').next());
        return Err(BakeError::Lint {
            id: "bake-binding-trap",
            message: line.to_string(),
            site: site.and_then(|s| s.parse().ok()).map(exact_plan::NodesId),
        });
    }
    lint(&mut runner, answered)?;
    Ok(runner)
}

/// The runner's own sources (LLP 1030 D7 delivery; LLP 1039 D1 viewport;
/// LLP 1069.000 D2 page) are answered by the runner, not by the data crate,
/// so the fields each can fill are a closed set — a declared field it does
/// not know would refuse every boot on every device, which is a build-time
/// refusal here instead, naming the field.
fn fact_shape(
    plan: &Plan,
    source: &str,
    fields: &[&str],
    id: &'static str,
) -> Result<(), BakeError> {
    for row in plan.resources.iter() {
        if plan.str(row.source) != source {
            continue;
        }
        let name = plan.str(row.name);
        let ty = plan.type_(row.ty);
        if ty.kind != exact_plan::TypeKind::Record {
            return Err(BakeError::Lint {
                site: None,
                id,
                message: format!(
                    "`resource {name} = {source}()` must be `as shape` a record of {}",
                    fields.join(", ")
                ),
            });
        }
        for f in ty.fields.iter() {
            let field = plan.str(plan.field(f).name);
            if !fields.contains(&field) {
                return Err(BakeError::Lint {
                    site: None,
                    id,
                    message: format!(
                        "`{name}` declares `{field}`, which {source} does not answer; it answers {}",
                        fields.join(", ")
                    ),
                });
            }
            fact_enums::check(plan, source, field, plan.field(f).ty, id)?;
        }
    }
    Ok(())
}

/// The layout lint (LLP 1017 P1d): the compiler cannot see layout, bake can.
/// The first frame is laid out at [`LINT_VIEWPORT`] on the monospace
/// measurer, and two invalid forms are refused with the
/// node's name: a `scroll` that is exactly as tall as its children with
/// nothing bounding it (it grows, and never scrolls), and a
/// pressable with zero area (nothing can press it). A pressable
/// holding an image or a canvas is exempt: their size is the host's.
/// A pressable hidden by `display: none` on itself or an ancestor is skipped.
///
/// Unanswered (`answered` false, [`check`]), a verdict that could rest on a
/// placeholder is not given: an empty list's `scroll`, or a button whose
/// label is a resource's empty zero. A zero-area pressable is still refused
/// if its own `width` or `height` is explicitly zero.
fn lint(runner: &mut bake::BakedSession, answered: bool) -> Result<(), BakeError> {
    lint_at(runner, LINT_VIEWPORT, answered)
}

mod bake_lint;
pub(crate) use bake_lint::lint_at;

mod module_targets;
pub use module_targets::{
    admit_saved_web_plan, module_plan_map, package_admission_path, reached_module_slices,
    saved_package_admission, web_package_bindings, MODULE_TARGETS,
};

/// Check the reached package declarations for the build's target; the web
/// target also refuses account sign-in ([`Manifest::web_account`]).
pub fn check_plan_target(
    plan: &Plan,
    target: &str,
    map: Option<&SourceMap>,
    input: &Path,
) -> Result<(), Vec<CompileError>> {
    if target == "web" {
        let refusal = match map.and_then(|map| map.admitted_manifest()) {
            Some((manifest, _)) => Manifest::web_account_of(plan, Some(&manifest.json), input),
            None => Manifest::web_account(plan, input),
        };
        if let Some(refusal) = refusal {
            return Err(vec![refusal]);
        }
    }
    if let Some(map) = map {
        map.check_mouse_detail(target)?;
    }
    module_targets::check_plan_target(plan, target, map, input)
}
