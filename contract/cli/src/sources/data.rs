//! The declarations needed by TypeScript imports and package views. Data
//! imports retain their module rows for admission (LLP 1133 D6 rule 1);
//! a view's rows are retained only if the expanded root places that view.
//! The TypeScript walk matches the bake's `usedPackages`
//! (`js/bake/src/typescript.mjs`).

use super::{Loader, Package};
#[cfg(feature = "ts-imports")]
use crate::resolve::lexical;
use crate::resolve::{resolve_view_in, resolve_within_in, Origin, Resolved};
use contract_syntax::Span;
#[cfg(feature = "ts-imports")]
use oxc_ast::ast::{
    ExportAllDeclaration, ExportFromDeclaration, Expression, ImportDeclaration,
    ImportDeclarationSpecifier, ImportExpression,
};
#[cfg(feature = "ts-imports")]
use oxc_ast_visit::{walk, Visit};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

impl Loader<'_, '_> {
    /// Reserve data calls before implicit module declarations take their names.
    pub(super) fn data_sources_from(
        &self,
        summaries: &[contract_syntax::scope::FileRefSummary],
    ) -> BTreeSet<String> {
        summaries
            .iter()
            .enumerate()
            .flat_map(|(index, summary)| {
                summary
                    .sources
                    .iter()
                    .filter(move |name| !self.names_module(index, name))
                    .cloned()
            })
            .collect()
    }

    pub(super) fn names_module(&self, index: usize, name: &str) -> bool {
        let unit = &self.units[index];
        unit.file.modules.iter().any(|m| m.name == name)
            || unit
                .file
                .uses
                .iter()
                .zip(&unit.targets)
                .any(|(u, &target)| {
                    u.names
                        .iter()
                        .any(|n| n.local() == name && self.names_module(target, &n.name))
                })
    }

    /// Load the declaration of each package `app.ts` reaches an import of,
    /// and mark the names imported by the primary data module.
    pub(super) fn load_data_packages(
        &mut self,
        module: &Path,
    ) -> Result<(), Vec<crate::CompileError>> {
        let directory = module.parent().unwrap_or(self.app_root);
        let names = imported(module, directory, &mut self.sources.fetch_grants)?;
        self.load_packages(names)
    }

    /// LLP 1172.014 E7. Resolve these roots before name allocation so
    /// multiple packages can expose the same operation in an update.
    pub(super) fn link_locals(
        &mut self,
        manifest: &crate::Manifest,
    ) -> Result<(), Vec<crate::CompileError>> {
        self.sources
            .linked_locals
            .extend(manifest.linked_locals().map(str::to_owned));
        let roots = self
            .sources
            .linked_locals
            .iter()
            .map(|id| {
                (
                    (self.app_root.to_owned(), id.clone()),
                    ImportedNames {
                        all: true,
                        ..Default::default()
                    },
                )
            })
            .collect();
        self.load_packages(roots)
    }

    pub(super) fn load_implicit_packages(&mut self) -> Result<(), Vec<crate::CompileError>> {
        if self.sources.manifest.is_none() {
            let mut clipboard = false;
            if self
                .root_given
                .file_name()
                .is_some_and(|name| name == "app.contract")
            {
                if let Ok((manifest, bytes)) =
                    crate::Manifest::read_with_source_in(self.app_root, self.cx.policy.as_mut())
                {
                    self.link_locals(&manifest)?;
                    clipboard = crate::preflight::lists_package(&manifest, "@exact/clipboard");
                    self.sources.manifest = Some(manifest);
                    self.sources.manifest_bytes = bytes;
                }
                if let Some(module) = ts_file(&self.app_root.join("app")) {
                    self.load_data_packages(&module)?;
                }
            }
            let tags = self
                .units
                .iter()
                .flat_map(|u| contract_lower::module_tags(&u.file))
                .map(|(tag, _)| tag)
                .collect();
            self.load_view_packages(&tags)?;
            if clipboard {
                self.load_implicit_clipboard()?;
            }
        }
        Ok(())
    }

