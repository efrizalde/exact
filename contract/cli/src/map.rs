//! Development-only source locations beside a plan, never inside its bytes.
//! @ref LLP 1035.005 D3; LLP 1035.002 D6.

use crate::{sources::Sources, BakeError, CompileError, RelatedLocation};
use contract_lower::{CaptureSites, Declared, Origin, Sites};
use contract_syntax::Span;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::Path;

#[path = "component_costs.rs"]
mod component_costs;
#[path = "omitted_sites.rs"]
mod omitted_sites;
#[path = "plan_map.rs"]
mod plan_map;
#[path = "selection_sites.rs"]
mod selection_sites;
#[path = "style_sites.rs"]
mod style_sites;

/// Whether an attribute writes paint rows alone (LLP 1122 D14): `set-row`
/// edits one; a layout row, a prop or a handler is the author's. The source
/// map marks a written row that is not (`layout`).
pub fn paint_row(a: &contract_syntax::Attr) -> bool {
    let rows = contract_lower::tags::rows(a);
    !rows.is_empty() && !rows.iter().any(|r| r.affects_layout())
}

/// Compiler-owned locations for plan nodes and named declarations.
/// Source files resolve through each span's identity, including slot fills and
/// declarations imported separately from their component call sites.
#[derive(Clone)]
pub struct SourceMap {
    // A compile carries space for the optional map even when it captures no sites.
    sites: std::sync::Arc<Sites>,
    sources: std::sync::Arc<Sources>,
    snapshot_input: Option<std::sync::Arc<(std::path::PathBuf, contract_syntax::File)>>,
    graph_base: std::sync::Arc<crate::sources::GraphBase>,
    event_streams: Result<Vec<(String, crate::EventStream)>, String>,
    wrote_notfound: bool,
    collection: Option<Span>,
}

/// The declarations and combined data plan for a publication build.
pub struct PublicationDeclarations {
    pub text: String,
    pub replay: bool,
    pub widget_sources: Option<exact_plan::Plan>,
}

/// Compile for web publication with source ranges and surface signatures.
/// Capture omitted style rows only for development provenance.
/// Retains compiled-once `component_defs`/`component_uses` for web ES factory emission (`LLP 1243.002` D3).
pub fn compile_path_mapped_with_omissions(
    path: &std::path::Path,
    development_provenance: bool,
) -> Result<(exact_plan::Plan, SourceMap), Vec<CompileError>> {
    let mut cx = crate::cx::CompileCx::empty();
    compile_path_mapped_with_omissions_in(&mut cx, path, development_provenance)
}

/// Compile for web publication with source ranges while also collecting lowering warnings.
pub fn compile_path_mapped_with_omissions_and_warnings(
    path: &std::path::Path,
    development_provenance: bool,
    warnings: &mut Vec<CompileError>,
) -> Result<(exact_plan::Plan, SourceMap), Vec<CompileError>> {
    let mut cx = crate::cx::CompileCx::empty();
    compile_path_mapped_with_omissions_warned_in(
        &mut cx,
        path,
        development_provenance,
        Some(warnings),
    )
}

pub(crate) fn compile_path_mapped_with_omissions_in(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &std::path::Path,
    development_provenance: bool,
) -> Result<(exact_plan::Plan, SourceMap), Vec<CompileError>> {
    compile_path_mapped_with_omissions_warned_in(cx, path, development_provenance, None)
}

pub(crate) fn compile_path_mapped_with_omissions_warned_in(
    cx: &mut crate::cx::CompileCx<'_>,
    path: &std::path::Path,
    development_provenance: bool,
    warnings: Option<&mut Vec<CompileError>>,
) -> Result<(exact_plan::Plan, SourceMap), Vec<CompileError>> {
    let capture = CaptureSites::Publication {
        omissions: development_provenance,
    };
    super::lowered::compile_publication_in(
        cx,
        path,
        None,
        capture,
        false,
        Some("web"),
        warnings,
        None,
    )
    .and_then(|(lowered, map)| {
        let contract_lower::LoweredPlan::Ordinary(plan) = lowered else {
            unreachable!("web publication has no collection port")
        };
        crate::check_plan_target(&plan, "web", map.as_ref(), path)?;
        Ok((plan, map.expect("map requested")))
    })
}

/// Inline-expanded variant of [`compile_path_mapped_with_omissions`] used by differential
/// parity tests comparing compiled-once components against full inlining (`LLP 1243.002` D5).
pub fn compile_path_mapped_inline(
    path: &std::path::Path,
    development_provenance: bool,
) -> Result<(exact_plan::Plan, SourceMap), Vec<CompileError>> {
    let capture = CaptureSites::Publication {
        omissions: development_provenance,
    };
    let src = crate::read_source(path).map_err(|e| vec![e])?;
    super::lowered::compile_path_warned_inline(
        path,
        &src,
        capture,
        true,
        contract_lower::Profile::Web,
        None,
    )
    .and_then(|(plan, map)| {
        crate::check_plan_target(&plan, "web", map.as_ref(), path)?;
        Ok((plan, map.expect("map requested")))
    })
}

/// SHA-256 of the final encoded plan, matching the development envelope.
pub fn plan_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Revision of the authored Contract files, in public path order.
pub fn contract_revision<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> [u8; 32] {
    let files: std::collections::BTreeMap<_, _> = files.into_iter().collect();
    let mut digest = Sha256::new();
    for (path, text) in files {
        for bytes in [path.as_bytes(), text.as_bytes()] {
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        }
    }
    digest.finalize().into()
}

