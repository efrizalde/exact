//! Plain browser ESM carrier for general `app.ts` modules (`LLP 1208` D1/D5, `P9`).
//!
//! Parses `app.ts` with `oxc_parser`, checks static purity and declared exports, strips TypeScript
//! type syntax to valid browser ESM, emits content-addressed modules, and wires
//! opt-in transactional resource evaluation with 0 B cost
//! for plans that do not carry an ESM `app.ts` module.
use crate::{plan::Plan, resource::quote};
use exact_plan::{ResourcesRow, TypeKind, TypesId};
use oxc_ast::{ast, AstKind};
use oxc_span::{GetSpan, SourceType};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MAX_ESM_BYTES: usize = 256 * 1024;

const FORBIDDEN_GLOBALS: &[&str] = &[
    "__exactNativeCall",
    "Date",
    "localStorage",
    "sessionStorage",
    "indexedDB",
    "fetch",
    "XMLHttpRequest",
    "WebSocket",
    "EventSource",
    "navigator",
    "window",
    "document",
    "location",
    "history",
    "performance",
    "crypto",
    "eval",
    "Function",
    "setTimeout",
    "setInterval",
    "requestAnimationFrame",
    "queueMicrotask",
    "Worker",
    "SharedWorker",
    "BroadcastChannel",
    "process",
    "Bun",
    "Deno",
    "require",
    "globalThis",
    "self",
    "top",
    "parent",
    "frames",
];

#[derive(Clone, Default)]
pub(crate) struct AppModule {
    /// Emitted asset path (e.g. `"assets/app.<hash12>.mjs"`) when an ESM carrier is active.
    pub(crate) asset_path: String,
    /// Local names backed by app.ts or a typed package operation.
    pub(crate) exports: BTreeSet<String>,
    assets: BTreeMap<String, Vec<u8>>,
    pub(crate) local_imports: bool,
}

const APP_SOURCES: &str = "exact-app-modules/index.mjs";

impl AppModule {
    pub(super) fn owned(names: Vec<String>) -> Self {
        Self {
            asset_path: APP_SOURCES.into(),
            exports: names.into_iter().collect(),
            ..Self::default()
        }
    }

    pub(crate) fn has_owned_sources(&self) -> bool {
        self.asset_path == APP_SOURCES
    }

    pub(crate) fn attach(mut self, plan: &mut Plan, assets: &mut BTreeMap<String, Vec<u8>>) {
        self.exports
            .extend(plan.facts.modules.data_operations(plan));
        assets.append(&mut self.assets);
        plan.facts.app_module = self;
    }

    pub(crate) fn enabled(&self) -> bool {
        !self.asset_path.is_empty() || !self.exports.is_empty()
    }

    pub(crate) fn has_source(&self, name: &str) -> bool {
        self.exports.contains(name)
    }
}

/// True when `row` is answered by the bundled browser ESM `app.ts` carrier.
pub(crate) fn resource(plan: &Plan, row: &ResourcesRow) -> bool {
    plan.facts.app_module.enabled() && plan.facts.app_module.has_source(plan.str(row.source))
}

/// True when this plan needs the ESM dispatcher.
pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.facts.app_module.enabled()
}

pub(super) fn read_module(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_ESM_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("cannot read {name}: {e}"))?;
    if bytes.len() > MAX_ESM_BYTES {
        return Err(format!("{name} exceeds {} KiB limit", MAX_ESM_BYTES / 1024));
    }
    Ok(bytes)
}

pub(crate) type Inputs = BTreeMap<String, Vec<u8>>;

fn relative_module(
    root: &Path,
    parent: &Path,
    name: &str,
    resolve: &mut crate::ResolveInput,
) -> Result<PathBuf, String> {
    if !(name.starts_with("./") || name.starts_with("../")) {
        return Err(format!(
            "app.ts needs a relative named TypeScript import for {name:?}"
        ));
    }
    let extension = Path::new(name).extension().and_then(|v| v.to_str());
    let mut file = parent.join(name);
    let index = if extension == Some("ts") {
        None
    } else {
        let index = file.join("index.ts");
        file.as_mut_os_string().push(".ts");
        Some(index)
    };
    let mut invalid = false;
    for candidate in std::iter::once(file).chain(index) {
        let Ok(path) = resolve(&candidate) else {
            continue;
        };
        if path.starts_with(root) && path.is_file() {
            return Ok(path);
        }
        invalid = true;
    }
    Err(if invalid {
        format!("TypeScript module {name:?} must be a file inside the app directory")
    } else if matches!(extension, None | Some("ts")) {
        format!("missing TypeScript module {name:?}")
    } else {
        format!("expected a .ts module for {name:?}")
    })
}