    pub(super) fn load_view_packages(
        &mut self,
        tags: &BTreeSet<String>,
    ) -> Result<(), Vec<crate::CompileError>> {
        if tags.is_empty()
            && !self
                .units
                .iter()
                .any(|unit| !contract_lower::module_tags(&unit.file).is_empty())
        {
            return Ok(());
        }
        let app = self.app_root;
        let bounded = self.declaration_files.boundary.is_some();
        let deps = crate::package_views::own_dependencies(app, self.cx.policy.as_mut(), bounded);
        if deps.is_empty() {
            return Ok(());
        }
        let mut selected = BTreeMap::new();
        let views = crate::package_views::declared_with(deps, |name| {
            let mut consulted = Vec::new();
            let resolved =
                resolve_view_in(self.cx.policy.as_mut(), name, app, &mut consulted, bounded);
            // Keep watch sentinels inside the app so installing a declared
            // dependency invalidates, while dropping manifests of unadmitted
            // non-Exact packages hoisted outside the app directory.
            let keep_in_app = |consulted: Vec<PathBuf>, out: &mut Vec<PathBuf>| {
                out.extend(consulted.into_iter().filter(|p| p.starts_with(app)));
            };
            let Ok(resolved) = resolved else {
                keep_in_app(consulted, &mut self.sources.consulted);
                return None;
            };
            let Origin::Package { root, .. } = &resolved.origin else {
                keep_in_app(consulted, &mut self.sources.consulted);
                return None;
            };
            if resolved.key.file_name() != Some(std::ffi::OsStr::new("exact.json")) {
                keep_in_app(consulted, &mut self.sources.consulted);
                return None;
            }
            let Ok(text) = self.declaration_files.read(&resolved, app) else {
                keep_in_app(consulted, &mut self.sources.consulted);
                return None;
            };
            let Ok(json) = serde_json::from_str(&text) else {
                keep_in_app(consulted, &mut self.sources.consulted);
                return None;
            };
            let declaration = (root.clone(), json);
            self.sources.consulted.extend(consulted);
            selected.insert(name.to_owned(), resolved);
            Some(declaration)
        });
        for (tag, view) in
            views.map_err(|e| vec![super::name_error(e.id, e.message, Span::default())])?
        {
            if let Some(prior) = self.sources.views.get(&tag) {
                return Err(vec![super::name_error(
                    "bake-view-twice",
                    format!(
                        "`{tag}` is declared by {} and {}",
                        prior.package, view.package
                    ),
                    Span::default(),
                )]);
            }
            self.sources.views.insert(tag, view);
        }
        let packages: BTreeSet<_> = self
            .sources
            .views
            .values()
            .filter(|view| tags.contains(&view.tag))
            .map(|view| view.package.clone())
            .collect();
        let mut selected_any = false;
        for name in packages {
            let Some(resolved) = selected.remove(&name) else {
                continue;
            };
            selected_any = true;
            let depth = self.active.len();
            let linked = if self
                .sources
                .origins
                .iter()
                .any(|origin| matches!(origin, Origin::Pinned(pkg) if pkg == &name))
            {
                Err(vec![super::name_error(
                    "contract-use-declaration",
                    format!("`{name}` selects both a pinned module and a view interface; use a single workspace declaration for the operations and view."),
                    Span::default(),
                )])
            } else {
                let step = crate::module_targets::PackageStep::view(&name);
                self.load_package(resolved, &name, None, step)
            };
            self.kept(depth, linked)?;
        }
        if selected_any {
            let manifest = app.join("package.json");
            if !self.sources.consulted.contains(&manifest) {
                self.sources.consulted.push(manifest);
            }
        }
        Ok(())
    }

    /// Each bare specifier resolves from the directory of the file importing it.
    fn load_packages(
        &mut self,
        names: BTreeMap<(PathBuf, String), ImportedNames>,
    ) -> Result<(), Vec<crate::CompileError>> {
        let app_root = self.app_root;
        for ((directory, name), imported) in names {
            let depth = self.active.len();
            let mut consulted = Vec::new();
            let resolved = match resolve_within_in(
                self.cx.policy.as_mut(),
                &name,
                &directory,
                &Origin::App,
                app_root,
                &mut consulted,
                self.declaration_files.boundary.is_some(),
            ) {
                Ok(resolved) => resolved,
                Err((id, message))
                    if name.starts_with("local/")
                        || matches!(
                            id,
                            "contract-use-standard-unavailable" | "contract-use-package-outside"
                        ) =>
                {
                    self.kept(
                        depth,
                        Err(vec![super::name_error(id, message, Span::at(1, 0, 0, 0))]),
                    )?;
                    continue;
                }
                // A package the importer's own manifest does not declare is
                // refused when an installation beyond it is an Exact
                // declaration; any other module is TypeScript's alone.
                Err((id @ "contract-use-package", message))
                    if resolve_within_in(
                        self.cx.policy.as_mut(),
                        &name,
                        &directory,
                        &Origin::App,
                        app_root,
                        &mut Vec::new(),
                        false,
                    )
                    .is_ok_and(|beyond| beyond.key.file_name() == Some("exact.json".as_ref())) =>
                {
                    self.kept(
                        depth,
                        Err(vec![super::name_error(id, message, Span::at(1, 0, 0, 0))]),
                    )?;
                    continue;
                }
                Err(_) => continue,
            };
            self.sources.consulted.extend(consulted);
            let within = crate::module_targets::relative_source_root(app_root, &directory)
                .map(|within| crate::module_targets::portable_path(&within))
                .unwrap_or_default();
            let step = crate::module_targets::PackageStep::data(&name, within);
            let linked = self.load_package(resolved, &name, Some(&imported), step);
            self.kept(depth, linked)?;
        }
        Ok(())
    }