/// Wire spelling for a Contract source graph revision on a mounted-site request.
pub fn contract_revision_label(revision: &[u8; 32]) -> String {
    format!(
        "contract:{}",
        revision
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

impl SourceMap {
    pub(crate) fn check_mouse_detail(&self, target: &str) -> Result<(), Vec<CompileError>> {
        if let Some(span) = self.sites.mouse_detail {
            if !matches!(target, "web" | "macos") {
                return Err(vec![self.sources.resolve(contract_lower::LowerError {
                    id: "mouse-detail-target",
                    message: format!("`{target}` cannot distinguish clicks from keyboard or assistive presses. Omit `MouseEvent.detail` or target web or macOS."),
                    span,
                }.into())]);
            }
        }
        Ok(())
    }

    pub(crate) fn parts(&self) -> (&Sites, &Sources) {
        (&self.sites, &self.sources)
    }

    pub(crate) fn new(
        mut sites: Sites,
        sources: Sources,
        root: &std::path::Path,
        file: contract_syntax::File,
    ) -> Self {
        let has_entries = sources.manifest.as_ref().is_some_and(|manifest| {
            ["widgets", "live_activities", "watch"].iter().any(|key| {
                manifest
                    .json
                    .get(key)
                    .is_some_and(|rows| rows.as_array().is_none_or(|rows| !rows.is_empty()))
            })
        });
        if let Some(calls) = &mut sites.commands {
            for span in calls.values_mut() {
                if let Some(source) = file.names.sources.get(span) {
                    *span = *source;
                }
            }
        }
        let graph_base = crate::sources::graph_base_from_compiled(&sources, root, &file);
        Self {
            sites: sites.into(),
            event_streams: sources.manifest.as_ref().map_or_else(
                || Ok(Vec::new()),
                |manifest| manifest.event_streams(file.components.first()),
            ),
            sources: sources.into(),
            wrote_notfound: contract_syntax::implicit_notfound(&file),
            collection: file
                .collections()
                .first()
                .map(|declaration| declaration.span),
            graph_base: std::sync::Arc::new(graph_base),
            snapshot_input: has_entries.then(|| std::sync::Arc::new((root.to_path_buf(), file))),
        }
    }

    /// The app directory the compiler used for the manifest and local resources.
    pub fn compiled_app_root(&self) -> &Path {
        &self.graph_base.app_root
    }

    /// Resolve the source graph from this compilation's already-loaded sources and design
    /// without re-lexing or re-parsing Contract files (`LLP 1243.001` D3).
    pub fn source_graph(&self) -> crate::SourceGraph {
        self.graph_base.tail_with_design(self.compiled_design())
    }

    /// Inputs used to publish this compilation. An absent implicit package design
    /// is a watch dependency and supplied no bytes to the captured build.
    pub fn publication_graph(&self) -> crate::SourceGraph {
        let mut graph = self.source_graph();
        let absent = &self.sources.absent_package_designs;
        if !absent.is_empty() {
            graph
                .sources
                .retain(|source| !absent.contains(&source.path));
            graph.consulted.retain(|path| !absent.contains(path));
        }
        graph
    }

    /// TypeScript declarations over the exact app, widget and design sources
    /// compiled for publication. A build may omit declarations when it has
    /// no local reader and replay can derive them from the plan alone.
    pub fn publication_declarations(
        &self,
        plan: &exact_plan::Plan,
        needed_locally: bool,
        check_secondary: bool,
    ) -> Result<Option<PublicationDeclarations>, String> {
        let exports = self
            .sources
            .app_design_source
            .and_then(|id| crate::typescript::design_exports_from(&self.sources.texts[id]));
        let widget_plan = self
            .snapshot_input
            .as_deref()
            .map(|(root, file)| {
                crate::snapshot::admitted_source_plan(
                    root,
                    file,
                    &self.sources,
                    plan,
                    check_secondary,
                )
            })
            .transpose()?
            .flatten();
        let retain = exports.is_some() || widget_plan.is_some();
        if !needed_locally && !retain {
            return Ok(None);
        }
        let text = crate::typescript_exporting(
            widget_plan.as_ref().unwrap_or(plan),
            exports.as_deref(),
            &[],
        )?;
        Ok(Some(PublicationDeclarations {
            text,
            replay: retain,
            widget_sources: widget_plan,
        }))
    }

    /// Subscriptions resolved against the authored root before lowering introduces component-local names.
    pub fn event_streams(&self) -> Result<&[(String, crate::EventStream)], &str> {
        self.event_streams.as_deref().map_err(String::as_str)
    }

    /// The manifest selected for this compilation and its input bytes.
    pub fn admitted_manifest(&self) -> Option<(&crate::Manifest, &[u8])> {
        self.sources
            .manifest
            .as_ref()
            .map(|manifest| (manifest, self.sources.manifest_bytes.as_slice()))
    }

    /// Whether the compiler wrote the app's `notfound` route (LLP 1116.009 D2), as it decided
    /// over the app's files merged.
    pub fn wrote_notfound(&self) -> bool {
        self.wrote_notfound
    }

    /// The declaration that selected the collection port, in its original source.
    pub fn collection_source(&self) -> Option<(&std::path::Path, &str, Span)> {
        let span = self.collection?;
        Some((
            self.sources.path(span),
            self.sources.texts.get(span.source_id as usize)?.as_ref(),
            span,
        ))
    }

    /// The source files and their bytes as the compiler read them, in load order.
    pub fn compiled_sources(&self) -> impl Iterator<Item = (&std::path::Path, &str)> {
        self.sources
            .paths()
            .iter()
            .zip(&self.sources.texts)
            .map(|(path, text)| (path.as_path(), text.as_ref()))
    }

    /// The selected application design, when one is compiled.
    pub fn compiled_design(&self) -> Option<&std::path::Path> {
        self.sources
            .app_design_source
            .map(|id| self.sources.paths()[id].as_path())
    }

    /// Checked argument types of a surface call in this compilation's plan.
    pub fn surface_signature(
        &self,
        surface: exact_plan::SurfacesId,
    ) -> Option<&[contract_lower::SurfaceType]> {
        self.sites
            .surface_signatures
            .as_ref()?
            .get(&surface.0)
            .map(Vec::as_slice)
    }

    /// A producer compiled a verified copy of the app tree. Restore its original
    /// filenames by relative path, without reading newer source contents. Every
    /// source must belong to the captured tree; a refusal changes no locations.
    pub fn relocate_sources(
        &mut self,
        captured: &std::path::Path,
        original: &std::path::Path,
    ) -> Result<(), String> {
        self.relocate_sources_through(&[(captured.to_path_buf(), original.to_path_buf())])
    }

    /// [`relocate_sources`](Self::relocate_sources) through several captured
    /// directories: each pair maps the sources under its first path to the
    /// second, the first pair that holds a source winning.
    pub fn relocate_sources_through(
        &mut self,
        moves: &[(std::path::PathBuf, std::path::PathBuf)],
    ) -> Result<(), String> {
        std::sync::Arc::make_mut(&mut self.sources).relocate(moves)
    }

    /// Whether the source as compiled says `w` where it says it was
    /// written: its name at its place, then `=`. A row the compiler
    /// composed or renamed (an animation's longhands, a symbol's tint, a
    /// grouped field's `flex` made `flex-grow`) keeps another attribute's
    /// span and says nowhere (LLP 1122 D6, fail closed). `lines` keeps
    /// each source's line starts.
    fn written_there(
        &self,
        lines: &mut std::collections::HashMap<u32, Vec<usize>>,
        w: &contract_lower::Written,
    ) -> bool {
        let id = w.span.source_id;
        let Some(text) = self.sources.texts.get(id as usize) else {
            return false;
        };
        let starts = lines.entry(id).or_insert_with(|| {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        });
        let Some(&start) = starts.get((w.span.line as usize).wrapping_sub(1)) else {
            return false;
        };
        let line = text[start..].split('\n').next().unwrap_or("");
        line.get((w.span.col as usize).wrapping_sub(1)..)
            .and_then(|rest| rest.strip_prefix(w.name.as_str()))
            .is_some_and(|rest| rest.trim_start_matches(' ').starts_with('='))
    }

    /// The attribute a base row came from (LLP 1122 D6), `set-row`'s
    /// address, and its name as written (a shorthand's for an expansion:
    /// `padding` for `padding_top`).
    fn written(
        &self,
        out: &mut Vec<u8>,
        lines: &mut std::collections::HashMap<u32, Vec<usize>>,
        origin: &Origin,
    ) {
        let Some(w) = origin.written().filter(|w| self.written_there(lines, w)) else {
            return;
        };
        out.extend_from_slice(b",\"at\":{");
        self.at(out, w.span);
        out.extend_from_slice(b"},\"attr\":");
        quote(out, &w.name);
        // A layout row (LLP 1122 D14), which `set-row` refuses by this same
        // test: said, so a client offers it no edit. The value is empty:
        // `tags::rows` reads it only for `resize`, a handler when an ident
        // or call, never a written row.
        let written = contract_syntax::Attr {
            name: w.name.clone(),
            value: contract_syntax::Expr::Str(String::new(), w.span),
            span: w.span,
            written: true,
        };
        if !crate::paint_row(&written) {
            out.extend_from_slice(b",\"layout\":true");
        }
    }

    fn at(&self, out: &mut Vec<u8>, span: Span) {
        Self::at_file(out, span, &self.sources.path(span).to_string_lossy());
    }

    fn at_file(out: &mut Vec<u8>, span: Span, file: &str) {
        out.extend_from_slice(b"\"file\":");
        quote(out, file);
        write!(
            out,
            ",\"line\":{},\"col\":{},\"end_col\":{}",
            span.line, span.col, span.end_col
        )
        .unwrap();
    }

    /// Site `site`'s chain as the page's walk up its own tree takes it (host/web-js/inspect-dev.js `selectUp`):
    /// from the node, each plan ancestor whose instance is one not yet seen is a step. Each step is
    /// `(call, at, slot)`: a lexical ancestor `at` is reached through the call of its child on the way
    /// (`call`), as the map's `chain` writes it; any other instance is a slot's host, named by its own call.
    /// None when the steps are the chain itself (no fill on the way, no instance without elements).
    fn steps(&self, site: usize, copies: &[usize]) -> Option<Vec<(u32, u32, bool)>> {
        let (nodes, instances) = (&self.sites.nodes, &self.sites.instances);
        let node = &nodes[site];
        let mut lexical = Vec::new();
        let mut at = node.instance;
        while let Some(parent) = instances[at as usize].parent {
            instances[at as usize].span?;
            lexical.push((at, parent, false));
            at = parent;
        }
        let (mut seen, mut from, mut steps) = (
            vec![copies[node.instance as usize]],
            node.instance,
            Vec::new(),
        );
        let mut visit_instance = |x: u32, seen: &mut Vec<usize>, from: &mut u32| -> Option<()> {
            let k = copies[x as usize];
            if !seen.contains(&k) {
                seen.push(k);
                // The child of `x` on `from`'s lexical chain, if `x` is a lexical ancestor of it.
                let mut child = *from;
                let lexical_step = loop {
                    match instances[child as usize].parent {
                        Some(parent) if parent == x => break Some(child),
                        Some(parent) => child = parent,
                        None => break None,
                    }
                };
                instances[lexical_step.unwrap_or(x) as usize].span?;
                steps.push(match lexical_step {
                    Some(call) => (call, x, false),
                    None => (x, x, true),
                });
                *from = x;
            }
            Some(())
        };
        let mut up = node.parent;
        let mut slot_idx = node.slot_hosts.len();
        while let Some(p) = up {
            let parent_node = &nodes[p as usize];
            while slot_idx > parent_node.slot_hosts.len() {
                slot_idx -= 1;
                visit_instance(node.slot_hosts[slot_idx], &mut seen, &mut from)?;
            }
            visit_instance(parent_node.instance, &mut seen, &mut from)?;
            up = parent_node.parent;
        }
        while slot_idx > 0 {
            slot_idx -= 1;
            visit_instance(node.slot_hosts[slot_idx], &mut seen, &mut from)?;
        }
        (steps != lexical).then_some(steps)
    }

    fn declarations(
        &self,
        out: &mut Vec<u8>,
        declarations: &[Declared],
        public: bool,
    ) -> Result<(), String> {
        out.push(b'{');
        for (i, declaration) in declarations.iter().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            quote(out, &declaration.name);
            out.extend_from_slice(b":{");
            if public {
                Self::at_file(out, declaration.span, self.public_name(declaration.span)?);
            } else {
                self.at(out, declaration.span);
            }
            out.extend_from_slice(b",\"component\":");
            quote(
                out,
                declaration
                    .component
                    .as_deref()
                    .unwrap_or(&self.sites.instances[declaration.instance as usize].component),
            );
            out.push(b'}');
        }
        out.push(b'}');
        Ok(())
    }

    /// The authored command or send source at an offset in this action's bytecode.
    pub fn command(
        &self,
        action: exact_plan::ActionsId,
        pc: usize,
    ) -> Option<(&std::path::Path, Span)> {
        let span = *self.sites.commands.as_ref()?.get(&(action, pc))?;
        Some((self.sources.path(span), span))
    }

    /// Authored tool names in the admission map, in plan order.
    pub fn tool_names(&self) -> impl Iterator<Item = (&Path, Span)> {
        self.sites
            .tool_names
            .iter()
            .map(|&span| (self.sources.path(span), span))
    }

    /// Authored calls to the built-in translation function in the lowered plan.
    pub fn translation_calls(&self) -> impl Iterator<Item = (&Path, Span)> {
        self.sites
            .translations
            .iter()
            .flatten()
            .map(|&span| (self.sources.path(span), span))
    }

    fn end(&self, span: Span) -> Span {
        self.sites.extents.get(&span).copied().unwrap_or(span)
    }

    /// The assignment identified by action index and relative StoreSlot offset.
    pub fn write(&self, pc: u64) -> Option<(&std::path::Path, (Span, Span))> {
        let (_, span) = self.sites.writes.iter().find(|(at, _)| *at == pc)?;
        let end = self.end(*span);
        Some((self.sources.path(*span), (*span, end)))
    }

    /// Where plan node `node` was declared: its file, its first token and its last. The
    /// declaration runs through its last authored token, its children's included, so the
    /// range is the text an edit of the declaration replaces.
    pub fn node(&self, node: usize) -> Option<(&std::path::Path, (Span, Span))> {
        let site = self.sites.nodes.get(node)?;
        Some((self.sources.path(site.span), (site.span, site.end)))
    }

    /// The authored attribute responsible for a binding, including a pressed-state style.
    pub fn binding_source(
        &self,
        node: usize,
        kind: exact_plan::BindingKind,
        id: u16,
    ) -> Option<(&std::path::Path, Span)> {
        let span = match kind {
            exact_plan::BindingKind::Prop => *self
                .sites
                .binding_spans
                .as_ref()?
                .props
                .get(&(node as u32, id))?,
            exact_plan::BindingKind::Style => {
                match self.style_origin(node, exact_kernel_style::StyleId::from_bit(id.into())?)? {
                    Origin::State { span, .. } => *span,
                    origin => self.authored_style(origin)?.span,
                }
            }
        };
        Some((self.sources.path(span), span))
    }

    /// The authored handler attribute on this node.
    pub fn handler_source(
        &self,
        node: usize,
        event: exact_plan::EventKind,
    ) -> Option<(&std::path::Path, Span)> {
        let span = *self
            .sites
            .binding_spans
            .as_ref()?
            .events
            .get(&(node as u32, event as u32))?;
        Some((self.sources.path(span), span))
    }

    /// The shared definition holding the plan node, when its component was compiled once.
    pub fn node_component(&self, node: usize) -> Option<exact_plan::ComponentDefsId> {
        self.sites.nodes.get(node)?.component_def
    }

    /// The attribute that authored the plan node's base style row.
    pub fn written_style(
        &self,
        node: usize,
        row: exact_kernel_style::StyleId,
    ) -> Option<&contract_lower::Written> {
        self.authored_style(self.style_origin(node, row)?)
    }

    fn style_origin(&self, node: usize, row: exact_kernel_style::StyleId) -> Option<&Origin> {
        self.sites
            .nodes
            .get(node)?
            .rows
            .iter()
            .find(|(id, _)| *id == row)
            .map(|(_, origin)| origin)
    }

    fn authored_style<'a>(&self, origin: &'a Origin) -> Option<&'a contract_lower::Written> {
        origin
            .written()
            .filter(|w| self.written_there(&mut Default::default(), w))
    }

    /// The source and full authored extent of a compiled use in plan order.
    pub fn component_use(
        &self,
        id: exact_plan::ComponentUsesId,
    ) -> Option<(&std::path::Path, (Span, Span))> {
        let (span, _) = *self.sites.component_uses.get(id.0 as usize)?;
        let end = self.end(span);
        Some((self.sources.path(span), (span, end)))
    }

    /// Where plan region `region` was declared: its `if`, `for` or `match`, first token and
    /// last.
    pub fn region(&self, region: usize) -> Option<(&std::path::Path, (Span, Span))> {
        let (span, end) = *self.sites.region_spans.get(region)?;
        Some((self.sources.path(span), (span, end)))
    }

    /// Source buttons D9's migration must make explicitly bare. These facts
    /// come from lowering's admission check and merged rows, never source text.
    pub fn button_migrations(&self) -> Vec<(&std::path::Path, Span)> {
        self.sites
            .nodes
            .iter()
            .filter(|node| node.button.as_ref().is_some_and(|b| b.migrate))
            .map(|node| (self.sources.path(node.span), node.span))
            .collect()
    }

    /// The authored declaration of a resource, including lifted component instances.
    pub fn resource_source(&self, id: exact_plan::ResourcesId) -> Option<(&Path, Span)> {
        let span = self.sites.resources.get(id.0 as usize)?.span;
        Some((self.sources.path(span), span))
    }

    /// Where the plan's slot, derive, resource or action named `name` was declared.
    pub fn declared(&self, name: &str) -> Option<(&std::path::Path, Span)> {
        let d = self
            .sites
            .slots
            .iter()
            .chain(&self.sites.derives)
            .chain(&self.sites.resources)
            .chain(&self.sites.actions)
            .find(|d| d.name == name)?;
        Some((self.sources.path(d.span), d.span))
    }

    /// Resolve a bake refusal through the node the runner actually measured.
    /// Refusals without a node keep an absent file and zero source range.
    pub fn bake_error(&self, error: &BakeError) -> CompileError {
        let (id, message, site) = match error {
            BakeError::Lint { id, message, site } => (*id, message.clone(), *site),
            BakeError::Runner(_) => ("bake-runner", error.to_string(), None),
        };
        let node = site.and_then(|site| self.sites.nodes.get(site.0 as usize));
        let mut related = Vec::new();
        if let Some(node) = node {
            let mut instance = node.instance as usize;
            while let Some((parent, span)) = self.sites.instances[instance]
                .parent
                .zip(self.sites.instances[instance].span)
            {
                let call = &self.sites.instances[instance];
                related.push(RelatedLocation {
                    span,
                    file: Some(self.sources.path(span).to_path_buf()),
                    note: format!("`{}` is instantiated here", call.component),
                });
                instance = parent as usize;
            }
        }
        CompileError {
            pass: "bake",
            id: id.into(),
            message,
            span: node.map_or_else(Span::default, |node| node.span),
            file: node.map(|node| self.sources.path(node.span).into()),
            related: related.into_boxed_slice(),
        }
    }

    /// Authored uses and plan nodes by component, most nodes first. Inlined children
    /// contribute nodes to their enclosing component. A shared body counts once.
    pub fn component_costs(&self) -> Vec<(String, usize, usize)> {
        let mut costs: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
        for inst in self.sites.instances.iter().filter(|i| i.parent.is_some()) {
            costs.entry(inst.component.as_str()).or_default().0 += 1;
        }
        for node in &self.sites.nodes {
            let mut instance = node.instance as usize;
            let mut seen: Vec<&str> = Vec::new();
            while instance != 0 {
                let name = self.sites.instances[instance].component.as_str();
                if !seen.contains(&name) {
                    seen.push(name);
                    costs.entry(name).or_default().1 += 1;
                }
                match self.sites.instances[instance].parent {
                    Some(parent) => instance = parent as usize,
                    None => break,
                }
            }
        }
        let mut out: Vec<(String, usize, usize)> = costs
            .into_iter()
            .map(|(name, (uses, nodes))| (name.to_string(), uses, nodes))
            .collect();
        out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        out
    }

    /// Values, so the caller supplies the encoded bytes *after* baking.
    /// `nodes[site].bare_reason` is the first default-button refusal (LLP 1104
    /// D2). The agent can join it by plan digest and site, as it joins row
    /// origins, and render `bare: <reason>` in `layout`. Hosts need no new prop.
    pub fn json(&self, plan_bytes: &[u8]) -> String {
        // Serialize directly: no second tree of JSON objects proportional to
        // all nodes and repeated call chains on the edit-to-plan path.
        let mut out = Vec::with_capacity(self.sites.nodes.len() * 256);
        let mut lines = std::collections::HashMap::new();
        out.extend_from_slice(b"{\"digest\":");
        quote(&mut out, &plan_digest(plan_bytes));
        out.extend_from_slice(b",\"nodes\":[");
        let (mut walks, mut walk_index) = (
            Vec::<Vec<usize>>::new(),
            std::collections::HashMap::<Vec<usize>, usize>::new(),
        );
        // Each instance's copy, as `copies` keys one: its call-site chain (one call expanded twice is one copy).
        let mut copies = Vec::with_capacity(self.sites.instances.len());
        let mut copy_ids = std::collections::HashMap::<(Span, usize), usize>::new();
        for instance in &self.sites.instances {
            let id = instance.parent.zip(instance.span).map(|(p, span)| {
                let next = copy_ids.len() + 1;
                *copy_ids.entry((span, copies[p as usize])).or_insert(next)
            });
            copies.push(id.unwrap_or(0));
        }
        let (mut walk_steps, mut step_index) = (
            Vec::<Vec<u8>>::new(),
            std::collections::HashMap::<Vec<u8>, usize>::new(),
        );
        for (i, node) in self.sites.nodes.iter().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            out.push(b'{');
            self.at(&mut out, node.span);
            write!(
                out,
                ",\"end_line\":{},\"extent_col\":{}",
                node.end.line, node.end.end_col
            )
            .unwrap();
            out.extend_from_slice(b",\"component\":");
            quote(
                &mut out,
                &self.sites.instances[node.instance as usize].component,
            );
            // The part its element is named as (LLP 1139 D5).
            if let Some(part) = &node.part {
                out.extend_from_slice(b",\"part\":");
                quote(&mut out, part);
            }
            // The exported library component it is of (LLP 1139 D5).
            if let Some(identity) = &node.library {
                out.extend_from_slice(b",\"library\":");
                quote(&mut out, identity);
            }
            out.extend_from_slice(b",\"chain\":[");
            let mut instance = node.instance as usize;
            let mut first = true;
            while let Some((parent, span)) = self.sites.instances[instance]
                .parent
                .zip(self.sites.instances[instance].span)
            {
                if !first {
                    out.push(b',');
                }
                first = false;
                out.push(b'{');
                self.at(&mut out, span);
                out.extend_from_slice(b",\"component\":");
                quote(&mut out, &self.sites.instances[parent as usize].component);
                out.push(b'}');
                instance = parent as usize;
            }
            out.push(b']');
            // The chain as a page's walk up its tree meets it, where that differs: a slot's host is a step, a
            // component that only renders another none (stage 15 D3). Written once in `walks`, each node naming
            // its own by index (`walk`): the copies of a component share theirs.
            if let Some(steps) = node
                .component_def
                .is_none()
                .then(|| self.steps(i, &copies))
                .flatten()
            {
                // (Each step once in `walk_steps`, each walk a list of their indices: hosts and calls repeat.)
                let walk: Vec<usize> = steps
                    .into_iter()
                    .map(|(call, at, slot)| {
                        let mut step = Vec::new();
                        step.push(b'{');
                        self.at(
                            &mut step,
                            self.sites.instances[call as usize]
                                .span
                                .expect("walk step has a caller span"),
                        );
                        step.extend_from_slice(b",\"component\":");
                        quote(&mut step, &self.sites.instances[at as usize].component);
                        if slot {
                            step.extend_from_slice(b",\"slot\":true");
                        }
                        step.push(b'}');
                        let next = step_index.len();
                        *step_index.entry(step.clone()).or_insert_with(|| {
                            walk_steps.push(step);
                            next
                        })
                    })
                    .collect();
                let next = walk_index.len();
                let index = *walk_index.entry(walk.clone()).or_insert_with(|| {
                    walks.push(walk);
                    next
                });
                write!(out, ",\"walk\":{index}").unwrap();
            }
            if let Some(reason) = node.button.as_ref().and_then(|b| b.bare_reason.as_deref()) {
                out.extend_from_slice(b",\"bare_reason\":");
                quote(&mut out, reason);
            }
            out.extend_from_slice(b",\"bindings\":[");
            // Each row once: its base value's origin and place where a base row writes it
            // (none for a row only a state part writes, a press row among them), and each
            // state part that writes it, `:active`'s press paint and the looks' rows, keyed
            // by (row, state), never by row alone.
            let mut rows: Vec<(exact_kernel_style::StyleId, Option<&Origin>, Vec<&Origin>)> =
                Vec::new();
            for (row, origin) in &node.rows {
                match origin {
                    Origin::State { .. } => rows.push((*row, None, vec![origin])),
                    Origin::Folded { base, parts } => {
                        rows.push((*row, base.as_deref(), parts.iter().collect()))
                    }
                    _ => rows.push((*row, Some(origin), Vec::new())),
                }
            }
            for (row, origin) in node.looks.iter().flat_map(|(_, rows)| rows) {
                match rows.iter_mut().find(|(r, ..)| r == row) {
                    Some((.., states)) => states.push(origin),
                    None => rows.push((*row, None, vec![origin])),
                }
            }
            for (i, (row, base, states)) in rows.iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                out.extend_from_slice(b"{\"row\":");
                quote(&mut out, row.name());
                if let Some(origin) = base {
                    out.extend_from_slice(b",\"origin\":");
                    quote(&mut out, &origin.label());
                    self.written(&mut out, &mut lines, origin);
                }
                // Each state part's row: its state, origin and where it is written (LLP 1121 D8).
                for (i, part) in states.iter().enumerate() {
                    let Origin::State { of, state, span } = part else {
                        continue;
                    };
                    out.extend_from_slice(if i == 0 { b",\"states\":[" } else { b"," });
                    out.extend_from_slice(b"{\"state\":");
                    quote(&mut out, state);
                    out.extend_from_slice(b",\"origin\":");
                    quote(&mut out, &of.label());
                    // (A conditional class's part is either style's, as its
                    // base row is: it says nowhere.)
                    if !matches!(&**of, Origin::Class(label, _) if label.contains('/')) {
                        out.extend_from_slice(b",\"at\":{");
                        self.at(&mut out, *span);
                        out.push(b'}');
                    }
                    out.push(b'}');
                }
                if !states.is_empty() {
                    out.push(b']');
                }
                out.push(b'}');
            }
            out.extend_from_slice(b"]}");
        }
        // Each source as compiled (LLP 1122 D5): a reader checks a file it
        // joins against its digest, and fails closed on one that moved.
        out.extend_from_slice(b"],\"sources\":[");
        for (i, (path, digest)) in self.sources.digested().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"file\":");
            quote(&mut out, &path.to_string_lossy());
            out.extend_from_slice(b",\"sha256\":");
            quote(&mut out, digest);
            // Its components' identities' home (LLP 1121 D15): a param's full name,
            // `<home>#<component>.<param>`, from the file it is read in (LLP 1122).
            if let Some(home) = self.sources.home(i) {
                out.extend_from_slice(b",\"home\":");
                quote(&mut out, home);
            }
            out.push(b'}');
        }
        out.push(b']');
        if !walks.is_empty() {
            out.extend_from_slice(b",\"walk_steps\":[");
            out.extend_from_slice(&walk_steps.join(&b',')[..]);
            out.extend_from_slice(b"],\"walks\":[");
            for (k, walk) in walks.iter().enumerate() {
                if k != 0 {
                    out.push(b',');
                }
                let list: Vec<String> = walk.iter().map(usize::to_string).collect();
                write!(out, "[{}]", list.join(",")).unwrap();
            }
            out.push(b']');
        }
        self.write_declarations(&mut out, false)
            .expect("the full map retains the compiler's paths");
        if !self.sites.component_uses.is_empty() {
            out.extend_from_slice(b",\"component_uses\":[");
            for (i, &(span, _)) in self.sites.component_uses.iter().enumerate() {
                let end = self.end(span);
                if i != 0 {
                    out.push(b',');
                }
                out.push(b'{');
                self.at(&mut out, span);
                write!(
                    out,
                    ",\"end_line\":{},\"extent_col\":{}}}",
                    end.line, end.end_col
                )
                .unwrap();
            }
            out.push(b']');
        }
        out.push(b'}');
        String::from_utf8(out).expect("JSON serialization is UTF-8")
    }

    /// Only the declarations an engine's journal needs at open.
    pub fn declarations_json(&self) -> Result<String, String> {
        let mut out = vec![b'{'];
        self.write_declarations(&mut out, true)?;
        out.push(b'}');
        Ok(String::from_utf8(out).expect("JSON serialization is UTF-8"))
    }

    fn write_declarations(&self, out: &mut Vec<u8>, public: bool) -> Result<(), String> {
        let sections = [
            ("slots", &self.sites.slots),
            ("derives", &self.sites.derives),
            ("resources", &self.sites.resources),
            ("actions", &self.sites.actions),
        ];
        for (i, (kind, declarations)) in sections.into_iter().enumerate() {
            if !public || i != 0 {
                out.push(b',');
            }
            quote(out, kind);
            out.push(b':');
            self.declarations(out, declarations, public)?;
        }
        Ok(())
    }
}

