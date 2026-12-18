use crate::{bundle_error, BuildError, BuildRequest};
use exact_js_admit::GrantedCapabilities;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, CallExpression, Declaration, ExportAllDeclaration, ExportFromDeclaration, Expression,
    ImportDeclaration, ImportDeclarationSpecifier, ImportExpression, Statement, StringLiteral,
    TSImportEqualsDeclaration, TSImportType, TSModuleReference, TSType,
};
use oxc_ast_visit::{walk, Visit};
use oxc_parser::Parser;
use oxc_span::SourceType;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug)]
pub(super) struct Snapshot {
    dir: tempfile::TempDir,
    pub(super) work: CheckerWork,
}

#[derive(Debug, Default)]
pub(super) struct CheckerWork {
    pub(super) allow_ts_extensions: bool,
    pub(super) env_reads: BTreeSet<String>,
    pub(super) mounts: SourceMounts,
    bytes: u64,
    expands_types: bool,
}

impl CheckerWork {
    pub(super) fn account(&mut self, bytes: usize) {
        self.bytes = self.bytes.saturating_add(bytes as u64);
    }

    pub(super) fn small(&self, declarations: usize, harness: usize) -> bool {
        !self.expands_types
            && self
                .bytes
                .saturating_add(declarations as u64)
                .saturating_add(harness as u64)
                <= 128 * 1024
    }
}

impl Snapshot {
    pub(super) fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// Stage only the entry module, its transitively reachable modules and assets,
/// and the `package.json` metadata needed to resolve them (LLP 1184).
pub fn copy(req: &BuildRequest<'_>) -> Result<Snapshot, BuildError> {
    stage(req.app_dir, req.entry_file, req.dep_root, None, None)
}

/// Bind a whole package on the first probe. A missing subpath in a nearer
/// installation must never pull individual files from a different version.
#[derive(Default)]
pub(super) struct PackageRoots(BTreeMap<PathBuf, PathBuf>);

impl PackageRoots {
    fn package(rel: &Path) -> Option<PathBuf> {
        let mut parts = rel.strip_prefix("node_modules").ok()?.components();
        let Component::Normal(first) = parts.next()? else {
            return None;
        };
        let mut package = PathBuf::from(first);
        if first.to_string_lossy().starts_with('@') {
            let Component::Normal(name) = parts.next()? else {
                return None;
            };
            package.push(name);
        }
        Some(package)
    }

    fn select(&mut self, app: &Path, rel: &Path, probes: &mut Option<&mut BTreeSet<PathBuf>>) {
        let Some(package) = Self::package(rel) else {
            return;
        };
        if self.0.contains_key(&package) {
            return;
        }
        for ancestor in app.ancestors() {
            let modules = ancestor.join("node_modules");
            let candidate = modules.join(&package);
            if let Some(paths) = probes {
                paths.insert(candidate.clone());
            }
            if candidate.is_dir() {
                if let Ok(root) = modules.canonicalize() {
                    self.0.insert(package, root);
                }
                break;
            }
        }
    }