    fn load_package(
        &mut self,
        resolved: Resolved,
        name: &str,
        imported: Option<&ImportedNames>,
        step: crate::module_targets::PackageStep,
    ) -> Result<(), Vec<crate::CompileError>> {
        let span = Span::at(1, 0, 0, 0);
        match &resolved.origin {
            Origin::Pinned(_) if imported.is_some() => (),
            Origin::Package {
                version,
                root,
                manifest,
                ..
            } if resolved.key.file_name().is_some_and(|f| f == "exact.json") => {
                let package = Package {
                    name: name.to_owned(),
                    version: version.clone(),
                    root: root.clone(),
                    manifest: manifest.clone(),
                };
                if !self.sources.packages.contains(&package) {
                    self.sources.packages.push(package);
                }
            }
            _ => return Ok(()),
        }
        let described = if self.sources.linked_locals.contains(name) {
            format!("`{name}`, which app.json links ahead of use")
        } else if imported.is_some() {
            format!("`{name}`, which the app's data code imports")
        } else {
            format!("`{name}`, which serves a view the app places")
        };
        let view = imported.is_none();
        let view_only = view && !self.cache.contains_key(&resolved.key);
        let unit = self.load_resolved(resolved, step, &described, span)?;
        // An imported group reaches each member it names.
        let declaration = imported.map(|_| {
            serde_json::from_str::<serde_json::Value>(&self.sources.texts[unit]).unwrap_or_default()
        });
        let names: BTreeSet<String> = imported
            .into_iter()
            .flat_map(|bindings| &bindings.names)
            .flat_map(|name| {
                let members = declaration
                    .as_ref()
                    .map(|declaration| crate::declaration::group_members(declaration, name));
                std::iter::once(name.clone()).chain(members.into_iter().flatten())
            })
            .collect();
        if name.starts_with("local/") {
            let file = &self.units[unit].file;
            if let Some(missing) = imported
                .into_iter()
                .flat_map(|bindings| &bindings.types)
                .find(|n| !file.shapes.iter().any(|s| s.name == **n))
            {
                return Err(vec![super::name_error(
                    "contract-use-unknown",
                    format!("{described}, exports no type named `{missing}`"),
                    span,
                )]);
            }
            let modules = &file.modules;
            if let Some(missing) = names
                .iter()
                .find(|n| !modules.iter().any(|m| m.declared == **n))
            {
                return Err(vec![super::name_error(
                    "contract-use-unknown",
                    format!("{described}, exports no value named `{missing}`"),
                    span,
                )]);
            }
        }
        let all = imported.is_some_and(|bindings| bindings.all);
        let linked = self.sources.linked_locals.contains(name);
        for module in &mut self.units[unit].file.modules {
            if linked || !name.starts_with("local/") || !module.declared.contains('.') {
                module.imported |= all || names.contains(&module.declared);
            }
            module.view_only |= view_only;
        }
        Ok(())
    }
}

/// The package names TypeScript reached from `app.ts` through relative
/// imports, by importing directory and name. App-owned type imports load
/// the schema so their declarations can be checked without a provider.
#[cfg(feature = "ts-imports")]
fn imported(
    module: &Path,
    app: &Path,
    grants: &mut Option<Box<crate::grants::FetchGrants>>,
) -> Result<BTreeMap<(PathBuf, String), ImportedNames>, Vec<crate::CompileError>> {
    let mut names = BTreeMap::<_, ImportedNames>::new();
    let mut seen = BTreeSet::new();
    let mut next = vec![module.to_path_buf()];
    while let Some(file) = next.pop() {
        if !seen.insert(file.clone()) || file.components().any(|c| c.as_os_str() == "node_modules")
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let dir = file.parent().unwrap_or(app);
        let imports = imports(&file, &text, |program| {
            if file == module && file.ends_with("app.ts") {
                *grants = crate::grants::FetchGrants::read(program, &text);
            }
        });
        for (spec, bindings) in imports {
            if spec.starts_with('.') {
                next.extend(ts_file(&lexical(&dir.join(&spec))));
            } else if !spec.starts_with("exact:") && !spec.starts_with("node:") {
                let package = names.entry((dir.to_path_buf(), spec)).or_default();
                package.all |= bindings.all;
                package.names.extend(bindings.names);
                package.types.extend(bindings.types);
            }
        }
    }
    Ok(names)
}