fn quote(out: &mut Vec<u8>, value: &str) {
    serde_json::to_writer(out, value).expect("writing JSON into a Vec cannot fail");
}

/// A development location, with byte offsets and one-based printed positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevelopmentLocation {
    /// The source's public identity.
    pub path: String,
    /// Byte offsets of the declaration's first token and past its last.
    pub range: [u32; 2],
    /// Line and column of each end: `[line, col, end_line, end_col]`.
    pub position: [u32; 4],
}
/// Byte ranges for compiled uses, sharing one public path per source file.
#[derive(Default)]
pub struct ComponentLocations {
    paths: Vec<std::path::PathBuf>,
    ranges: Vec<UseLocation>,
}

type FileRange = (u32, [u32; 2]);

struct UseLocation {
    call: FileRange,
    enclosing: Option<Box<[FileRange]>>,
}

impl ComponentLocations {
    /// Read the public path and byte offsets of a compiled use.
    pub fn get(&self, id: exact_plan::ComponentUsesId) -> Option<(&Path, [u32; 2])> {
        let (file, range) = self.ranges.get(id.0 as usize)?.call;
        Some((&self.paths[file as usize], range))
    }

    /// The authored extent of each compiled use, in use order.
    pub fn calls(&self) -> impl Iterator<Item = (&Path, [u32; 2])> {
        self.ranges.iter().map(|use_site| {
            let (file, range) = use_site.call;
            (self.paths[file as usize].as_path(), range)
        })
    }