    pub(super) fn root(&self, rel: &Path) -> Option<&Path> {
        self.0.get(&Self::package(rel)?).map(PathBuf::as_path)
    }
}

pub(super) fn copy_hoisted(
    req: &BuildRequest<'_>,
    roots: &mut PackageRoots,
) -> Result<Snapshot, BuildError> {
    if req.dep_root.is_some() {
        return Err(bundle_error(
            "select either a dependency root or hoisted packages",
        ));
    }
    stage(req.app_dir, req.entry_file, None, Some(roots), None)
}

/// Files and candidates consulted by the resolver, including paths missing from a
/// broken graph. Keep those paths so installing a missing package can repair a build.
/// Only a build runs the checker and bundler or reports a staging refusal.
pub fn watch_hoisted_inputs(app: &Path, entry: &str) -> BTreeSet<PathBuf> {
    let mut paths = BTreeSet::new();
    let _ = stage(
        app,
        entry,
        None,
        Some(&mut PackageRoots::default()),
        Some(&mut paths),
    );
    paths
}

pub(super) fn dependency_directory(root: &Path) -> PathBuf {
    let modules = root.join("node_modules");
    if modules.is_dir() {
        modules
    } else {
        root.to_owned()
    }
}

pub(super) fn stage(
    app: &Path,
    entry: &str,
    deps: Option<&Path>,
    roots: Option<&mut PackageRoots>,
    mut probes: Option<&mut BTreeSet<PathBuf>>,
) -> Result<Snapshot, BuildError> {
    let stage = tempfile::tempdir()?;
    let app = app.canonicalize()?;
    let dep_root = deps
        .map(|root| dependency_directory(root).canonicalize())
        .transpose()?;

    let mounts = SourceMounts::load(&app, probes.as_deref_mut())?;
    let mut stager = Stager {
        app,
        dep_root,
        roots,
        stage: stage.path().to_path_buf(),
        staged: BTreeSet::new(),
        locals: BTreeMap::new(),
        work: CheckerWork {
            mounts,
            ..Default::default()
        },
        queue: VecDeque::new(),
        probes,
    };

    let entry_rel = normalize_relative(Path::new(entry))
        .ok_or_else(|| bundle_error(format!("input {:?} is outside the staged sources", entry)))?;
    if is_reserved_top_level(&entry_rel) || !stager.is_existing_file(&entry_rel) {
        return Err(bundle_error(format!(
            "input {:?} is outside the staged sources",
            entry
        )));
    }
    stager.stage_app_package_jsons(&entry_rel)?;
    stager.enqueue_file(&entry_rel)?;
    stager.drain()?;
    for (id, runtime) in &stager.locals {
        if let Some(paths) = &mut stager.probes {
            paths
                .extend(exact_module_schema::local::inputs(&stager.app, id).map_err(bundle_error)?);
        }
        crate::local::stage(&stager.app, &stager.stage, id, *runtime)?;
    }
    Ok(Snapshot {
        dir: stage,
        work: stager.work,
    })
}

struct Stager<'a> {
    app: PathBuf,
    dep_root: Option<PathBuf>,
    roots: Option<&'a mut PackageRoots>,
    stage: PathBuf,
    staged: BTreeSet<PathBuf>,
    locals: BTreeMap<String, bool>,
    work: CheckerWork,
    queue: VecDeque<(PathBuf, ModuleRefs)>,
    probes: Option<&'a mut BTreeSet<PathBuf>>,
}