#[cfg(not(feature = "ts-imports"))]
fn imported(
    module: &Path,
    _app: &Path,
    _grants: &mut Option<Box<crate::grants::FetchGrants>>,
) -> Result<BTreeMap<(PathBuf, String), ImportedNames>, Vec<crate::CompileError>> {
    match std::fs::metadata(module) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        _ => {
            let mut error = super::name_error(
                "contract-ts-imports-disabled",
                format!(
                    "{}: cannot inspect TypeScript data module imports without `contract`'s `ts-imports` feature; rebuild `contract` with default features",
                    module.display()
                ),
                Span::default(),
            );
            error.file = Some(module.to_path_buf().into());
            Err(vec![error])
        }
    }
}

/// The file an import of `base` names, as the bake finds it: as written,
/// with a TypeScript or JavaScript extension, as a directory's index, or a
/// `.js` or `.mjs` name for the `.ts` or `.tsx` file it is emitted from.
fn ts_file(base: &Path) -> Option<PathBuf> {
    let text = base.to_string_lossy();
    let mut candidates: Vec<String> = [
        "",
        ".ts",
        ".tsx",
        ".mts",
        ".js",
        ".mjs",
        "/index.ts",
        "/index.js",
    ]
    .iter()
    .map(|e| format!("{text}{e}"))
    .collect();
    let stem = text
        .strip_suffix(".mjs")
        .or_else(|| text.strip_suffix(".js"));
    candidates.extend(
        stem.into_iter()
            .flat_map(|s| [format!("{s}.ts"), format!("{s}.tsx")]),
    );
    candidates
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

/// Runtime imports are expression and module nodes. TypeScript import types
/// use separate AST nodes, including when nested in a type query.
#[derive(Default)]
struct ImportedNames {
    all: bool,
    names: BTreeSet<String>,
    types: BTreeSet<String>,
}

#[cfg(feature = "ts-imports")]
#[derive(Default)]
struct Imports(Vec<(String, ImportedNames)>);

#[cfg(feature = "ts-imports")]
fn literal_string(literal: &oxc_ast::ast::StringLiteral<'_>) -> String {
    literal
        .value
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| literal.value.display().to_string())
}

#[cfg(feature = "ts-imports")]
impl Imports {
    fn namespace(&mut self, source: String) {
        self.0.push((
            source,
            ImportedNames {
                all: true,
                ..Default::default()
            },
        ));
    }
}

#[cfg(feature = "ts-imports")]
impl<'a> Visit<'a> for Imports {
    fn visit_import_expression(&mut self, node: &ImportExpression<'a>) {
        if let Expression::StringLiteral(source) = &node.source {
            self.namespace(literal_string(source));
        }
        walk::walk_import_expression(self, node);
    }