    /// The enclosing callers, innermost first, when the call has one authored expansion.
    pub fn enclosing(
        &self,
        id: exact_plan::ComponentUsesId,
    ) -> Option<impl Iterator<Item = (&Path, [u32; 2])>> {
        let enclosing = self.ranges.get(id.0 as usize)?.enclosing.as_deref()?;
        Some(
            enclosing
                .iter()
                .map(|&(file, range)| (self.paths[file as usize].as_path(), range)),
        )
    }
}

/// One lookup for source-backed and delivered development sessions.
pub struct DevelopmentTable {
    plan_digest: [u8; 32],
    entries: std::collections::BTreeMap<(u8, u64), DevelopmentLocation>,
    contract_revision: Option<String>,
}
const COMPONENT_USE_SITE: u8 = 8;
const CONTRACT_REVISION: u8 = 9;

impl DevelopmentTable {
    /// The plan identity validated when this table was read.
    pub fn plan_digest(&self) -> [u8; 32] {
        self.plan_digest
    }

    /// The location of plan node `id` (kind 0), write `id` (kind 1) or region `id` (kind 2).
    pub fn get(&self, kind: u8, id: u64) -> Option<&DevelopmentLocation> {
        self.entries.get(&(kind, id))
    }

    /// The Contract source revision captured by this development publication.
    pub fn contract_revision(&self) -> Option<&str> {
        self.contract_revision.as_deref()
    }