impl Stager<'_> {
    fn source_location(&self, rel: &Path) -> Option<(PathBuf, &Path)> {
        let mut comps = rel.components();
        let first = comps.next()?;
        if first.as_os_str() == "node_modules" {
            if let Some(roots) = &self.roots {
                let root = roots.root(rel)?;
                return Some((root.join(comps.as_path()), root));
            }
            if let Some(dep_root) = &self.dep_root {
                return Some((dep_root.join(comps.as_path()), dep_root.as_path()));
            }
        }
        if is_reserved_top_level(rel) {
            return None;
        }
        if let Some(mounted) = self.work.mounts.resolve(rel) {
            return Some(mounted);
        }
        Some((self.app.join(rel), self.app.as_path()))
    }

    fn probe(&mut self, rel: &Path) -> Option<PathBuf> {
        if let Some(roots) = &mut self.roots {
            roots.select(&self.app, rel, &mut self.probes);
        }
        let (src, _) = self.source_location(rel)?;
        if let Some(paths) = &mut self.probes {
            paths.insert(src.clone());
        }
        Some(src)
    }

    /// Check whether `rel` is a file (or a symlink that does not target a directory).
    fn is_existing_file(&mut self, rel: &Path) -> bool {
        let Some(src) = self.probe(rel) else {
            return false;
        };
        match fs::metadata(&src) {
            Ok(meta) => meta.file_type().is_file(),
            Err(_) => fs::symlink_metadata(&src).is_ok_and(|meta| meta.file_type().is_symlink()),
        }
    }

    fn is_existing_dir(&mut self, rel: &Path) -> bool {
        let Some(src) = self.probe(rel) else {
            return false;
        };
        fs::metadata(&src).is_ok_and(|meta| meta.file_type().is_dir())
    }

    fn stage_app_package_jsons(&mut self, entry_rel: &Path) -> Result<(), BuildError> {
        let mut dir = entry_rel.parent();
        loop {
            let pkg = match dir {
                Some(d) if !d.as_os_str().is_empty() => d.join("package.json"),
                _ => PathBuf::from("package.json"),
            };
            if self.is_existing_file(&pkg) {
                self.stage_file_raw(&pkg)?;
            }
            match dir.and_then(Path::parent) {
                Some(parent) if Some(parent) != dir => dir = Some(parent),
                _ => break,
            }
        }
        Ok(())
    }

    fn enqueue_file(&mut self, rel: &Path) -> Result<(), BuildError> {
        let Some(rel) = normalize_relative(rel) else {
            return Ok(());
        };
        if !self.staged.insert(rel.clone()) {
            return Ok(());
        }
        if let Some(refs) = self.stage_file(&rel)? {
            self.queue.push_back((rel, refs));
        }
        Ok(())
    }

    fn stage_file_raw(&mut self, rel: &Path) -> Result<(), BuildError> {
        let Some(rel) = normalize_relative(rel) else {
            return Ok(());
        };
        if !self.staged.insert(rel.clone()) {
            return Ok(());
        }
        let _ = self.stage_file(&rel)?;
        Ok(())
    }

    /// Stage one file into `self.stage`, enforcing source-root containment and
    /// stripping input `sourceMappingURL` directives on JS/TS sources.
    /// Queue only the references, so resolving a module never reopens its staged copy.
    fn stage_file(&mut self, rel: &Path) -> Result<Option<ModuleRefs>, BuildError> {
        let Some((source, root)) = self.source_location(rel) else {
            return Err(bundle_error(format!(
                "input {:?} is outside the staged sources",
                rel.display()
            )));
        };
        let canonical = source.canonicalize()?;
        if !canonical.starts_with(root) {
            return Err(bundle_error(format!(
                "input {} escapes its source root or forms a cycle",
                source.display()
            )));
        }
        let ty = fs::metadata(&canonical)?.file_type();
        if !ty.is_file() {
            return Err(bundle_error(format!(
                "input {} must be a regular file or directory",
                source.display()
            )));
        }
        let dest = self.stage.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Ok(source_type) = SourceType::from_path(&dest) {
            let text = fs::read_to_string(&canonical)?;
            let (cleaned, refs) = scan_module(text, source_type)?;
            fs::write(&dest, &cleaned)?;
            self.work.account(cleaned.len());
            self.work.expands_types |= refs.expands_types;
            Ok(Some(refs))
        } else {
            let copied = fs::copy(&canonical, &dest)?;
            self.work.bytes = self.work.bytes.saturating_add(copied);
            Ok(None)
        }
    }

    fn drain(&mut self) -> Result<(), BuildError> {
        while let Some((rel, refs)) = self.queue.pop_front() {
            if !rel.starts_with("node_modules") {
                self.work.env_reads.extend(refs.env_reads);
            }
            let dir = rel.parent().unwrap_or_else(|| Path::new(""));
            for path_ref in refs.reference_paths {
                self.resolve_relative(dir, &path_ref)?;
            }
            for types_pkg in refs.reference_types {
                self.resolve_bare_specifier(dir, &types_pkg, true)?;
            }
            for spec in refs.specifiers {
                if spec.is_empty()
                    || spec.starts_with("node:")
                    || spec.starts_with("exact:")
                    || spec.starts_with("data:")
                    || spec.starts_with("http:")
                    || spec.starts_with("https:")
                {
                    continue;
                }
                if spec.starts_with("local/") {
                    let runtime = refs.runtime_locals.contains(&spec);
                    *self.locals.entry(spec).or_default() |= runtime;
                } else if spec.starts_with('.') {
                    self.resolve_relative(dir, &spec)?;
                } else if spec.starts_with('#') {
                    self.resolve_package_import(dir, &spec)?;
                } else if !spec.starts_with('/') {
                    self.resolve_bare_specifier(dir, &spec, false)?;
                }
            }
        }
        Ok(())
    }

    fn resolve_relative(&mut self, from_dir: &Path, spec: &str) -> Result<(), BuildError> {
        let spec = strip_query_and_fragment(spec);
        let Some(base) = normalize_relative(&from_dir.join(spec)) else {
            return Ok(());
        };
        if base == Path::new("app.contract") || base == Path::new("app.contract.d.ts") {
            return Ok(());
        }
        self.stage_enclosing_package_jsons(&base)?;
        self.stage_candidates_for_path(&base)?;
        Ok(())
    }

    fn stage_enclosing_package_jsons(&mut self, rel: &Path) -> Result<(), BuildError> {
        let mut cur = rel.parent();
        while let Some(dir) = cur {
            if dir.as_os_str().is_empty() {
                break;
            }
            let pkg = dir.join("package.json");
            if self.is_existing_file(&pkg) {
                self.stage_file_raw(&pkg)?;
            }
            cur = dir.parent();
        }
        Ok(())
    }

    fn stage_candidates_for_path(&mut self, base: &Path) -> Result<(), BuildError> {
        for candidate in module_file_candidates(base) {
            if self.is_existing_file(&candidate) {
                self.enqueue_file(&candidate)?;
            }
        }
        if self.is_existing_dir(base) {
            let pkg_json = base.join("package.json");
            if self.is_existing_file(&pkg_json) {
                self.stage_package_manifest_targets(base, &pkg_json, None)?;
            }
            for index in directory_index_candidates(base) {
                if self.is_existing_file(&index) {
                    self.enqueue_file(&index)?;
                }
            }
        }
        Ok(())
    }

    fn resolve_package_import(&mut self, from_dir: &Path, spec: &str) -> Result<(), BuildError> {
        let mut dir = Some(from_dir);
        while let Some(cur) = dir {
            let pkg_json = cur.join("package.json");
            if self.is_existing_file(&pkg_json) {
                self.stage_file_raw(&pkg_json)?;
                if let Some(json) = self.read_json(&pkg_json) {
                    if let Some(imports) = json.get("imports").and_then(Value::as_object) {
                        for target in collect_subpath_map_targets(imports, spec) {
                            if target.starts_with('.') {
                                self.resolve_relative(cur, &target)?;
                            } else {
                                self.resolve_bare_specifier(cur, &target, false)?;
                            }
                        }
                    }
                }
                break;
            }
            if cur.as_os_str().is_empty() {
                break;
            }
            dir = cur.parent();
        }
        Ok(())
    }

    fn resolve_bare_specifier(
        &mut self,
        from_dir: &Path,
        spec: &str,
        types_only: bool,
    ) -> Result<(), BuildError> {
        let spec = strip_query_and_fragment(spec);
        let (pkg_name, subpath) = split_package_specifier(spec);
        if pkg_name.is_empty() {
            return Ok(());
        }

        // Walk ancestor `node_modules` directories from `from_dir` up to stage root.
        let mut search_dirs = Vec::new();
        let mut cur = Some(from_dir);
        while let Some(dir) = cur {
            search_dirs.push(dir.to_path_buf());
            if dir.as_os_str().is_empty() {
                break;
            }
            cur = dir.parent();
        }

        for ancestor in &search_dirs {
            let pkg_dir = ancestor.join("node_modules").join(pkg_name);
            if self.is_existing_dir(&pkg_dir) {
                self.stage_package_entry(&pkg_dir, subpath)?;
                break;
            }
        }

        // Look up `@types/<mangled>` for type checking when a bare package is imported
        // or referenced via `/// <reference types="..." />`.
        let types_name = types_package_name(pkg_name);
        if types_only || !pkg_name.starts_with("@types/") {
            for ancestor in &search_dirs {
                let types_dir = ancestor
                    .join("node_modules")
                    .join("@types")
                    .join(&types_name);
                if self.is_existing_dir(&types_dir) {
                    self.stage_package_entry(&types_dir, subpath)?;
                    break;
                }
            }
        }
        Ok(())
    }

    fn stage_package_entry(
        &mut self,
        pkg_dir: &Path,
        subpath: Option<&str>,
    ) -> Result<(), BuildError> {
        let pkg_json = pkg_dir.join("package.json");
        let staged_manifest_targets = if self.is_existing_file(&pkg_json) {
            self.stage_package_manifest_targets(pkg_dir, &pkg_json, subpath)?
        } else {
            false
        };
        if !staged_manifest_targets {
            match subpath {
                Some(sub) => {
                    if let Some(target) = normalize_within_dir(pkg_dir, sub) {
                        self.stage_candidates_for_path(&target)?;
                    }
                }
                None => {
                    for index in directory_index_candidates(pkg_dir) {
                        if self.is_existing_file(&index) {
                            self.enqueue_file(&index)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn stage_package_manifest_targets(
        &mut self,
        pkg_dir: &Path,
        pkg_json: &Path,
        subpath: Option<&str>,
    ) -> Result<bool, BuildError> {
        self.stage_file_raw(pkg_json)?;
        let Some(json) = self.read_json(pkg_json) else {
            return Ok(false);
        };
        let mut targets = Vec::new();
        if let Some(exports) = json.get("exports") {
            let key = match subpath {
                Some(sub) => format!("./{sub}"),
                None => ".".to_owned(),
            };
            targets.extend(collect_exports_targets(exports, &key));
        }
        if subpath.is_none() {
            for field in ["module", "main", "types", "typings", "browser"] {
                match json.get(field) {
                    Some(Value::String(s)) => targets.push(s.clone()),
                    Some(Value::Object(map)) if field == "browser" => {
                        for val in map.values() {
                            if let Some(s) = val.as_str() {
                                targets.push(s.to_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(types_versions) = json.get("typesVersions") {
            targets.extend(collect_types_versions_targets(types_versions, subpath));
        }
        let mut staged_any = false;
        for target in targets {
            let cleaned = target.trim_start_matches("./");
            if cleaned.is_empty() || cleaned.contains('*') {
                continue;
            }
            if let Some(rel) = normalize_within_dir(pkg_dir, cleaned) {
                self.stage_candidates_for_path(&rel)?;
                staged_any = true;
            }
        }
        Ok(staged_any)
    }

    fn read_json(&self, rel: &Path) -> Option<Value> {
        let dest = self.stage.join(rel);
        let text = fs::read_to_string(dest).ok()?;
        serde_json::from_str(&text).ok()
    }
}

fn is_reserved_top_level(rel: &Path) -> bool {
    let Some(first) = rel.components().next() else {
        return true;
    };
    let display = first.as_os_str().to_string_lossy();
    matches!(
        &*display,
        "app.contract.d.ts" | "tsconfig.json" | "meta.json" | ".git"
    ) || display.starts_with("__exact_")
        || display.starts_with("app.bundle.")
}

fn normalize_within_dir(dir: &Path, sub: &str) -> Option<PathBuf> {
    let dir_norm = normalize_relative(dir)?;
    let sub_norm = normalize_relative(Path::new(sub))?;
    let joined = dir_norm.join(sub_norm);
    joined.starts_with(&dir_norm).then_some(joined)
}

/// Keep the same mapping for staging and diagnostics even if app.json changes mid-build.
#[derive(Debug, Default)]
pub(super) struct SourceMounts(BTreeMap<String, PathBuf>);

impl SourceMounts {
    fn load(app: &Path, mut probes: Option<&mut BTreeSet<PathBuf>>) -> Result<Self, BuildError> {
        let manifest = app.join("app.json");
        if let Some(paths) = &mut probes {
            paths.insert(manifest.clone());
        }
        let bytes = match fs::read(manifest) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(bundle_error(format!("cannot read app.json: {e}"))),
        };
        let json: Value = serde_json::from_slice(&bytes)
            .map_err(|e| bundle_error(format!("repair app.json: {e}")))?;
        let Some(sources) = json.pointer("/typescript/sources") else {
            return Ok(Self::default());
        };
        let entries = sources.as_object().ok_or_else(|| {
            bundle_error("app.json typescript.sources must map names to directories")
        })?;
        let mut mounts = BTreeMap::new();
        for (alias, target) in entries {
            let name = Path::new(alias);
            if name.file_name() != Some(name.as_os_str())
                || is_reserved_top_level(name)
                || alias == "node_modules"
            {
                return Err(bundle_error(format!(
                    "replace {alias:?} in app.json typescript.sources with a single unreserved directory name"
                )));
            }
            let invalid = || {
                bundle_error(format!(
                    "app.json typescript.sources.{alias} must name a directory"
                ))
            };
            let rel = target
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(invalid)?;
            let joined = app.join(rel);
            let root = match joined.canonicalize() {
                Ok(path) if path.is_dir() => path,
                // Watch the declared target even before the directory exists.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => normalize_lexically(&joined),
                _ => {
                    if let Some(paths) = probes {
                        paths.insert(normalize_lexically(&joined));
                    }
                    return Err(invalid());
                }
            };
            mounts.insert(alias.clone(), root);
        }
        Ok(Self(mounts))
    }

    pub(super) fn resolve(&self, rel: &Path) -> Option<(PathBuf, &Path)> {
        let mut parts = rel.components();
        let root = self.0.get(parts.next()?.as_os_str().to_str()?)?;
        Some((root.join(parts.as_path()), root))
    }
}

fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn normalize_relative(path: &Path) -> Option<PathBuf> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => parts.push(part),
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut out = PathBuf::new();
    for part in parts {
        out.push(part);
    }
    Some(out)
}

fn strip_query_and_fragment(spec: &str) -> &str {
    let spec = spec.split('#').next().unwrap_or(spec);
    spec.split('?').next().unwrap_or(spec)
}

fn split_package_specifier(spec: &str) -> (&str, Option<&str>) {
    if spec.starts_with('@') {
        let mut parts = spec.splitn(3, '/');
        let Some(scope) = parts.next() else {
            return ("", None);
        };
        let Some(name) = parts.next() else {
            return ("", None);
        };
        let pkg_len = scope.len() + 1 + name.len();
        let pkg = &spec[..pkg_len];
        let sub = parts.next().filter(|s| !s.is_empty());
        (pkg, sub)
    } else {
        match spec.split_once('/') {
            Some((pkg, sub)) if !sub.is_empty() => (pkg, Some(sub)),
            Some((pkg, _)) => (pkg, None),
            None => (spec, None),
        }
    }
}

fn types_package_name(pkg_name: &str) -> String {
    if let Some(rest) = pkg_name.strip_prefix('@') {
        rest.replace('/', "__")
    } else {
        pkg_name.to_owned()
    }
}

const SOURCE_EXTENSIONS: &[&str] = &[
    ".ts", ".tsx", ".mts", ".cts", ".d.ts", ".d.mts", ".d.cts", ".js", ".jsx", ".mjs", ".cjs",
    ".json",
];

fn module_file_candidates(base: &Path) -> Vec<PathBuf> {
    let mut out = vec![base.to_path_buf()];
    let raw = base.to_string_lossy();
    for ext in SOURCE_EXTENSIONS {
        out.push(PathBuf::from(format!("{raw}{ext}")));
    }
    // TypeScript ESM extension substitution: `./foo.js` -> `./foo.ts`, `./foo.tsx`, `./foo.d.ts`,
    // `./foo.mjs` -> `./foo.mts`/`./foo.d.mts`, `./foo.cjs` -> `./foo.cts`/`./foo.d.cts`.
    for (from, replacements) in [
        (".js", &[".ts", ".tsx", ".d.ts"][..]),
        (".jsx", &[".tsx", ".ts", ".d.ts"][..]),
        (".mjs", &[".mts", ".d.mts", ".d.ts"][..]),
        (".cjs", &[".cts", ".d.cts", ".d.ts"][..]),
        (".d.ts", &[".js", ".mjs", ".cjs"][..]),
        (".d.mts", &[".mjs"][..]),
        (".d.cts", &[".cjs"][..]),
    ] {
        if let Some(stem) = raw.strip_suffix(from) {
            for ext in replacements {
                out.push(PathBuf::from(format!("{stem}{ext}")));
            }
        }
    }
    out
}

fn directory_index_candidates(dir: &Path) -> Vec<PathBuf> {
    [
        "index.ts",
        "index.tsx",
        "index.mts",
        "index.cts",
        "index.d.ts",
        "index.d.mts",
        "index.d.cts",
        "index.js",
        "index.jsx",
        "index.mjs",
        "index.cjs",
    ]
    .into_iter()
    .map(|name| dir.join(name))
    .collect()
}

fn collect_exports_targets(exports: &Value, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    match exports {
        Value::String(s) if key == "." => out.push(s.clone()),
        Value::Array(items) if key == "." => {
            for item in items {
                collect_condition_targets(item, &mut out);
            }
        }
        Value::Object(map) => {
            if map.keys().any(|k| k.starts_with('.')) {
                return collect_subpath_map_targets(map, key);
            }
            if key == "." {
                collect_condition_targets(exports, &mut out);
            }
        }
        _ => {}
    }
    out
}

fn collect_subpath_map_targets(map: &serde_json::Map<String, Value>, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(exact) = map.get(key) {
        collect_condition_targets(exact, &mut out);
    }
    // Match wildcard subpath patterns like `"./*"`, `"./sub/*.js"`, or `"#*"`.
    for (pattern, val) in map {
        let Some((prefix, suffix)) = pattern.split_once('*') else {
            continue;
        };
        if let Some(matched) = key
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
        {
            let mut raw = Vec::new();
            collect_condition_targets(val, &mut raw);
            for target in raw {
                out.push(target.replace('*', matched));
            }
        }
    }
    out
}

fn collect_condition_targets(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => {
            for item in items {
                collect_condition_targets(item, out);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                collect_condition_targets(val, out);
            }
        }
        _ => {}
    }
}

fn collect_types_versions_targets(types_versions: &Value, subpath: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(versions) = types_versions.as_object() else {
        return out;
    };
    let lookup = subpath.unwrap_or("*");
    for mapping in versions.values() {
        let Some(map) = mapping.as_object() else {
            continue;
        };
        for (pattern, targets) in map {
            let Some(arr) = targets.as_array() else {
                continue;
            };
            if pattern == lookup {
                for target in arr.iter().filter_map(Value::as_str) {
                    out.push(target.to_owned());
                }
            } else if let Some((prefix, suffix)) = pattern.split_once('*') {
                if let Some(sub) = subpath {
                    if let Some(matched) = sub
                        .strip_prefix(prefix)
                        .and_then(|rest| rest.strip_suffix(suffix))
                    {
                        for target in arr.iter().filter_map(Value::as_str) {
                            out.push(target.replace('*', matched));
                        }
                    }
                }
            }
        }
    }
    out
}

#[derive(Default)]
struct ModuleRefs {
    expands_types: bool,
    env_reads: BTreeSet<String>,
    specifiers: Vec<String>,
    runtime_locals: BTreeSet<String>,
    reference_paths: Vec<String>,
    reference_types: Vec<String>,
}

fn literal_string(literal: &StringLiteral<'_>) -> String {
    literal
        .value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| literal.value.display().to_string())
}

impl<'a> Visit<'a> for ModuleRefs {
    fn visit_ts_type(&mut self, it: &TSType<'a>) {
        // A few lines can expand to a large type graph. Leave scheduling
        // and collection to the checker for these forms, even in dependencies.
        self.expands_types |= matches!(
            it,
            TSType::TSConditionalType(_)
                | TSType::TSMappedType(_)
                | TSType::TSTemplateLiteralType(_)
                | TSType::TSUnionType(_)
                | TSType::TSIntersectionType(_)
        );
        walk::walk_ts_type(self, it);
    }

    fn visit_static_member_expression(&mut self, it: &oxc_ast::ast::StaticMemberExpression<'a>) {
        if let Expression::StaticMemberExpression(env) = &it.object {
            if env.property.name == "env" && matches!(env.object, Expression::ImportMeta(_)) {
                self.env_reads.insert(it.property.name.to_string());
                return;
            }
        }
        if it.property.name == "env" && matches!(it.object, Expression::ImportMeta(_)) {
            // A bare env object cannot be replaced by a public literal.
            self.env_reads.insert(String::new());
        }
        walk::walk_static_member_expression(self, it);
    }

    fn visit_import_declaration(&mut self, it: &ImportDeclaration<'a>) {
        let id = literal_string(&it.source);
        if id.starts_with("local/") && !it.import_kind.is_type() &&
            it.specifiers.iter().flatten().any(|s| !matches!(s,ImportDeclarationSpecifier::ImportSpecifier(row) if row.import_kind.is_type())) {
            self.runtime_locals.insert(id.clone());
        }
        self.specifiers.push(id);
    }

    fn visit_export_from_declaration(&mut self, it: &ExportFromDeclaration<'a>) {
        let id = literal_string(&it.source);
        if id.starts_with("local/")
            && !it.export_kind.is_type()
            && it.specifiers.iter().any(|s| !s.export_kind.is_type())
        {
            self.runtime_locals.insert(id.clone());
        }
        self.specifiers.push(id);
    }

    fn visit_export_all_declaration(&mut self, it: &ExportAllDeclaration<'a>) {
        let id = literal_string(&it.source);
        if id.starts_with("local/") && !it.export_kind.is_type() {
            self.runtime_locals.insert(id.clone());
        }
        self.specifiers.push(id);
    }

    fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
        if let Expression::StringLiteral(source) = &it.source {
            self.specifiers.push(literal_string(source));
        }
        walk::walk_import_expression(self, it);
    }

    fn visit_ts_import_type(&mut self, it: &TSImportType<'a>) {
        self.specifiers.push(literal_string(&it.source));
        walk::walk_ts_import_type(self, it);
    }

    fn visit_ts_import_equals_declaration(&mut self, it: &TSImportEqualsDeclaration<'a>) {
        if let TSModuleReference::ExternalModuleReference(ext) = &it.module_reference {
            self.specifiers.push(literal_string(&ext.expression));
        }
        walk::walk_ts_import_equals_declaration(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Expression::Identifier(callee) = &it.callee {
            if callee.name == "require" {
                if let Some(Argument::StringLiteral(source)) = it.arguments.first() {
                    self.specifiers.push(literal_string(source));
                }
            }
        }
        walk::walk_call_expression(self, it);
    }
}

fn scan_module(mut text: String, ty: SourceType) -> Result<(String, ModuleRefs), BuildError> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, &text, ty).parse();
    let strip_map = text.contains("sourceMappingURL");
    if strip_map && !parsed.diagnostics.is_empty() {
        return Err(bundle_error(
            "cannot identify source map comments in invalid module syntax",
        ));
    }
    let mut markers = Vec::new();
    let mut refs = ModuleRefs::default();
    refs.visit_program(&parsed.program);
    for comment in &parsed.program.comments {
        let span = comment.content_span();
        let content = span.source_text(&text).trim_start();
        if strip_map
            && content
                .strip_prefix(['#', '@'])
                .is_some_and(|s| s.trim_start().starts_with("sourceMappingURL"))
        {
            markers.push(span.end as usize - content.len());
        }
        let Some(rest) = content.strip_prefix('/') else {
            continue;
        };
        let rest = rest.trim();
        let Some(inner) = rest.strip_prefix("<reference") else {
            continue;
        };
        if let Some(path) = extract_xml_attr(inner, "path") {
            refs.reference_paths.push(path.to_owned());
        }
        if let Some(types) = extract_xml_attr(inner, "types") {
            refs.reference_types.push(types.to_owned());
        }
    }
    // Erasing one comment marker preserves offsets and all other references.
    for at in markers {
        text.replace_range(at..at + 1, " ");
    }
    Ok((text, refs))
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(idx) = rest.find(attr) {
        let before_ok = idx == 0 || rest.as_bytes()[idx - 1].is_ascii_whitespace();
        rest = &rest[idx + attr.len()..];
        if !before_ok {
            continue;
        }
        let after = rest.trim_start();
        let Some(after) = after.strip_prefix('=') else {
            continue;
        };
        let after = after.trim_start();
        let quote = after.as_bytes().first().copied()?;
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        let body = &after[1..];
        let end = body.find(quote as char)?;
        return Some(&body[..end]);
    }
    None
}

pub fn input(stage: &Path, path: &str) -> Result<PathBuf, BuildError> {
    let relative = Path::new(path);
    let joined = stage.join(relative);
    if relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
        && joined.is_file()
    {
        return Ok(joined);
    }
    Err(bundle_error(format!(
        "input {path:?} is outside the staged sources"
    )))
}

/// Esbuild composes input source maps when emitting its own. Disable just the
/// comment directive in the snapshot so the output map describes immediate inputs.
/// The app's grant record is metadata. Keep its local value available to app
/// code while removing it from the named source exports.
pub fn entry_source(
    path: &Path,
    text: &str,
    mut grants: GrantedCapabilities,
) -> Result<(String, GrantedCapabilities), BuildError> {
    let arena = Allocator::default();
    let ty = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&arena, text, ty).parse();
    for stmt in &parsed.program.body {
        let Statement::ExportDeclaration(export) = stmt else {
            continue;
        };
        let Declaration::VariableDeclaration(var) = &export.declaration else {
            continue;
        };
        if !var
            .declarations
            .iter()
            .any(|d| d.id.get_identifier_name().is_some_and(|id| id == "grants"))
        {
            continue;
        }
        let literal = match var.declarations.as_slice() {
            [d] if var.kind.is_const() => match &d.init {
                Some(Expression::StringLiteral(s)) => s.value.as_str(),
                Some(Expression::TemplateLiteral(t)) if t.expressions.is_empty() => t
                    .quasis
                    .first()
                    .and_then(|q| q.value.cooked.as_ref())
                    .and_then(|s| s.as_str()),
                _ => None,
            },
            _ => None,
        }
        .ok_or_else(|| {
            BuildError::new(
                "contract-ts-grants",
                "declare grants as a standalone export const grants = '…'",
            )
        })?;
        for line in literal.lines().map(str::trim) {
            match line {
                "clock" => grants.clock = true,
                "timers" => grants.timers = true,
                "crypto.random" => grants.crypto_random = true,
                _ => {}
            }
        }
        let start = export.span.start as usize;
        let mut source = text.to_owned();
        source.replace_range(start..start + "export".len(), "      ");
        return Ok((source, grants));
    }
    Ok((text.to_owned(), grants))
}