/// Link native ESM imports by module index. Hashing the linked group allows
/// shared and cyclic imports to retain their ordinary browser module identity.
pub(crate) fn prepare(
    root: &Path,
    entry: &Path,
    entry_bytes: Vec<u8>,
    required_exports: &[String],
    plan: &exact_plan::Plan,
    resolve: &mut crate::ResolveInput,
) -> Result<(Inputs, AppModule), String> {
    let mut files = vec![entry.to_owned()];
    let mut indices = BTreeMap::from([(entry.to_owned(), 0usize)]);
    let mut entry_bytes = Some(entry_bytes);
    let mut inputs = Inputs::new();
    let mut modules = Vec::new();
    let mut local = false;
    let mut required = vec![(0, required_exports.to_vec())];
    // Finish the runtime graph first. A file reached both ways still gets one ESM index.
    let mut types = BTreeSet::new();
    while let Some(file) = files
        .get(modules.len())
        .cloned()
        .or_else(|| types.pop_first())
    {
        let name = file
            .strip_prefix(root)
            .map_err(|_| "module is outside the app")?
            .to_str()
            .ok_or("TypeScript module paths must be UTF-8")?
            .replace('\\', "/");
        let type_only = modules.len() == files.len();
        if type_only && inputs.contains_key(&name) {
            continue;
        }
        let bytes = match entry_bytes.take() {
            Some(bytes) => bytes,
            None => read_module(&file, &name)?,
        };
        let source =
            std::str::from_utf8(&bytes).map_err(|_| format!("{name} must be valid UTF-8"))?;
        let parent = file.parent().expect("canonical app file");
        let allocator = oxc_allocator::Allocator::default();
        let parsed = oxc_parser::Parser::new(&allocator, source, SourceType::ts()).parse();
        if let Some(error) = parsed.diagnostics.first() {
            return Err(format!("{name} failed to parse: {error}"));
        }
        let semantic = oxc_semantic::SemanticBuilder::new()
            .with_build_nodes(true)
            .build(&parsed.program)
            .semantic;
        // Linking consumes runtime imports. Only the checker needs the rest.
        let mut imports = parsed.module_record.requested_modules;
        let link = |specifier: &str, names: Vec<String>| {
            imports.remove(specifier);
            if specifier.starts_with("local/") {
                for name in names {
                    if !plan.modules.iter().any(|m| {
                        m.send && plan.str(m.package) == specifier && plan.str(m.declared) == name
                    }) {
                        return Err(format!("{specifier} has no selected operation {name}"));
                    }
                }
                local = true;
                return Ok(specifier.to_string());
            }
            let path = relative_module(root, parent, specifier, resolve)?;
            let index = *indices.entry(path.clone()).or_insert_with(|| {
                files.push(path);
                files.len() - 1
            });
            required.push((index, names));
            Ok(format!("./m{index}.mjs"))
        };
        if !type_only {
            let module = transpile_and_admit(&semantic, link).map_err(|reason| {
                if modules.is_empty() {
                    reason
                } else {
                    format!("{name}: {reason}")
                }
            })?;
            modules.push(module);
        }
        // Inline import("./file").Type has no static module request.
        let inline = semantic
            .nodes()
            .iter()
            .filter_map(|node| match node.kind() {
                AstKind::TSImportType(t) => t.source.value.as_str(),
                _ => None,
            });
        for specifier in imports.keys().map(|s| s.as_str()).chain(inline) {
            if specifier.starts_with("./") || specifier.starts_with("../") {
                types.insert(relative_module(root, parent, specifier, resolve)?);
            }
        }
        inputs.insert(name, bytes);
    }
    let grouped = !local && required.len() > 1;
    for (index, names) in required {
        for name in names {
            if !modules[index].1.contains(&name) {
                return Err(format!(
                    "{} does not export `{name}`",
                    files[index].strip_prefix(root).unwrap().display()
                ));
            }
        }
    }
    if local {
        use exact_js_ts_build::{bundle_local_esm, BuildMode, BuildRequest};
        let req = BuildRequest {
            app_dir: root,
            entry_file: super::MODULE,
            contract_dts: &contract::typescript(plan)?,
            expected_sources: required_exports,
            dep_root: None,
            grants: Default::default(),
            mode: BuildMode::Release,
        };
        let linked = modules
            .iter()
            .map(|(js, _)| js.as_str())
            .collect::<Vec<_>>();
        let bundle = bundle_local_esm(&req, &linked).map_err(|e| e.to_string())?;
        modules.truncate(1);
        modules[0].0 = bundle;
    }
    let mut digest = Sha256::new();
    for (js, _) in &modules {
        if grouped {
            digest.update((js.len() as u64).to_be_bytes());
        }
        digest.update(js.as_bytes());
    }
    let hash = format!("{:x}", digest.finalize());
    let path = |index| {
        if grouped {
            format!("assets/app.{}/m{index}.mjs", &hash[..12])
        } else {
            format!("assets/app.{}.mjs", &hash[..12])
        }
    };
    Ok((
        inputs,
        AppModule {
            asset_path: path(0),
            local_imports: local,
            exports: required_exports.iter().cloned().collect(),
            assets: modules
                .into_iter()
                .enumerate()
                .map(|(i, (js, _))| (path(i), js.into_bytes()))
                .collect(),
        },
    ))
}

fn check_pure_top_const_init(expr: &ast::Expression<'_>) -> Result<(), String> {
    let expr = expr.get_inner_expression();
    match expr {
        ast::Expression::BooleanLiteral(_)
        | ast::Expression::NullLiteral(_)
        | ast::Expression::NumericLiteral(_)
        | ast::Expression::BigIntLiteral(_)
        | ast::Expression::StringLiteral(_)
        | ast::Expression::RegExpLiteral(_)
        | ast::Expression::ArrowFunctionExpression(_)
        | ast::Expression::FunctionExpression(_) => Ok(()),
        ast::Expression::Identifier(id) if id.name == "undefined" => Ok(()),
        ast::Expression::TemplateLiteral(tpl) => {
            for e in &tpl.expressions {
                check_pure_top_const_init(e)?;
            }
            Ok(())
        }
        ast::Expression::UnaryExpression(u) => check_pure_top_const_init(&u.argument),
        ast::Expression::BinaryExpression(b) => {
            check_pure_top_const_init(&b.left)?;
            check_pure_top_const_init(&b.right)
        }
        ast::Expression::ConditionalExpression(c) => {
            check_pure_top_const_init(&c.test)?;
            check_pure_top_const_init(&c.consequent)?;
            check_pure_top_const_init(&c.alternate)
        }
        ast::Expression::CallExpression(call) => {
            if let ast::Expression::StaticMemberExpression(m) = call.callee.get_inner_expression() {
                if matches!(m.object.get_inner_expression(), ast::Expression::Identifier(id) if id.name == "Object")
                    && m.property.name == "freeze"
                    && call.arguments.len() == 1
                {
                    if let Some(arg) = call.arguments[0].as_expression() {
                        return check_frozen_literal(arg);
                    }
                }
            }
            Err("top-level mutable or stateful initializer is forbidden in app.ts; use primitives, pure functions, or Object.freeze(...) literals".into())
        }
        _ => Err("top-level mutable collection/object is forbidden in app.ts; wrap constant literals in Object.freeze(...) or construct them inside functions".into()),
    }
}

fn check_frozen_literal(expr: &ast::Expression<'_>) -> Result<(), String> {
    let expr = expr.get_inner_expression();
    match expr {
        ast::Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                match elem {
                    ast::ArrayExpressionElement::Elision(_) => {}
                    ast::ArrayExpressionElement::SpreadElement(_) => {
                        return Err(
                            "spread inside top-level Object.freeze literal is forbidden in app.ts"
                                .into(),
                        );
                    }
                    other => {
                        if let Some(e) = other.as_expression() {
                            check_pure_top_const_init(e)?;
                        }
                    }
                }
            }
            Ok(())
        }
        ast::Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                match prop {
                    ast::ObjectPropertyKind::ObjectProperty(p) => {
                        if p.computed {
                            return Err("computed key inside top-level Object.freeze literal is forbidden in app.ts".into());
                        }
                        if matches!(p.kind, ast::PropertyKind::Get | ast::PropertyKind::Set) {
                            return Err("accessors inside top-level Object.freeze literal are forbidden in app.ts".into());
                        }
                        check_pure_top_const_init(&p.value)?;
                    }
                    ast::ObjectPropertyKind::SpreadProperty(_) => {
                        return Err(
                            "spread inside top-level Object.freeze literal is forbidden in app.ts"
                                .into(),
                        );
                    }
                }
            }
            Ok(())
        }
        other => check_pure_top_const_init(other),
    }
}