    /// Every node's authored site, in plan order.
    pub fn node_locations(&self) -> impl Iterator<Item = (u64, &DevelopmentLocation)> {
        self.entries
            .range((0, 0)..(1, 0))
            .map(|(&(_, id), location)| (id, location))
    }

    /// Where this use of a shared component body was authored.
    pub fn component_use(&self, id: exact_plan::ComponentUsesId) -> Option<&DevelopmentLocation> {
        self.get(COMPONENT_USE_SITE, id.0.into())
    }
    /// Nodes whose complete compiler extent contains this one-based source position.
    /// The smallest containing extent wins; an enclosing view is not the producer
    /// of a declaration's inner line. Expanded copies at that same extent all stay.
    pub fn nodes_at(&self, path: &str, line: u32, col: u32) -> Vec<(u64, &DevelopmentLocation)> {
        if line == 0 || col == 0 {
            return Vec::new();
        }
        let matches: Vec<_> = self
            .node_locations()
            .filter_map(|(id, site)| {
                let [first, left, last, right] = site.position;
                (site.path == path && (first, left) <= (line, col) && (line, col) < (last, right))
                    .then_some((id, site))
            })
            .collect();
        let width = matches.iter().map(|(_, s)| s.range[1] - s.range[0]).min();
        matches
            .into_iter()
            .filter(|(_, s)| Some(s.range[1] - s.range[0]) == width)
            .collect()
    }
}
pub(crate) fn public_path(path: &str) -> bool {
    let path = path.strip_prefix("exact:").unwrap_or(path);
    !path.is_empty()
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && p != "~")
}
impl SourceMap {
    /// Build XST version 1 with compiler-recorded public source identities.
    pub fn development_table(
        &self,
        plan: &[u8],
        _app: &std::path::Path,
    ) -> Result<Vec<u8>, String> {
        self.development_table_with_uses(plan, true)
    }

