//! Load the entry and the files its `use` and `members` declarations resolve to.

use super::{name_error, CompileCx, File, Kind, Loader, Refused, Sources, Unit};
use crate::resolve::Resolved;
use crate::CompileError;
use contract_syntax::Span;
use std::path::Path;

pub(super) fn read_units<'a, 'b>(
    cx: &'a mut CompileCx<'b>,
    path: &Path,
    src: &str,
    app_root: &'a Path,
) -> Loader<'a, 'b> {
    let root_key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let mut loader = Loader::new(cx, app_root, path, path.to_path_buf(), src, &root_key);
    loader.keep_going = true;
    let _ = loader.load_source(&root_key, src, 0);
    loader
}

/// Keep declaration names and follow the imports that resolve even when
/// another import still needs a manual migration.
pub(crate) fn migration_components(
    cx: &mut CompileCx<'_>,
    entry: &Path,
    root: &Path,
) -> Option<(impl Iterator<Item = contract_syntax::Component>, Sources)> {
    let source = super::read_entry_source(cx, root, entry).ok()?;
    let mut loader = read_units(cx, entry, &source.text, root);
    if loader.prepare_members().is_ok() {
        loader.splice_members();
    }
    let components = loader.units.into_iter().flat_map(|u| u.file.components);
    Some((components, loader.sources))
}

/// Continue past syntax refusals to check what parsed. The returned
/// program is for checking only. `refused` records the missing parts.
pub(crate) fn load_partial_in(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    app_root: &Path,
    refused: &mut Refused,
) -> Result<(File, Sources), Vec<CompileError>> {
    let (file, sources) = load_partial_with_sources(cx, path, src, app_root, refused);
    file.map(|file| (file, sources))
}

/// Keep the source revisions behind diagnostics even if loading refused a file.
pub(crate) fn load_partial_with_sources(
    cx: &mut CompileCx<'_>,
    path: &Path,
    src: &str,
    app_root: &Path,
    refused: &mut Refused,
) -> (Result<File, Vec<CompileError>>, Sources) {
    #[cfg(test)]
    super::LOADS.with(|loads| loads.set(loads.get() + 1));
    let root_key = path.canonicalize().unwrap_or_else(|_| {
        let parent = crate::entry_parent(path)
            .ok()
            .unwrap_or_else(|| app_root.to_path_buf());
        path.file_name()
            .map(|name| parent.join(name))
            .unwrap_or(parent)
    });
    let mut loader = Loader::new(cx, app_root, path, path.to_path_buf(), src, &root_key);
    let authored = loader.load_source(&root_key, src, 0);
    let loaded = loader.finish(path, authored);
    loader.observe_paths();
    *refused = std::mem::take(&mut loader.refused);
    (loaded, loader.sources)
}

impl Sources {
    pub(crate) fn entry_name<'a>(&'a self, kind: Kind, name: &'a str) -> &'a str {
        self.entry_names
            .get(&(kind, name.to_owned()))
            .map_or(name, String::as_str)
    }
}