fn check_top_const_decls(v: &ast::VariableDeclaration<'_>) -> Result<(), String> {
    if v.kind != ast::VariableDeclarationKind::Const {
        return Err("top-level mutable state (`let`/`var`) is forbidden in app.ts".into());
    }
    for d in &v.declarations {
        let init = d
            .init
            .as_ref()
            .ok_or_else(|| "top-level const in app.ts needs an initializer".to_owned())?;
        check_pure_top_const_init(init)?;
    }
    Ok(())
}

fn static_string_expr(expr: &ast::Expression<'_>) -> Option<String> {
    match expr.get_inner_expression() {
        ast::Expression::StringLiteral(s) => s.value.as_str().map(ToOwned::to_owned),
        ast::Expression::TemplateLiteral(tpl) if tpl.expressions.is_empty() => {
            tpl.quasis.first().and_then(|q| {
                q.value
                    .cooked
                    .as_ref()
                    .and_then(|c| c.as_str())
                    .map(ToOwned::to_owned)
            })
        }
        ast::Expression::BinaryExpression(b) if b.operator == ast::BinaryOperator::Addition => {
            Some(format!(
                "{}{}",
                static_string_expr(&b.left)?,
                static_string_expr(&b.right)?
            ))
        }
        _ => None,
    }
}

fn is_forbidden_prop_name(name: &str) -> bool {
    matches!(
        name,
        "constructor"
            | "__proto__"
            | "prototype"
            | "__defineGetter__"
            | "__defineSetter__"
            | "__lookupGetter__"
            | "__lookupSetter__"
    )
}

fn is_math_ident(expr: &ast::Expression<'_>) -> bool {
    matches!(expr.get_inner_expression(), ast::Expression::Identifier(id) if id.name == "Math")
}

fn is_object_or_reflect_ident(expr: &ast::Expression<'_>) -> bool {
    matches!(
        expr.get_inner_expression(),
        ast::Expression::Identifier(id) if matches!(id.name.as_str(), "Object" | "Reflect")
    )
}

fn check_object_pattern_purity(
    pat: &ast::ObjectPattern<'_>,
    rhs_is_math: bool,
) -> Result<(), String> {
    for prop in &pat.properties {
        if prop.computed {
            return Err("computed destructuring key is forbidden in app.ts".into());
        }
        let key_name = match &prop.key {
            ast::PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
            ast::PropertyKey::StringLiteral(s) => s.value.as_str(),
            _ => None,
        };
        if let Some(name) = key_name {
            if is_forbidden_prop_name(name) {
                return Err(format!("app.ts cannot destructure property `{name}`"));
            }
            if rhs_is_math && name == "random" {
                return Err("app.ts cannot access `Math.random`".into());
            }
        }
    }
    Ok(())
}