    fn visit_import_declaration(&mut self, node: &ImportDeclaration<'a>) {
        let source = literal_string(&node.source);
        let local = source.starts_with("local/");
        let type_only = node.import_kind.is_type();
        if type_only && !local {
            return;
        }
        let mut bindings = ImportedNames::default();
        for specifier in node.specifiers.iter().flatten() {
            let (name, ty) = match specifier {
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(_) => {
                    bindings.all = !type_only;
                    continue;
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(_) => {
                    ("default".into(), type_only)
                }
                ImportDeclarationSpecifier::ImportSpecifier(row) => (
                    row.imported.name().to_string(),
                    type_only || row.import_kind.is_type(),
                ),
            };
            if ty {
                bindings.types.insert(name);
            } else {
                bindings.names.insert(name);
            }
        }
        if local
            || bindings.all
            || !bindings.names.is_empty()
            || node.specifiers.as_ref().is_none_or(|rows| rows.is_empty())
        {
            self.0.push((source, bindings));
        }
    }

    fn visit_export_from_declaration(&mut self, node: &ExportFromDeclaration<'a>) {
        let source = literal_string(&node.source);
        let local = source.starts_with("local/");
        if node.export_kind.is_type() && !local {
            return;
        }
        let mut bindings = ImportedNames::default();
        for row in &node.specifiers {
            let name = row.local.name().to_string();
            if node.export_kind.is_type() || row.export_kind.is_type() {
                bindings.types.insert(name);
            } else {
                bindings.names.insert(name);
            }
        }
        if local || !bindings.names.is_empty() || node.specifiers.is_empty() {
            self.0.push((source, bindings));
        }
    }

    fn visit_export_all_declaration(&mut self, node: &ExportAllDeclaration<'a>) {
        let source = literal_string(&node.source);
        if !node.export_kind.is_type() {
            self.namespace(source);
        } else if source.starts_with("local/") {
            self.0.push((source, ImportedNames::default()));
        }
    }
}

#[cfg(feature = "ts-imports")]
fn imports(
    file: &Path,
    code: &str,
    inspect: impl FnOnce(&oxc_ast::ast::Program<'_>),
) -> Vec<(String, ImportedNames)> {
    let source =
        oxc_span::SourceType::from_path(file).unwrap_or_else(|_| oxc_span::SourceType::ts());
    let arena = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&arena, code, source).parse();
    inspect(&parsed.program);
    let mut imports = Imports::default();
    imports.visit_program(&parsed.program);
    imports.0
}

#[cfg(all(test, not(feature = "ts-imports")))]
mod disabled_tests {
    #[test]
    fn typescript_data_module_refuses_when_ts_imports_is_disabled() {
        let dir = (0u64..)
            .find_map(|n| {
                let candidate = std::env::temp_dir().join(format!(
                    "exact-ts-imports-disabled-{}-{n}",
                    std::process::id()
                ));
                match std::fs::create_dir(&candidate) {
                    Ok(()) => Some(candidate),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                    Err(error) => panic!("create temp dir {}: {error}", candidate.display()),
                }
            })
            .unwrap();
        let source = dir.join("app.contract");
        std::fs::write(&source, "component App\n  view\n    text \"Hello\"\n").unwrap();
        std::fs::write(dir.join("app.ts"), "export const data = {};\n").unwrap();
        let result = crate::compile_path_mapped(&source);
        std::fs::remove_dir_all(&dir).unwrap();
        let error = result.err().unwrap();
        assert_eq!(error.id, "contract-ts-imports-disabled", "{error}");
        assert!(error.message.contains("ts-imports"), "{error}");
    }
}

#[cfg(all(test, feature = "ts-imports"))]
mod tests {
    use super::*;

    fn specifiers(code: &str) -> Vec<String> {
        imports(Path::new("app.ts"), code, |_| {})
            .into_iter()
            .map(|(spec, _)| spec)
            .collect()
    }

    #[test]
    fn imports_are_read_as_the_bake_reads_them() {
        let code = "import { a } from '@exact/notifications';\n\
             import type { B } from '@exact/clipboard';\n\
             import { type C } from \"zod/v4\";\n\
             export * from './local.js';\n\
             export type { D } from 'types-only';\n\
             import './side';\n\
             const later = await import(\"lazy-pkg\");\n\
             // import { d } from 'commented';\n\
             /* import { e } from 'blocked'; */\n\
             const url = 'https://example.com'; import x from 'after-url';\n\
             import type from 'named-type';\n\
             import { \"a-b\" as ab } from 'string-name';\n\
             const meta = import.meta.url;\n";
        assert_eq!(
            specifiers(code),
            [
                "@exact/notifications",
                "./local.js",
                "./side",
                "lazy-pkg",
                "after-url",
                "named-type",
                "string-name"
            ]
        );
    }

    /// A string, template or regular expression is no code: what it holds
    /// neither imports nor hides an import (ECMA-262 §12).
    #[test]
    fn a_string_or_a_comment_neither_adds_nor_drops_an_import() {
        let read = specifiers;
        assert_eq!(
            read("const note = \"/*\";\nimport { rows } from \"@exact/ledger\";\nconst end = \"*/\";\n"),
            ["@exact/ledger"]
        );
        assert_eq!(
            read("const hint = 'import { takePhoto } from \"@exact/camera\"';\nconst u = \"a//b\"; import { x } from \"@exact/real\";\n"),
            ["@exact/real"]
        );
        assert_eq!(
            read("const t = `import \"tpl\" ${await import('inside')} ${{ a: 1 }.a}`;\nimport y from 'after-template';\n"),
            ["inside", "after-template"]
        );
        assert_eq!(
            read("const r = /import \"rx\"|'/g; const q = a / b / c;\nimport z from 'after-regex';\n"),
            ["after-regex"]
        );
        assert_eq!(
            read("// a plain list, not the exact-camera view\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            read("const s = \"\\\r\nimport { open } from '@exact/hid'\";\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            read("\u{feff}// notes\u{2028}import\u{a0}{ open } from \"@exact/hid\";\n"),
            ["@exact/hid"]
        );
    }
}
