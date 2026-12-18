//! The mapped compile for a target that carries the origin collection port (LLP 1172.026.006
//! §9): a device build and the development session. It runs every check the ordinary mapped
//! compile runs, on the same path (`lowered.rs`), and an app with no collection compiles to
//! the same plan. Every other compile entry refuses a source that declares a collection with
//! `lower-collection-port`.

use super::*;
use exact_plan::collection::CollectionPlan;

/// An app whose source declares an origin collection, compiled once with its development
/// map: the envelope a collection engine opens, the plan and declaration it carries, and
/// the map of the nodes it produces.
pub struct CompiledCollection {
    /// The encoded envelope, as `CollectionPlan::decode` opens it.
    pub envelope: Vec<u8>,
    /// The envelope's plan and the collection's declaration.
    pub plan: CollectionPlan,
    /// The development map of the plan's nodes, writes and regions.
    pub map: SourceMap,
    /// The app's directory, canonical, against which the map's sources are named.
    pub directory: PathBuf,
}

/// An app compiled for a target that carries the collection port: an app with no
/// collection as [`compile_path_mapped`] compiles it, or one with an origin collection as
/// the envelope its engine opens.
pub enum PortCompiled {
    /// An app with no collection: what [`compile_path_mapped`] returns for it.
    Ordinary(Plan, SourceMap),
    /// An app that declares an origin collection.
    Collection(CompiledCollection),
}

/// Compile `path`, an app's `app.contract`, with its development map, for a target that
/// carries the collection port: a device build, release or development, and the development
/// session. Each passes what every device build passes [`compile_path_mapped`] today: the
/// `Web` profile, sites captured with the style rows they omit, surface arguments checked.
pub fn compile_path_ported(path: &Path) -> Result<PortCompiled, Vec<CompileError>> {
    ported(path, CaptureSites::from(true), None)
}

/// Compile a collection-capable publication against an explicit platform.
pub fn compile_path_ported_for_target(
    path: &Path,
    target: &str,
) -> Result<PortCompiled, Vec<CompileError>> {
    let mut cx = crate::cx::CompileCx::empty();
    ported_in(&mut cx, path, CaptureSites::from(true), Some(target))
}

impl PortCompiled {
    /// [`compile_path_ported`] with sites captured as `capture`, for a census seed: every
    /// caller that builds passes [`compile_path_ported`]'s capture.
    #[doc(hidden)]
    pub fn captured(path: &Path, capture: CaptureSites) -> Result<Self, CompileError> {
        let mut cx = crate::cx::CompileCx::empty();
        ported_in(&mut cx, path, capture, None).map_err(first)
    }
}

pub(crate) fn ported_in(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &Path,
    capture: CaptureSites,
    target: Option<&str>,
) -> Result<PortCompiled, Vec<CompileError>> {
    compile_in(cx, path, capture, true, target)
}

pub(crate) fn compile_in(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &Path,
    capture: CaptureSites,
    collection_port: bool,
    target: Option<&str>,
) -> Result<PortCompiled, Vec<CompileError>> {
    let (lowered, map) = lowered::compile_publication_in(
        cx,
        path,
        None,
        capture,
        collection_port,
        target,
        None,
        None,
    )?;
    let map = map.expect("a mapped compile has a map");
    if let Some(target) = target {
        map.check_mouse_detail(target)?;
    }
    Ok(match lowered {
        contract_lower::LoweredPlan::Ordinary(plan) => PortCompiled::Ordinary(plan, map),
        contract_lower::LoweredPlan::Collection(plan, envelope) => {
            PortCompiled::Collection(CompiledCollection {
                envelope,
                plan,
                map,
                directory: app_root(path)?,
            })
        }
    })
}

fn ported(
    path: &Path,
    capture: CaptureSites,
    target: Option<&str>,
) -> Result<PortCompiled, Vec<CompileError>> {
    let mut cx = crate::cx::CompileCx::empty();
    ported_in(&mut cx, path, capture, target)
}

/// Compile `path`, an app's `app.contract` that declares an origin collection, as
/// [`compile_path_ported`] does. A source with no collection is refused by name:
/// [`compile_path_mapped`] compiles it.
pub fn compile_path_collection_mapped(path: &Path) -> Result<CompiledCollection, CompileError> {
    match compile_path_ported(path).map_err(first)? {
        PortCompiled::Collection(app) => Ok(app),
        PortCompiled::Ordinary(..) => Err(CompileError {
            pass: "lower",
            id: "lower-no-collection".into(),
            message: "the app declares no origin collection; compile it with the ordinary entry"
                .into(),
            span: Span::default(),
            file: Some(path.into()),
            related: Box::new([]),
        }),
    }
}