fn transpile_and_admit(
    semantic: &oxc_semantic::Semantic<'_>,
    mut resolve_import: impl FnMut(&str, Vec<String>) -> Result<String, String>,
) -> Result<(String, BTreeSet<String>), String> {
    let source = semantic.source_text();
    let mut exports = BTreeSet::new();
    let mut remove: Vec<(usize, usize)> = Vec::new();
    let mut replace: Vec<(usize, usize, String)> = Vec::new();

    for stmt in &semantic.nodes().program().body {
        match stmt {
            ast::Statement::ImportDeclaration(import) => {
                if import.import_kind.is_type() {
                    let sp = import.span();
                    remove.push((sp.start as usize, sp.end as usize));
                } else {
                    if import.with_clause.is_some() || import.phase.is_some() {
                        return Err("app.ts requires ordinary named TypeScript imports".into());
                    }
                    let mut bindings = Vec::new();
                    let mut names = Vec::new();
                    let specs = import
                        .specifiers
                        .as_ref()
                        .filter(|s| !s.is_empty())
                        .ok_or("app.ts needs a named import")?;
                    for spec in specs {
                        let ast::ImportDeclarationSpecifier::ImportSpecifier(spec) = spec else {
                            return Err("app.ts needs a named import".into());
                        };
                        if !spec.import_kind.is_type() {
                            names.push(spec.imported.name().as_str().to_owned());
                            bindings
                                .push(&source[spec.span.start as usize..spec.span.end as usize]);
                        }
                    }
                    let js = if names.is_empty() {
                        String::new()
                    } else {
                        let specifier =
                            import.source.value.as_str().ok_or("invalid module path")?;
                        let path = resolve_import(specifier, names)?;
                        format!("import {{{}}} from {};", bindings.join(","), quote(&path))
                    };
                    replace.push((import.span.start as usize, import.span.end as usize, js));
                }
            }
            ast::Statement::ExportAllDeclaration(_) | ast::Statement::ExportFromDeclaration(_) => {
                return Err("app.ts re-exports are not admitted in static web ESM".into());
            }
            ast::Statement::ExportDefaultDeclaration(_) => {
                return Err("app.ts must use named exports matching Contract resources".into());
            }
            ast::Statement::VariableDeclaration(decl) => {
                check_top_const_decls(decl)?;
            }
            ast::Statement::ExportDeclaration(decl) => match &decl.declaration {
                ast::Declaration::TSTypeAliasDeclaration(_)
                | ast::Declaration::TSInterfaceDeclaration(_) => {
                    let sp = decl.span();
                    remove.push((sp.start as usize, sp.end as usize));
                }
                ast::Declaration::FunctionDeclaration(f) => {
                    if let Some(id) = &f.id {
                        exports.insert(id.name.as_str().to_owned());
                    }
                }
                ast::Declaration::VariableDeclaration(v) => {
                    check_top_const_decls(v)?;
                    for d in &v.declarations {
                        if let ast::BindingPattern::BindingIdentifier(id) = &d.id {
                            exports.insert(id.name.as_str().to_owned());
                        }
                    }
                }
                ast::Declaration::ClassDeclaration(_) => {}
                _ => {
                    return Err("unsupported TypeScript declaration in app.ts".into());
                }
            },
            ast::Statement::ExportNamedDeclaration(decl) => {
                if decl.export_kind.is_type() {
                    let sp = decl.span();
                    remove.push((sp.start as usize, sp.end as usize));
                    continue;
                }
                for spec in &decl.specifiers {
                    if !spec.export_kind.is_type() {
                        exports.insert(spec.exported.name().as_str().to_owned());
                    }
                }
            }
            ast::Statement::TSTypeAliasDeclaration(d) => {
                let sp = d.span();
                remove.push((sp.start as usize, sp.end as usize));
            }
            ast::Statement::TSInterfaceDeclaration(d) => {
                let sp = d.span();
                remove.push((sp.start as usize, sp.end as usize));
            }
            ast::Statement::FunctionDeclaration(_)
            | ast::Statement::ClassDeclaration(_)
            | ast::Statement::EmptyStatement(_) => {}
            ast::Statement::TSEnumDeclaration(_)
            | ast::Statement::TSNamespaceDeclaration(_)
            | ast::Statement::TSGlobalDeclaration(_)
            | ast::Statement::TSImportEqualsDeclaration(_)
            | ast::Statement::TSExportAssignment(_)
            | ast::Statement::TSNamespaceExportDeclaration(_) => {
                return Err("unsupported TypeScript declaration in app.ts".into());
            }
            _ => {
                return Err(
                    "top-level executable statements are forbidden in pure app.ts modules".into(),
                );
            }
        }
    }

    let scoping = semantic.scoping();

    // Reject unresolved references to forbidden/impure host globals.
    for (name, _) in scoping.root_unresolved_references() {
        let ident = name.as_str();
        if FORBIDDEN_GLOBALS.contains(&ident) {
            return Err(format!("app.ts references forbidden global `{ident}`"));
        }
    }

    for node in semantic.nodes().iter() {
        match node.kind() {
            AstKind::StaticMemberExpression(m) => {
                if is_math_ident(&m.object) && m.property.name == "random" {
                    return Err("app.ts cannot call `Math.random`".into());
                }
                if is_object_or_reflect_ident(&m.object)
                    && matches!(
                        m.property.name.as_str(),
                        "getPrototypeOf"
                            | "setPrototypeOf"
                            | "getOwnPropertyDescriptor"
                            | "getOwnPropertyDescriptors"
                            | "defineProperty"
                            | "defineProperties"
                    )
                {
                    return Err(format!(
                        "app.ts cannot access prototype/descriptor helper `{}`",
                        m.property.name
                    ));
                }
                if is_forbidden_prop_name(m.property.name.as_str()) {
                    return Err(format!(
                        "app.ts cannot access property `{}`",
                        m.property.name
                    ));
                }
            }
            AstKind::ComputedMemberExpression(m) => {
                if is_math_ident(&m.object) || is_object_or_reflect_ident(&m.object) {
                    return Err("computed member access on `Math`/`Object`/`Reflect` is forbidden in app.ts".into());
                }
                if let Some(prop) = static_string_expr(&m.expression) {
                    if is_forbidden_prop_name(&prop) || prop == "random" {
                        return Err(format!("app.ts cannot access property `{prop}`"));
                    }
                } else {
                    // Reject chained computed member access (e.g. `obj[k][k]`) and non-numeric
                    // bracket access on object/function literals that could reach `constructor`.
                    if matches!(
                        m.object.get_inner_expression(),
                        ast::Expression::ObjectExpression(_)
                            | ast::Expression::FunctionExpression(_)
                            | ast::Expression::ArrowFunctionExpression(_)
                            | ast::Expression::ComputedMemberExpression(_)
                    ) {
                        return Err("dynamic computed property access on non-array values is forbidden in app.ts".into());
                    }
                }
            }
            AstKind::VariableDeclarator(d) => {
                if let ast::BindingPattern::ObjectPattern(pat) = &d.id {
                    let rhs_is_math = d.init.as_ref().is_some_and(is_math_ident);
                    check_object_pattern_purity(pat, rhs_is_math)?;
                }
                if let Some(init) = &d.init {
                    if is_math_ident(init) || is_object_or_reflect_ident(init) {
                        if !matches!(d.id, ast::BindingPattern::ObjectPattern(_)) {
                            return Err(
                                "aliasing `Math`, `Object`, or `Reflect` is forbidden in app.ts"
                                    .into(),
                            );
                        }
                    }
                }
            }
            AstKind::ObjectPattern(pat) => {
                check_object_pattern_purity(pat, false)?;
            }
            AstKind::AssignmentExpression(assign) => {
                if let ast::AssignmentTarget::ObjectAssignmentTarget(pat) = &assign.left {
                    let rhs_is_math = is_math_ident(&assign.right);
                    for prop in &pat.properties {
                        if let ast::AssignmentTargetProperty::AssignmentTargetPropertyProperty(p) = prop {
                            if p.computed {
                                return Err("computed destructuring assignment is forbidden in app.ts".into());
                            }
                            let key_name = match &p.name {
                                ast::PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
                                ast::PropertyKey::StringLiteral(s) => s.value.as_str(),
                                _ => None,
                            };
                            if let Some(name) = key_name {
                                if is_forbidden_prop_name(name) || (rhs_is_math && name == "random") {
                                    return Err(format!("app.ts cannot destructure property `{name}`"));
                                }
                            }
                        } else if let ast::AssignmentTargetProperty::AssignmentTargetPropertyIdentifier(p) = prop {
                            let name = p.binding.name.as_str();
                            if is_forbidden_prop_name(name) || (rhs_is_math && name == "random") {
                                return Err(format!("app.ts cannot destructure property `{name}`"));
                            }
                        }
                    }
                }
            }
            AstKind::CallExpression(call) => {
                if matches!(
                    call.callee.get_inner_expression(),
                    ast::Expression::ComputedMemberExpression(_)
                ) {
                    return Err(
                        "calling a computed member expression is forbidden in app.ts".into(),
                    );
                }
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        if is_math_ident(e) || is_object_or_reflect_ident(e) {
                            return Err("passing `Math`, `Object`, or `Reflect` as an argument is forbidden in app.ts".into());
                        }
                    }
                }
            }
            AstKind::NewExpression(ne) => {
                if matches!(
                    ne.callee.get_inner_expression(),
                    ast::Expression::ComputedMemberExpression(_)
                ) {
                    return Err(
                        "constructing via a computed member expression is forbidden in app.ts"
                            .into(),
                    );
                }
            }
            AstKind::WithStatement(_) => {
                return Err("`with` statement is forbidden in app.ts".into());
            }
            AstKind::ImportExpression(_) => {
                return Err("dynamic import is forbidden in app.ts".into());
            }
            AstKind::TSTypeAnnotation(ann) => {
                let sp = ann.span();
                remove.push((sp.start as usize, sp.end as usize));
            }
            AstKind::TSTypeParameterDeclaration(tp) => {
                let sp = tp.span();
                remove.push((sp.start as usize, sp.end as usize));
            }
            AstKind::TSTypeParameterInstantiation(tp) => {
                let sp = tp.span();
                remove.push((sp.start as usize, sp.end as usize));
            }
            AstKind::TSAsExpression(as_expr) => {
                let inner_end = as_expr.expression.span().end as usize;
                let outer_end = as_expr.span().end as usize;
                remove.push((inner_end, outer_end));
            }
            AstKind::TSSatisfiesExpression(sat) => {
                let inner_end = sat.expression.span().end as usize;
                let outer_end = sat.span().end as usize;
                remove.push((inner_end, outer_end));
            }
            AstKind::TSNonNullExpression(nn) => {
                let inner_end = nn.expression.span().end as usize;
                let outer_end = nn.span().end as usize;
                remove.push((inner_end, outer_end));
            }
            AstKind::TSTypeAssertion(ta) => {
                let outer_start = ta.span().start as usize;
                let inner_start = ta.expression.span().start as usize;
                remove.push((outer_start, inner_start));
            }
            AstKind::FormalParameter(param) => {
                if param.optional {
                    let pat_end = param.pattern.span().end as usize;
                    if let Some(q) = source[pat_end..param.span().end as usize].find('?') {
                        remove.push((pat_end + q, pat_end + q + 1));
                    }
                }
            }
            AstKind::ObjectProperty(prop) => {
                let _ = prop;
            }
            AstKind::ExportNamedDeclaration(decl) if !decl.export_kind.is_type() => {
                let has_type_spec = decl.specifiers.iter().any(|s| s.export_kind.is_type());
                if has_type_spec {
                    let value_specs: Vec<String> = decl
                        .specifiers
                        .iter()
                        .filter(|s| !s.export_kind.is_type())
                        .map(|s| {
                            let local = s.local.name();
                            let exp = s.exported.name();
                            if local == exp {
                                local.to_string()
                            } else {
                                format!("{local} as {exp}")
                            }
                        })
                        .collect();
                    let sp = decl.span();
                    if value_specs.is_empty() {
                        remove.push((sp.start as usize, sp.end as usize));
                    } else {
                        replace.push((
                            sp.start as usize,
                            sp.end as usize,
                            format!("export {{{}}};", value_specs.join(",")),
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    let js = apply_edits(source, remove, replace);

    // Fail-closed: verify stripped output parses cleanly as standard browser ESM.
    let js_alloc = oxc_allocator::Allocator::default();
    let check = oxc_parser::Parser::new(&js_alloc, &js, SourceType::mjs()).parse();
    if let Some(error) = check.diagnostics.first() {
        return Err(format!("transpiled app.ts is not valid ESM: {error}"));
    }
    Ok((js, exports))
}

fn apply_edits(
    source: &str,
    mut remove: Vec<(usize, usize)>,
    replace: Vec<(usize, usize, String)>,
) -> String {
    let mut edits: Vec<(usize, usize, String)> = replace;
    remove.sort_unstable();
    for (s, e) in remove {
        if s < e {
            edits.push((s, e, String::new()));
        }
    }
    edits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut merged: Vec<(usize, usize, String)> = Vec::new();
    for (s, e, rep) in edits {
        if let Some(last) = merged.last_mut() {
            if s < last.1 {
                // Nested removal inside an outer removal/replacement: keep the outer edit.
                if e > last.1 && last.2.is_empty() && rep.is_empty() {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e, rep));
    }
    let mut out = String::with_capacity(source.len());
    let mut at = 0usize;
    for (s, e, rep) in merged {
        out.push_str(&source[at..s]);
        out.push_str(&rep);
        at = e;
    }
    out.push_str(&source[at..]);
    out
}

/// Express a Contract value at a JavaScript call boundary, naming record fields by their declared type.
pub(crate) fn encode_arg(
    plan: &Plan,
    ty: TypesId,
    value: &str,
    depth: usize,
) -> Result<String, String> {
    if depth > 32 {
        return Err("JavaScript argument type nests deeper than 32".into());
    }
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::Number | TypeKind::Bool | TypeKind::String | TypeKind::Unit => value.into(),
        TypeKind::Option => {
            let elem = row.elem.ok_or("option element")?;
            let inner = encode_arg(plan, elem, "v", depth + 1)?;
            if inner == "v" {
                value.into()
            } else {
                format!("(v=>v==null?null:{inner})({value})")
            }
        }
        TypeKind::List => {
            let elem = row.elem.ok_or("list element")?;
            let inner = encode_arg(plan, elem, "v", depth + 1)?;
            if inner == "v"
                && (!plan.resource_pages.is_empty() || plan.facts.app_module.has_owned_sources())
            {
                // Browser code may sort an input shared with the committed state.
                format!("({value}).slice()")
            } else if inner == "v" {
                value.into()
            } else {
                format!("({value}).map(v=>{inner})")
            }
        }
        TypeKind::Record => {
            let fields = row
                .fields
                .iter()
                .enumerate()
                .map(|(idx, fid)| {
                    let f = plan.field(fid);
                    let k = quote(plan.str(f.name));
                    let v = encode_arg(plan, f.ty, &format!("v[{idx}]"), depth + 1)?;
                    Ok(format!("{k}:{v}"))
                })
                .collect::<Result<Vec<_>, String>>()?
                .join(",");
            format!("(v=>({{{fields}}}))({value})")
        }
    })
}

pub(crate) fn source_arguments(
    plan: &Plan,
    source_name: &str,
    args: &[String],
) -> Result<String, String> {
    let source_row = plan
        .sources
        .iter()
        .find(|s| plan.str(s.name) == source_name)
        .ok_or("missing source declaration")?;
    if args.len() != source_row.params.len as usize {
        return Err(format!("source {source_name} argument count"));
    }
    Ok(source_row
        .params
        .iter()
        .zip(args)
        .map(|(id, arg)| encode_arg(plan, plan.source_params[id.0 as usize].ty, arg, 0))
        .collect::<Result<Vec<_>, _>>()?
        .join(","))
}

pub(crate) fn arguments(plan: &Plan, row: &ResourcesRow) -> Result<String, String> {
    let args = row
        .args
        .iter()
        .map(|id| {
            let raw = crate::expr::request_expr(plan, plan.arg(id).expr)?;
            if plan.resource_pages.is_empty() {
                Ok(raw)
            } else {
                Ok(format!("pageArgument({raw})"))
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    source_arguments(plan, plan.str(row.source), &args)
}

pub(crate) fn page_calls(plan: &Plan) -> bool {
    plan.resource_pages
        .iter()
        .any(|page| resource(plan, plan.resource(page.resource)))
}

/// Emit the `resources[i]` table entry for a resource backed by `app.ts` ESM.
pub(crate) fn resource_row(plan: &Plan, row: &ResourcesRow) -> Result<String, String> {
    if !row.each.is_empty() {
        return crate::resource::sources::keyed_row(plan, row);
    }
    let initial = crate::resource::sources::resource(plan, row)?;
    let source_name = plan.str(row.source);
    let encoded_args = arguments(plan, row)?;
    let gates = crate::resource::sources::gates(plan, row)?;
    let decode = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
    // Use the same provider lookup as the dispatcher. Loading app.ts does
    // not make package operations exports of that module on a refresh.
    // A page can close this gate. Calls sharing its module also need to
    // wait for release so a loaded export cannot jump ahead of page zero.
    let deferred = if plan.facts.app_module.has_owned_sources() {
        format!("current:false,context:{},afterPages:true,", row.context)
    } else if plan.module_named(source_name).is_some()
        || page_calls(plan)
        || !plan.resource_pages.is_empty()
            && crate::active::walk(plan, crate::active::resource_inputs(plan, row).collect())
                .iter()
                .any(|step| super::reads_page(plan, step))
    {
        "afterPages:true,".into()
    } else {
        String::new()
    };
    let gate = if plan.facts.app_module.has_owned_sources() && gates.len() == 2 {
        // A remount starts with a placeholder, even when the old key matches.
        crate::mutation::resource_gate(&gates, &format!("(this.answered=null,{initial})"))
    } else {
        crate::mutation::resource_gate(&gates, &initial)
    };
    Ok(format!(
        "{{appEsm:{},{deferred}value:{initial},pending:false,failed:false,failure:null,active:null,args:()=>[{encoded_args}],lastKey:null,seq:0,gate:{},decode:v=>{decode},source:{}}}",
        quote(source_name),
        gate,
        quote(source_name),
    ))
}

/// Emit the lazy ESM dispatcher for app exports and typed package operations.
pub(crate) fn runtime(plan: &Plan) -> String {
    if !enabled(plan) {
        return String::new();
    }
    let module = &plan.facts.app_module;
    let mut load = format!("import({})", quote(&format!("/{}", module.asset_path)));
    let owned = module.has_owned_sources();
    if owned {
        load = "$modReady.then(h=>h.dataSources())".to_owned();
    }
    let mut providers = Vec::new();
    for name in &module.exports {
        if let Some(row) = plan.module_named(name) {
            let extension = quote(plan.str(row.extension));
            let operation = quote(plan.str(row.declared));
            providers.push(format!(
                "[{}]:(...a)=>$modHost.call({extension},{operation},a).then(answer)",
                quote(name)
            ));
        }
    }
    let has_provider = !providers.is_empty();
    let mut dispatch = String::new();
    if has_provider {
        let operations = providers.join(",");
        // Native adapters can report a refusal as an error record.
        dispatch = format!(
            "function answer(v){{if(typeof v?.error==='string')throw Error(v.error);return v}}\
             const $packageCalls={{{operations}}};"
        );
        let package = "$modReady.then(()=>$packageCalls)";
        if module.asset_path.is_empty() {
            load = package.into();
        } else {
            dispatch.push_str(&format!(
                "function $appLoad(name,live){{return Object.hasOwn($packageCalls,name)?{package}:$loadLocal(name,live);}}"
            ));
        }
    }
    let loader = if has_provider && !module.asset_path.is_empty() {
        "$loadLocal"
    } else {
        "$appLoad"
    };
    let release = if page_calls(plan) {
        concat!(
            "const byIndex=new Map(jobs.map(job=>[job[0],job]));",
            "for(const [i,row]of resources.entries()){",
            "const entry=row.active;",
            "if(row.pageLimit&&entry?.request.pageArgs&&!entry.started)releasePageApp(entry);",
            "const job=byIndex.get(i);if(!job)continue;",
            "const [,seq,fnName,args,prom]=job;"
        )
    } else {
        "for(const [i,seq,fnName,args,prom]of jobs){"
    };
    let (selection, indices) = if plan.resource_pages.is_empty() && !owned {
        ("", "let i=0;i<resources.length;i++")
    } else {
        (
            ",only",
            "const i of only===undefined?resources.keys():[only]",
        )
    };
    let local = module.local_imports;
    let (ready, before_import, before_call) =
        if plan.resource_pages.is_empty() && !has_provider && !owned && !local {
            ("$appMod", "", "")
        } else {
            (
                if owned {
                    "$appMod&&$appMod[fnName]?.pure===true"
                } else {
                    "$appMod&&!row.afterPages"
                },
                "if(!prom&&(hidden||resources[i]?.seq!==seq))continue;",
                "if(hidden||resources[i]?.seq!==seq)return;",
            )
        };
    let member = if crate::resource::sources::keyed(plan) {
        "familyRows(resources[row.family]);"
    } else {
        ""
    };
    let (stream, retire_stream, start, close, ask, landed) = if owned {
        (
            include_str!("source-stream.js"),
            "$retireSources();",
            "$sourceResult(i,seq,v,settle)",
            "row.current=false;row.answered=null;",
            "row.identity=row.context?JSON.stringify(args.slice(0,-row.context)):key;row.current=row.identity===row.answered;",
            "cur.answered=cur.identity;cur.current=true;",
        )
    } else {
        ("", "", "settle(true,v)", "", "", "")
    };
    let call = if owned {
        "$sourceCall(fn,args)"
    } else {
        "fn(...args)"
    };
    let immediate = landed.replace("cur.", "row.");
    // A local call can change native state. Release these jobs only after the
    // app turn commits, including when the browser has already loaded the ESM.
    let (ready, loader, retire, owner) = if local {
        // Cache the JavaScript module. Each call receives its own closure so
        // a suspended continuation cannot inherit a replacement's owner.
        let loader = format!(
            "const $appScopes=new Map();\
             async function {loader}(_name,live){{\
               const m=$appMod??await ($appModP??={load}.then(v=>($appMod=v)).catch(e=>{{$appModP=null;throw e;}}));\
               const lease=new AbortController();\
               if(live){{if(hidden||!live())throw Error('retired');$appScopes.set(lease,live);}}\
               return m.bind((pkg,op,args)=>$modReady.then(h=>{{\
                 if(lease.signal.aborted||(live&&(hidden||!live())))throw Error('retired');\
                 return h.call(pkg,op,[args],lease.signal);\
               }}));\
             }}"
        );
        (
            "false",
            loader,
            "for(const [lease,live]of $appScopes)if(hidden||!live()){$appScopes.delete(lease);lease.abort();}",
            ",()=>resources[i]?.seq===seq&&resources[i].pending",
        )
    } else {
        (
            ready,
            format!("function {loader}(){{return $appMod?Promise.resolve($appMod):($appModP??={load}.then(m=>($appMod=m)).catch(e=>{{$appModP=null;throw e;}}));}}"),
            "",
            "",
        )
    };
    // Rollback replaces the pending row. Mark its spent answer before the recovery snapshot.
    format!(
        "{stream}function $appMessage(e){{try{{return String(e?.message??e)}}catch{{return 'module failure'}}}}\
         function $appCode(e){{try{{for(let o=e,n=0;o&&(typeof o==='object'||typeof o==='function')&&n<32;n++,o=Object.getPrototypeOf(o)){{const d=Object.getOwnPropertyDescriptor(o,'code');if(d)return 'value' in d&&typeof d.value==='string'&&/^[\\x21-\\x7e]{{1,64}}$/.test(d.value)?d.value:'error';}}}}catch{{}}return 'error';}}\
         let $appMod=null,$appModP=null,$appSeq=0,$appPending=[];\
         {dispatch}{loader}\
         function appEsmSync(clear=true{selection}){{\
           if(clear)$appPending=[];\
           let esmChanged=false;\
           for({indices}){{\
             const row=resources[i];\
             if(!row.appEsm)continue;\
             const enabled=row.gate();\
             if(!enabled){{if(row.enabled||row.pending||row.failed)esmChanged=true;row.enabled=false;row.pending=false;row.failed=false;row.failure=null;row.lastKey=null;{close}row.seq=++$appSeq;continue;}}\
             const args=row.args(),key=JSON.stringify(args);\
             if(row.enabled&&!forced.has(i)&&row.lastKey===key)continue;\
             esmChanged=true;row.enabled=true;row.lastKey=key;{ask}\
             const seq=row.seq=++$appSeq,fnName=row.appEsm;\
             if({ready}){{\
               try{{\
                 const fn=$appMod[fnName];\
                 if(typeof fn!=='function')throw Error('missing export '+fnName);\
                 const out={call};\
                 if(out&&typeof out.then==='function'){{row.pending=true;row.failed=false;row.failure=null;$appPending.push([i,seq,fnName,null,out]);}}\
                 else{{try{{row.value=row.decode(out);{immediate}row.pending=false;row.failed=false;row.failure=null;}}catch(de){{row.pending=false;row.failed=true;row.failure=['shape',fnName+': '+$appMessage(de),''];}}}}\
               }}catch(e){{row.pending=false;row.failed=true;row.failure=[$appCode(e),fnName+': '+$appMessage(e),''];}}\
             }}else{{\
               row.pending=true;row.failed=false;row.failure=null;\
               $appPending.push([i,seq,fnName,args,null]);\
             }}\
           }}\
           return esmChanged;\
         }}\
         function appEsmRelease(){{\
           {retire}const jobs=$appPending;$appPending=[];{retire_stream}\
           {release}\
             {before_import}\
             const settle=(ok,val)=>{{\
               const cur=resources[i];if(hidden||!cur||cur.seq!==seq)return;\
               const verdict=turn(()=>{{\
                 cur.pending=false;\
                 if(ok){{\
                   try{{cur.value=cur.decode(val);{landed}cur.failed=false;cur.failure=null;}}\
                   catch(e){{cur.failed=true;cur.failure=['shape',fnName+': '+$appMessage(e),''];}}\
                 }}else{{cur.failed=true;cur.failure=[$appCode(val),fnName+': '+$appMessage(val),''];}}\
               }});\
               const row=resources[i];\
               if(verdict==='CommitRefused'&&!hidden&&row?.seq===seq){{\
                 row.pending=false;row.failed=true;row.failure=['error',$appMessage(turn.error),''];\
                 {member}turn(()=>{{}});\
               }}\
             }};\
             (prom||$appLoad(fnName{owner}).then(m=>{{{before_call}const fn=m[fnName];if(typeof fn!=='function')throw Error('missing export '+fnName);return {call};}})).then(v=>{start},e=>settle(false,e));\
           }}\
         }}"
    )
}

/// Wire `appEsmSync()` and post-commit `appEsmRelease()` into `mutation.js` gates so ESM resources
/// evaluate on boot, state changes, and forced refreshes across plain, routed, and keyed-resource
/// builds while async loads launch only after `prepared = view()` validates the turn (`P13`).
pub(crate) fn wire(plan: &Plan, mut runtime: String, delivery: bool) -> Result<String, String> {
    if !enabled(plan) {
        return Ok(runtime);
    }
    // Small pages can skip derive validation, but trusted app requests
    // must still reject cycles through pending gates.
    if plan.facts.app_module.has_owned_sources()
        && (!plan.facts.derive_cache.get() || plan.derives.len() < 2)
    {
        crate::derive::reply_order(plan, true)?;
    }
    let replace = crate::active::events::replace_once;
    if delivery {
        // Check the raw result before await or a promise chain can unwrap it.
        if plan.facts.app_module.has_owned_sources() {
            if page_calls(plan) {
                runtime = replace(
                    &runtime,
                    "mod[source](...entry.request.pageArgs)",
                    "$sourceCall(mod[source],entry.request.pageArgs,mod)",
                )?;
            }
            if runtime.contains("async function appMutationStart(") {
                runtime = replace(
                    &runtime,
                    "await call(...args)",
                    "await $sourceCall(call,args)",
                )?;
            }
        }
        if crate::resource::sources::keyed(plan) {
            runtime = replace(
                &runtime,
                "function gates(){",
                "function gates(){$appPending=[];",
            )?;
            if plan.resource_pages.is_empty() {
                runtime = runtime.replacen(
                    "forced.clear();",
                    "if(appEsmSync(false))changed=true;forced.clear();",
                    1,
                );
            } else {
                runtime = replace(
                    &runtime,
                    "resources.forEach((f,family)=>{",
                    concat!(
                        "resources.forEach((f,family)=>{",
                        "if(f.appEsm){if(appEsmSync(false,family))changed=true;forced.delete(family);return;}"
                    ),
                )?;
            }
            if runtime.contains("r.entries||r.platform") {
                runtime = replace(
                    &runtime,
                    "r.entries||r.platform",
                    "r.entries||r.platform||r.appEsm",
                )?;
            }
        } else if crate::routes::repeat_page_gates(plan) {
            // Settle key changes before release. A prior current() check
            // must not send an obsolete reply under a new identity.
            let rows = if plan.resource_pages.is_empty() {
                "do{changed=false;for(const r of resources){"
            } else {
                "do{changed=false;for(const [index,r]of resources.entries()){"
            };
            runtime = replace(
                &runtime,
                rows,
                concat!(
                    "$appPending=[];do{changed=false;",
                    "for(const [index,r]of resources.entries()){",
                    "if(r.appEsm){if(appEsmSync(false,index))changed=true;forced.delete(index);continue;}"
                ),
            )?;
        } else if runtime.contains("forced.clear();}") {
            runtime = runtime.replacen("forced.clear();}", "appEsmSync();forced.clear();}", 1);
        }
        runtime = replace(
            &runtime,
            "function release(){",
            "function release(){appEsmRelease();",
        )?;
        if runtime.contains("putBack(saved);") {
            runtime = runtime.replace("putBack(saved);", "$appPending=[];putBack(saved);");
        }
    }
    Ok(runtime)
}

/// Wire `appEsmSync()` into routed `routeGates()` in `head` when present.
pub(crate) fn wire_route_gates(mut head: String, repeat: bool) -> String {
    if head.contains("function routeGates(") {
        if repeat {
            return head
                .replacen("function routeGates(){", "function routeGates(){$appPending=[];", 1)
                .replacen(
                    "for(const [index,row]of resources.entries()){",
                    concat!(
                        "for(const [index,row]of resources.entries()){",
                        "if(row.appEsm){if(appEsmSync(false,index))changed=true;forced.delete(index);continue;}"
                    ),
                    1,
                );
        }
        head = head.replacen(
            "for(const [index,row]of resources.entries()){",
            "for(const [index,row]of resources.entries()){if(row.appEsm)continue;",
            1,
        );
        head = head.replacen("forced.clear();", "appEsmSync();forced.clear();", 1);
    }
    head
}

/// Check that all `app.ts` resource rows are supported by the browser ESM carrier.
pub(crate) fn admit_resources(plan: &exact_plan::Plan, names: &[String]) -> Result<(), String> {
    let wrapped = Plan::new(plan);
    for row in &plan.resources {
        let src = plan.str(row.source);
        if !names.iter().any(|n| n == src) {
            continue;
        }
        let member = crate::resource::sources::family_member(&wrapped, row)?;
        crate::resource::sources::resource(&wrapped, &member)?;
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn local_ts_calls_bind_per_root_and_keep_import_aliases() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"example.meter","name":"Meter"},"packages":["local/one","local/two"]}"#,
    )
    .unwrap();
    for slug in ["one", "two"] {
        let dir = root.join("modules").join(slug);
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::write(dir.join("web/index.mjs"), "export async function read(){}").unwrap();
        fs::write(
            dir.join("module.contract"),
            "module:\n  async read(label: string) -> string\n",
        )
        .unwrap();
    }
    let app = root.join("app.ts");
    let source = r#"import {read as first} from 'local/one'
import {other} from './other'
export async function lookup():Promise<string> {
    return other(await first({label:"begin"}))
}"#;
    fs::write(&app, source).unwrap();
    fs::write(
        root.join("other.ts"),
        "import {read as second} from 'local/two'\nexport function other(label:string){return second({label})}",
    ).unwrap();
    fs::write(
        root.join("app.contract"),
        r#"component App:
  resource result = lookup() as shape string else empty()
  view:
    text "Demo"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&root.join("app.contract")).unwrap();
    let (_, m) = prepare(
        &root,
        &app,
        source.as_bytes().to_vec(),
        &["lookup".into()],
        &plan,
        &mut |p| p.canonicalize(),
    )
    .unwrap();
    let text = std::str::from_utf8(&m.assets[&m.asset_path]).unwrap();
    let mut bound = Plan::new(&plan);
    bound.facts.app_module = m.clone();
    let loader = runtime(&bound).replace(
        &format!("import({})", quote(&format!("/{}", m.asset_path))),
        "Promise.resolve({bind})",
    );
    let check = r#"
function session(prefix) {
    const $modReady=Promise.resolve({
        call(pkg,op,[{label}]) { return label + "/" + prefix + "/" + pkg + "/" + op; }
    });
    LOAD
    return $appLoad();
}
const [a,b]=await Promise.all([session("a"),session("b")]);
if(await a.lookup() !== "begin/a/local/one/read/a/local/two/read" ||
   await b.lookup() !== "begin/b/local/one/read/b/local/two/read") throw Error("incorrect provider");
let finish,started,observed;
const first=new Promise(resolve=>{finish=resolve});
const called=new Promise(resolve=>{started=resolve});
const calls=[];
const $modReady=Promise.resolve({call(pkg,op,args,signal){
  calls.push(pkg); observed=signal; started(); return first;
}});
const resources=[{seq:1,pending:true}]; let hidden=false;
LOAD
$appPending.push([0,1,"lookup",[],null]);
appEsmRelease();
await called;
resources[0].seq=2;
appEsmRelease();
finish("late");
await Bun.sleep(1);
if(!observed?.aborted||calls.length!==1)throw Error("retired resource called a provider again");
"#.replace("LOAD",&loader);
    let out = std::process::Command::new("bun")
        .args(["-e", &format!("{text}\n{check}")])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let wrong = source.replace("\"begin\"", "123");
    fs::write(&app, &wrong).unwrap();
    let Err(why) = prepare(
        &root,
        &app,
        wrong.into_bytes(),
        &["lookup".into()],
        &plan,
        &mut |p| p.canonicalize(),
    ) else {
        panic!("expected the wrong argument type to fail")
    };
    assert!(why.contains("app.ts") && why.contains("number"), "{why}");
}