    /// Encode the ordinary development sites, optionally including the component call sites.
    pub fn development_table_with_uses(&self, plan: &[u8], uses: bool) -> Result<Vec<u8>, String> {
        self.encode_sites(plan, uses, true)
    }

    /// Encode declaration provenance for verification without caller or revision records.
    pub fn verification_table(&self, plan: &[u8]) -> Result<Vec<u8>, String> {
        self.encode_sites(plan, false, false)
    }

    fn encode_sites(&self, plan: &[u8], uses: bool, revision: bool) -> Result<Vec<u8>, String> {
        let mut out = b"XST\x01".to_vec();
        out.extend_from_slice(&Sha256::digest(plan));
        let nodes = (0..self.sites.nodes.len()).map(|id| (0, id as u64));
        let writes = self.sites.writes.iter().map(|(pc, _)| (1, *pc));
        let regions = (0..self.sites.region_spans.len()).map(|id| (2, id as u64));
        let count = if uses {
            self.sites.component_uses.len()
        } else {
            0
        };
        let uses = (0..count).map(|id| (COMPONENT_USE_SITE, id as u64));
        let styles = self.style_sites(plan)?;
        let mut line_starts = std::collections::HashMap::<u32, Vec<usize>>::new();
        let ordinary = nodes
            .chain(writes)
            .chain(regions)
            .chain(uses)
            .map(|(kind, id)| (kind, id, None));
        for (kind, id, style) in
            ordinary.chain(styles.into_iter().map(|(k, i, s, e)| (k, i, Some((s, e)))))
        {
            let (span, end) = if let Some(style) = style {
                style
            } else {
                match kind {
                    0 => self.node(id as usize),
                    1 => self.write(id),
                    COMPONENT_USE_SITE => {
                        self.component_use(exact_plan::ComponentUsesId(id as u32))
                    }
                    _ => self.region(id as usize),
                }
                .ok_or("development sites: missing source range; rebuild the mapped plan")?
                .1
            };
            let at = self.development_location(span, end, &mut line_starts)?;
            out.push(kind);
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(
                &u32::try_from(at.path.len())
                    .map_err(|_| "development sites: path too long")?
                    .to_le_bytes(),
            );
            out.extend_from_slice(at.path.as_bytes());
            for n in at.range.into_iter().chain(at.position) {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }
        if revision {
            let files = self
                .compiled_sources()
                .enumerate()
                .filter_map(|(i, (path, text))| {
                    if path.extension().is_none_or(|ext| ext != "contract")
                        || matches!(
                            self.sources.origins[i],
                            crate::Origin::Builtin | crate::Origin::Pinned(_)
                        )
                    {
                        return None;
                    }
                    Some((self.sources.home(i)?, text))
                });
            out.push(CONTRACT_REVISION);
            out.extend_from_slice(&contract_revision(files));
        }
        out.extend_from_slice(&Sha256::digest(&out));
        Ok(out)
    }
    /// Whether lowering enabled caller capture, even when the plan has no uses.
    pub fn captures_callers(&self) -> bool {
        self.sites.captures_callers()
    }

    /// The number of caller extents captured during lowering.
    pub fn component_use_count(&self) -> usize {
        self.sites.component_uses.len()
    }

    /// The total caller records in the inline expansion and compiled use tables.
    pub fn caller_record_count(&self) -> usize {
        self.component_use_count()
            + self
                .sites
                .instances
                .iter()
                .filter(|instance| instance.parent.is_some() && instance.span.is_some())
                .count()
    }

    /// Translate caller extents before the compiler's sources are dropped.
    pub fn component_locations(&self) -> Result<ComponentLocations, String> {
        let mut table = ComponentLocations::default();
        if self.sites.component_uses.is_empty() {
            return Ok(table);
        }
        let instances = &self.sites.instances;
        let mut expansions = std::collections::BTreeMap::new();
        let mut callers = std::collections::HashMap::new();
        for (index, instance) in instances.iter().enumerate() {
            if instance.parent.is_some() {
                callers
                    .entry(instance.component.as_str())
                    .and_modify(|caller| *caller = None)
                    .or_insert(Some(index as u32));
            }
            if let Some(span) = instance.span {
                expansions
                    .entry(span)
                    .and_modify(|parent| *parent = None)
                    .or_insert(instance.parent);
            }
        }
        let mut files = std::collections::HashMap::new();
        let mut lines = Default::default();
        let mut location = |span: Span, end: Span| -> Result<FileRange, String> {
            let file = match files.entry(span.source_id) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let path = self.public_name(span)?;
                    let index = table.paths.len() as u32;
                    table.paths.push(path.into());
                    *entry.insert(index)
                }
            };
            let range = self.source_range(span, end, &mut lines)?;
            Ok((file, range))
        };
        for &(span, _) in &self.sites.component_uses {
            let call = location(span, self.end(span))?;
            let enclosing = (|| {
                let mut parent = expansions.get(&span).copied().flatten()?;
                let mut enclosing = Vec::new();
                // Only the app root ends the chain. A shared body's root joins
                // its caller when exactly one instance mounts that component.
                while parent != 0 {
                    if enclosing.len() >= instances.len() {
                        return None;
                    }
                    let mut instance = &instances[parent as usize];
                    if instance.parent.is_none() {
                        let caller = callers
                            .get(instance.component.as_str())
                            .copied()
                            .flatten()?;
                        instance = &instances[caller as usize];
                    }
                    let span = instance.span?;
                    enclosing.push(location(span, self.end(span)).ok()?);
                    parent = instance.parent?;
                }
                Some(enclosing.into_boxed_slice())
            })();
            table.ranges.push(UseLocation { call, enclosing });
        }
        Ok(table)
    }

    fn public_name(&self, span: Span) -> Result<&str, String> {
        self.sources
            .home(span.source_id as usize)
            .filter(|p| public_path(p))
            .ok_or_else(|| {
                "development sites: source needs a public identity; name its package".into()
            })
    }

    fn development_location(
        &self,
        span: Span,
        end: Span,
        line_starts: &mut std::collections::HashMap<u32, Vec<usize>>,
    ) -> Result<DevelopmentLocation, String> {
        Ok(DevelopmentLocation {
            path: self.public_name(span)?.into(),
            range: self.source_range(span, end, line_starts)?,
            position: [span.line, span.col, end.line, end.end_col],
        })
    }

    fn source_range(
        &self,
        span: Span,
        end: Span,
        line_starts: &mut std::collections::HashMap<u32, Vec<usize>>,
    ) -> Result<[u32; 2], String> {
        let text = &self.sources.texts[span.source_id as usize];
        let starts = line_starts.entry(span.source_id).or_insert_with(|| {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        });
        let offset = |line: u32, col: u32| -> Result<u32, String> {
            let start = starts
                .get(
                    line.checked_sub(1)
                        .ok_or("development sites: invalid line")? as usize,
                )
                .ok_or("development sites: invalid line")?;
            let at = start
                .checked_add(
                    col.checked_sub(1)
                        .ok_or("development sites: invalid column")? as usize,
                )
                .filter(|at| *at <= text.len())
                .ok_or("development sites: invalid offset")?;
            u32::try_from(at).map_err(|_| "development sites: source exceeds u32 offsets".into())
        };
        Ok([offset(span.line, span.col)?, offset(end.line, end.end_col)?])
    }

    /// Validate before lookup; the reader needs neither a compiler nor source files.
    #[inline(never)]
    pub fn read_development_table(bytes: &[u8], plan: &[u8]) -> Result<DevelopmentTable, String> {
        let invalid = "development sites: corrupt table; rebuild the development bundle";
        if bytes.len() < 68 || &bytes[..4] != b"XST\x01" {
            return Err(invalid.into());
        }
        let plan_digest: [u8; 32] = bytes[4..36].try_into().map_err(|_| invalid)?;
        if plan_digest[..] != Sha256::digest(plan)[..] {
            return Err(
                "development sites: plan digest mismatch; rebuild the development bundle".into(),
            );
        }
        let (mut input, checksum) = bytes.split_at(bytes.len() - 32);
        if Sha256::digest(input)[..] != *checksum {
            return Err(invalid.into());
        }
        input = &input[36..];
        let mut entries = std::collections::BTreeMap::new();
        fn take<'a>(input: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
            let out = input.get(..n)?;
            *input = &input[n..];
            Some(out)
        }
        let read = |input: &mut &[u8]| -> Option<((u8, u64), DevelopmentLocation)> {
            let kind = take(input, 1)?[0];
            let id = u64::from_le_bytes(take(input, 8)?.try_into().ok()?);
            let len = u32::from_le_bytes(take(input, 4)?.try_into().ok()?) as usize;
            let path = std::str::from_utf8(take(input, len)?).ok()?.to_owned();
            let mut n = [0; 6];
            for value in &mut n {
                *value = u32::from_le_bytes(take(input, 4)?.try_into().ok()?);
            }
            if kind > COMPONENT_USE_SITE
                || !public_path(&path)
                || n[0] > n[1]
                || n[2..].contains(&0)
                || (n[2], n[3]) > (n[4], n[5])
            {
                return None;
            }
            Some((
                (kind, id),
                DevelopmentLocation {
                    path,
                    range: [n[0], n[1]],
                    position: [n[2], n[3], n[4], n[5]],
                },
            ))
        };
        let mut contract_revision = None;
        while let Some(&kind) = input.first() {
            if kind == CONTRACT_REVISION {
                let revision = input[1..].try_into().map_err(|_| invalid)?;
                contract_revision = Some(contract_revision_label(revision));
                break;
            }
            let (key, site) = read(&mut input).ok_or(invalid)?;
            if entries.insert(key, site).is_some() {
                return Err(invalid.into());
            }
        }
        Ok(DevelopmentTable {
            plan_digest,
            entries,
            contract_revision,
        })
    }
}

#[cfg(test)]
#[path = "map_tests.rs"]
mod portable_tests;