impl Loader<'_, '_> {
    /// The unit of the file `resolved` names, loaded and linked unless an
    /// earlier line loaded it. `described` is the line as a refusal names
    /// it, and `span` where it is written.
    pub(super) fn load_resolved(
        &mut self,
        resolved: Resolved,
        step: crate::module_targets::PackageStep,
        described: &str,
        span: Span,
    ) -> Result<usize, Vec<CompileError>> {
        let key = resolved.key.clone();
        if self.active.contains(&key) {
            return Err(vec![name_error(
                "contract-use-cycle",
                format!("{described} returns to a file already being loaded"),
                span,
            )]);
        }
        if let Some(&used) = self.cache.get(&key) {
            if self.sources.origins[used] != resolved.origin
                && [&self.sources.origins[used], &resolved.origin].iter().any(
                    |o| matches!(o, crate::resolve::Origin::Pinned(id) if id.starts_with("local/")),
                )
            {
                return Err(vec![name_error(
                    "contract-use-local",
                    format!("{described}: import app-owned modules by their `local/<slug>` name"),
                    span,
                )]);
            }
            return Ok(used);
        }
        let is_declaration = key.file_name().is_some_and(|f| f == "exact.json")
            || matches!(resolved.origin, crate::resolve::Origin::Pinned(_));
        let used_src = match resolved.builtin {
            Some(text) => Ok(std::sync::Arc::<str>::from(text)),
            None if is_declaration => self.declaration_files.read(&resolved, self.app_root),
            None => match self.cx.held_contract_text(&key) {
                Some(text) => Ok(text.into()),
                None => resolved
                    .read_in(self.cx.policy.as_mut(), self.app_root)
                    .map(Into::into),
            },
        }
        .map_err(|error| {
            let public = super::home(&key, &resolved.origin, self.app_root)
                .filter(|name| crate::map::public_path(name));
            let source = public.as_deref().unwrap_or("the resolved source");
            let error = name_error(
                "contract-use-unreadable",
                format!("{described}: {source}: {error}"),
                span,
            );
            vec![super::unreadable_target(error, public)]
        })?;
        let used = self.sources.paths.len();
        if self.declaration_files.boundary.is_some() {
            self.package_paths
                .insert(used, (span.source_id as usize, step));
        }
        self.sources.paths.push(key.clone());
        self.sources.origins.push(resolved.origin.clone());
        self.sources.digests.push(digest(&used_src));
        self.sources.texts.push(used_src.clone());
        self.active.push(key.clone());
        if is_declaration {
            // A package's module declaration (LLP 1133.001), whose
            // `use`s name its implementations' files.
            let crate::declaration::Declaration {
                file,
                requirements,
                implementations,
            } = crate::declaration::read(
                &key,
                &used_src,
                used as u32,
                &resolved.origin,
                &mut self.sources.consulted,
                &mut self.declaration_files,
            )
            .map_err(|refusal| match refusal {
                crate::declaration::Refusal::AtUse(message) => {
                    let message =
                        public_declaration(message, &key, &resolved.origin, self.app_root);
                    vec![name_error(
                        "contract-use-declaration",
                        format!("{described}: {message}"),
                        span,
                    )]
                }
                crate::declaration::Refusal::AtDeclaration(errors)
                    if self.keep_going && self.declaration_files.boundary.is_some() =>
                {
                    self.declaration_diagnostics.extend(errors);
                    Vec::new()
                }
                crate::declaration::Refusal::AtDeclaration(errors) => errors
                    .into_iter()
                    .map(crate::PreflightDiagnostic::compile_error)
                    .collect(),
            })?;
            // One package declares a member of a name (LLP 1133.014 D10 item 1).
            let member = |m: &contract_syntax::ModuleDecl| {
                let sub: serde_json::Value =
                    serde_json::from_str(&m.substitute).unwrap_or_default();
                Some((sub["memberOf"].as_str()?.to_owned(), m.declared.clone()))
            };
            for m in &file.modules {
                let Some(ours) = member(m) else { continue };
                let twice = (self.units.iter().flat_map(|u| &u.file.modules))
                    .find(|o| o.package != m.package && member(o).as_ref() == Some(&ours));
                if let Some(other) = twice {
                    return Err(vec![name_error(
                        "module-member-twice",
                        format!(
                            "{described}: `{}` on `{}` is declared by both {} and {}; an app binds one",
                            ours.1, ours.0, other.package, m.package
                        ),
                        span,
                    )]);
                }
            }
            self.package_metadata.insert(used, requirements);
            if !implementations.is_empty() {
                self.sources.endorsed.insert(used, implementations);
            }
            self.units.push(Unit {
                file,
                summary: None,
                targets: Vec::new(),
                parts: Vec::new(),
            });
            self.link(&key, used)?;
        } else {
            self.load_source(&key, &used_src, used as u32)?;
        }
        self.active.pop();
        self.cache.insert(key, used);
        Ok(used)
    }

    pub(super) fn package_path(&self, mut unit: usize) -> Vec<crate::module_targets::PackageStep> {
        let mut path = Vec::new();
        while let Some((parent, step)) = self.package_paths.get(&unit) {
            path.push(step.clone());
            unit = *parent;
        }
        path.reverse();
        path
    }
}

// Lowering selects the first component in this merged list.
pub(super) fn take_components(files: &mut [File]) -> Vec<contract_syntax::Component> {
    files
        .iter_mut()
        .flat_map(|file| std::mem::take(&mut file.components))
        .collect()
}

pub(super) fn digest(text: &str) -> String {
    crate::plan_digest(text.as_bytes())
}

/// A declaration's refusal, naming its files by public paths: a linked package's directory is
/// where this machine keeps it, and the refusal is reported against the importing file.
fn public_declaration(
    message: String,
    key: &std::path::Path,
    origin: &crate::resolve::Origin,
    app_root: &std::path::Path,
) -> String {
    let (dir, public) = match origin {
        crate::resolve::Origin::Package { name, root, .. } => (root.as_path(), name.clone()),
        _ => (
            key,
            super::home(key, origin, app_root)
                .filter(|name| crate::map::public_path(name))
                .unwrap_or_else(|| "the module declaration".into()),
        ),
    };
    message.replace(dir.to_string_lossy().as_ref(), &public)
}

#[test]
fn entry_loading_keeps_the_manifest_and_its_source_together() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let root = root.canonicalize().unwrap();
    let path = root.join("app.contract");
    let source = std::fs::read_to_string(&path).unwrap();
    let (_, sources) = super::load(&path, &source, &root).unwrap();
    let (expected, bytes) = crate::Manifest::read_with_source(&root).unwrap();
    assert!(!bytes.is_empty());
    assert_eq!(sources.manifest.unwrap().json, expected.json);
    assert_eq!(sources.manifest_bytes, bytes);
}
