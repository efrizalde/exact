use exact_web_bake::{Refusal, Work};
use quote::{quote, ToTokens};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use syn::{
    parse::{Parse, ParseStream},
    Expr, FnArg, ImplItem, Item, Pat, ReturnType, Stmt, Token, UseTree,
};

const DISPATCH: &str = "web.rust-bake-dispatch";
const BUILD: &str = "web.rust-bake-build";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    edition: String,
    targets: Vec<Target>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
    src_path: PathBuf,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    rename: Option<String>,
    path: Option<PathBuf>,
}

impl Package {
    fn entry(&self, kinds: &[&str]) -> Result<&Path, Refusal> {
        self.targets
            .iter()
            .find(|target| {
                target
                    .kind
                    .iter()
                    .any(|kind| kinds.contains(&kind.as_str()))
            })
            .map(|target| target.src_path.as_path())
            .ok_or_else(|| Refusal::new(DISPATCH, format!("{} has no library entry", self.name)))
    }
}

fn build_error(error: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        BUILD,
        format!("Cannot build the selected Wasm module: {error}"),
    )
}

fn run(cmd: &mut Command) -> Result<Vec<u8>, Refusal> {
    let output = cmd.output().map_err(build_error)?;
    if !output.status.success() {
        return Err(build_error(String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(output.stdout)
}

enum Compiler {
    Checkout,
    Packed { bin: PathBuf, evaluator: PathBuf },
}

impl Compiler {
    fn locate() -> Result<Self, Refusal> {
        let Some(bin) = std::env::var_os("EXACT_WEB_BAKE_RUST_BIN") else {
            return Ok(Self::Checkout);
        };
        let helper = std::env::current_exe().map_err(build_error)?;
        let root = helper
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| build_error("the evaluator is missing its toolchain directory"))?;
        Ok(Self::Packed {
            bin: bin.into(),
            evaluator: root.to_owned(),
        })
    }

    fn cargo(&self) -> Command {
        match self {
            Self::Checkout => Command::new("cargo"),
            Self::Packed { bin, .. } => {
                let mut cmd =
                    Command::new(bin.join(format!("cargo{}", std::env::consts::EXE_SUFFIX)));
                cmd.env(
                    "RUSTC",
                    bin.join(format!("rustc{}", std::env::consts::EXE_SUFFIX)),
                );
                cmd.env("CARGO_NET_OFFLINE", "true")
                    .env_remove("RUSTC_WRAPPER")
                    .env_remove("RUSTC_WORKSPACE_WRAPPER");
                cmd
            }
        }
    }

    fn wasm_command(&self, root: &Path, directory: &Path, target: &Path) -> Command {
        // Absolute Windows verbatim paths make Cargo include the app location in crate metadata.
        let manifest = directory
            .strip_prefix(root)
            .unwrap_or(directory)
            .join("Cargo.toml");
        let mut cargo = self.cargo();
        let verb = match self {
            Compiler::Packed { .. } => "rustc",
            Compiler::Checkout => "build",
        };
        cargo
            .current_dir(root)
            .args([
                verb,
                "--release",
                "--target",
                "wasm32-unknown-unknown",
                "--manifest-path",
            ])
            .arg(manifest)
            .env("CARGO_TARGET_DIR", target)
            .env("CARGO_INCREMENTAL", "0")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env("RUSTFLAGS", "-C link-arg=--max-memory=67108864");
        if let Compiler::Packed { evaluator, .. } = self {
            let libs = evaluator.join("lib/wasm32-unknown-unknown");
            let mut plan = std::ffi::OsString::from("exact_plan=");
            plan.push(libs.join("libexact_plan.rlib"));
            cargo.args(["--", "--extern"]).arg(plan).arg("-L").arg(libs);
            #[cfg(windows)]
            cargo.arg("--sysroot").arg(evaluator);
        }
        cargo
    }

    fn metadata(&self, manifest: &Path) -> Result<Metadata, Refusal> {
        let bytes = run(self
            .cargo()
            .args([
                "metadata",
                "--no-deps",
                "--format-version=1",
                "--manifest-path",
            ])
            .arg(manifest))?;
        serde_json::from_slice(&bytes).map_err(build_error)
    }
}

fn local_entry(path: &Path, app: &Path) -> Result<syn::File, Refusal> {
    let path = path.canonicalize().map_err(build_error)?;
    if !path.starts_with(app) {
        return Err(Refusal::new(
            DISPATCH,
            "The selected Rust library must be inside the app",
        ));
    }
    syn::parse_file(&fs::read_to_string(path).map_err(build_error)?).map_err(build_error)
}

struct Export {
    ty: syn::Path,
    ctor: syn::Path,
    stateless: bool,
}

impl Parse for Export {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let ty = input.parse()?;
        input.parse::<Token![,]>()?;
        let ctor = input.parse()?;
        let stateless = input.parse::<Token![,]>().is_ok() && !input.is_empty();
        if stateless {
            let contract: syn::Ident = input.parse()?;
            if contract != "stateless" {
                return Err(input.error("expected the stateless marker"));
            }
        }
        Ok(Self {
            ty,
            ctor,
            stateless,
        })
    }
}

fn exact_export(item: &Item, name: &str) -> bool {
    matches!(item, Item::Macro(m)
        if m.mac.path.segments.len() == 2
        && m.mac.path.segments[0].ident == "exact_logic_abi"
        && m.mac.path.segments[1].ident == name)
}

// A snapshot fingerprints one projected source file. The author must be
// able to regenerate it without unrecorded file or environment inputs.
fn external_input(mut cursor: syn::buffer::Cursor<'_>) -> bool {
    // Inspect nested macro inputs, including non-expression syntax and aliases.
    while let Some((_, after)) = cursor.token_tree() {
        if let Some((inner, _, _, _)) = cursor.any_group() {
            if external_input(inner) {
                return true;
            }
        } else if let Some((id, _)) = cursor.ident() {
            let id = id.to_string();
            if matches!(
                id.trim_start_matches("r#"),
                "mod"
                    | "include"
                    | "include_str"
                    | "include_bytes"
                    | "env"
                    | "option_env"
                    | "file"
                    | "line"
                    | "column"
                    | "module_path"
                    | "macro_rules"
            ) {
                return true;
            }
        }
        cursor = after;
    }
    false
}

#[test]
fn seeded_snapshots_bind_one_stateless_source() {
    let parse = |s: &str| syn::parse_str::<Export>(s).unwrap().stateless;
    assert!(parse("Data,Data,stateless"));
    assert!(!parse("Data,Data"));
    for body in [
        quote!(vec![include_str!("data"); 2]),
        quote!(use std::env as read),
        quote!(
            mod nested;
        ),
    ] {
        assert!(external_input(syn::buffer::TokenBuffer::new2(body).begin()))
    }
    assert!(!external_input(
        syn::buffer::TokenBuffer::new2(quote!(format!("env"))).begin()
    ));
}

fn package_selection(
    compiler: &Compiler,
    app: &Path,
    package: &str,
    names: &BTreeSet<String>,
    snapshot: bool,
) -> Result<(String, String), Refusal> {
    let manifest = std::iter::once(app.join("rust/Cargo.toml"))
        .chain(app.ancestors().map(|dir| dir.join("Cargo.toml")))
        .find(|path| path.is_file())
        .ok_or_else(|| Refusal::new(DISPATCH, "No Cargo manifest declares the Rust module"))?;
    let tree = compiler.metadata(&manifest)?;
    let logic = tree
        .packages
        .iter()
        .find(|row| row.name == package)
        .ok_or_else(|| Refusal::new(DISPATCH, format!("No Cargo package named {package}")))?;
    let entry = local_entry(logic.entry(&["cdylib"])?, app)?;
    let mut exports = entry
        .items
        .iter()
        .filter(|item| exact_export(item, "export"));
    let Some(Item::Macro(export)) = exports.next() else {
        return Err(Refusal::new(
            DISPATCH,
            "Expected an exact_logic_abi::export data declaration",
        ));
    };
    if exports.next().is_some() || !export.attrs.is_empty() {
        return Err(Refusal::new(
            DISPATCH,
            "Expected one unconditional data declaration",
        ));
    }
    let export = export
        .mac
        .parse_body::<Export>()
        .map_err(|_| Refusal::new(DISPATCH, "Expected a named data type and constructor"))?;
    if snapshot
        && (!export.stateless
            || export.ty.segments.len() != 1
            || logic.entry(&["cdylib"])? != app.join("rust/src/lib.rs"))
    {
        return Err(Refusal::new(
            DISPATCH,
            "A snapshot requires a stateless export defined in rust/src/lib.rs",
        ));
    }
    let ty = export.ty.segments.last().unwrap().ident.clone();
    let ctor = export.ctor.segments.last().unwrap().ident.clone();
    if export.ty != export.ctor || ty != ctor {
        return Err(Refusal::new(
            DISPATCH,
            "Expected the data type's unit constructor",
        ));
    }
    match export.ty.segments.len() {
        1 => {
            let source = project(entry, &ty, names)?;
            if snapshot {
                let tokens = syn::buffer::TokenBuffer::new2(source.parse().map_err(build_error)?);
                if external_input(tokens.begin()) {
                    return Err(Refusal::new(
                        DISPATCH,
                        "A snapshot cannot read external inputs",
                    ));
                }
            }
            Ok((source, logic.edition.clone()))
        }
        2 => {
            let root = &export.ty.segments[0].ident;
            let dependency = logic
                .dependencies
                .iter()
                .find(|dep| *root == dep.rename.as_ref().unwrap_or(&dep.name).replace('-', "_"))
                .ok_or_else(|| Refusal::new(DISPATCH, format!("No data crate named {root}")))?;
            let path = dependency
                .path
                .as_ref()
                .filter(|path| path.starts_with(app))
                .ok_or_else(|| {
                    Refusal::new(DISPATCH, "The data dependency must be inside the app")
                })?;
            let dependency_tree = compiler.metadata(&path.join("Cargo.toml"))?;
            let data = dependency_tree
                .packages
                .iter()
                .find(|row| row.name == dependency.name)
                .ok_or_else(|| {
                    Refusal::new(DISPATCH, "Cargo metadata has no selected data dependency")
                })?;
            let entry = local_entry(data.entry(&["lib", "rlib"])?, app)?;
            Ok((project(entry, &ty, names)?, data.edition.clone()))
        }
        _ => Err(Refusal::new(
            DISPATCH,
            "Expected a local data type or a direct data dependency",
        )),
    }
}

fn dispatch(source: &str, detail: &str) -> Refusal {
    Refusal::new(DISPATCH, detail).at(source)
}

fn signature(method: &syn::ImplItemFn) -> bool {
    let sig = &method.sig;
    let inputs: Vec<_> = sig.inputs.iter().collect();
    let [FnArg::Receiver(receiver), FnArg::Typed(source), FnArg::Typed(args)] = inputs.as_slice()
    else {
        return false;
    };
    let ReturnType::Type(_, result) = &sig.output else {
        return false;
    };
    receiver.to_token_stream().to_string() == "& mut self"
        && *source.ty == syn::parse_quote!(&str)
        && *args.ty == syn::parse_quote!(&[Value])
        && **result == syn::parse_quote!(Result<Value, DataError>)
        && sig.asyncness.is_none()
        && sig.unsafety.is_none()
        && sig.constness.is_none()
        && sig.abi.is_none()
        && sig.variadic.is_none()
        && sig.generics.params.is_empty()
        && sig.generics.where_clause.is_none()
}

fn project(
    mut file: syn::File,
    ty: &syn::Ident,
    names: &BTreeSet<String>,
) -> Result<String, Refusal> {
    let source = names.first().expect("nonempty selection");
    let mut selected = None;
    let mut runner_import = false;
    file.items.retain_mut(|item| {
        if exact_export(item, "export") || exact_export(item, "export_draw")
            || matches!(item, Item::Mod(module) if module.content.is_none())
        {
            return false;
        }
        if let Item::Use(import) = item {
            if let UseTree::Path(root) = &import.tree {
                if root.ident == "exact_runner" || root.ident == "exact_data_seam" {
                    runner_import = import.attrs.is_empty()
                        && matches!(&*root.tree, UseTree::Group(group)
                            if group.items.len() == 3 && group.items.iter().filter_map(|item| {
                                match item {
                                    UseTree::Name(name) => Some(name.ident.to_string()),
                                    _ => None,
                                }
                            }).collect::<BTreeSet<_>>() == ["DataError", "DataSource", "Value"]
                                .into_iter().map(str::to_owned).collect());
                    return false;
                }
            }
        }
        if let Item::Impl(implementation) = item {
            if implementation.trait_.as_ref().is_some_and(|(_, path, _)| path.is_ident("DataSource"))
                && matches!(&*implementation.self_ty, syn::Type::Path(path) if path.path.is_ident(ty))
            {
                if selected.is_some() {
                    runner_import = false;
                }
                selected = Some(implementation.clone());
                return false;
            }
        }
        true
    });
    let implementation = selected.filter(|_| runner_import).ok_or_else(|| {
        dispatch(
            source,
            "Expected a DataSource implementation over exact_runner's Value and DataError",
        )
    })?;
    if implementation
        .attrs
        .iter()
        .any(|a| !a.path().is_ident("doc"))
    {
        return Err(dispatch(
            source,
            "Expected an unconditional data implementation",
        ));
    }
    let mut methods = implementation.items.into_iter();
    let mut query = None;
    for method in &mut methods {
        let ImplItem::Fn(method) = method else {
            return Err(dispatch(
                source,
                "Expected a value-only query implementation",
            ));
        };
        match method.sig.ident.to_string().as_str() {
            "query" if query.is_none() => query = Some(method),
            "app_id" | "canvas_surfaces" | "draw_2d" => {}
            other => return Err(dispatch(source, &format!(
                "{other} is outside value-only dispatch and can take a store snapshot or return host requests"
            ))),
        }
    }
    let mut query = query.filter(signature).ok_or_else(|| {
        dispatch(
            source,
            "Query must take only a source and arguments and return a plan Value",
        )
    })?;
    if query.attrs.iter().any(|a| !a.path().is_ident("doc")) {
        return Err(dispatch(source, "Expected an unconditional query"));
    }
    let [FnArg::Receiver(_), FnArg::Typed(parameter), _] =
        &query.sig.inputs.iter().collect::<Vec<_>>()[..]
    else {
        unreachable!("checked query signature")
    };
    let [Stmt::Expr(Expr::Match(body), None)] = query.block.stmts.as_mut_slice() else {
        return Err(dispatch(source, "Query must match its source parameter"));
    };
    if body.expr.to_token_stream().to_string() != parameter.pat.to_token_stream().to_string() {
        return Err(dispatch(source, "Query must match its source parameter"));
    }
    let mut found = BTreeSet::new();
    let mut fallback = 0;
    let original = std::mem::take(&mut body.arms);
    for arm in original {
        match &arm.pat {
            Pat::Lit(literal) if arm.guard.is_none() => {
                let syn::Lit::Str(name) = &literal.lit else {
                    return Err(dispatch(source, "Expected source-name string arms"));
                };
                if names.contains(&name.value()) {
                    if !found.insert(name.value()) {
                        return Err(dispatch(&name.value(), "Query repeats the source name"));
                    }
                    body.arms.push(arm);
                }
            }
            Pat::Ident(_) | Pat::Wild(_) if arm.guard.is_none() => {
                fallback += 1;
                body.arms.push(arm);
            }
            _ => {
                return Err(dispatch(
                    source,
                    "Expected source-name arms and one unconditional fallback",
                ))
            }
        }
    }
    if let Some(missing) = names.difference(&found).next() {
        return Err(dispatch(missing, "No checked query arm serves this source"));
    }
    if fallback != 1 {
        return Err(dispatch(source, "Expected one query fallback"));
    }
    let attrs = file.attrs;
    let items = file.items;
    Ok(quote! {
        #(#attrs)*
        use exact_plan::Value;
        #[allow(dead_code)]
        #[derive(Debug)]
        enum DataError {
            BadArguments(String),
            Unavailable(String),
            UnknownSource(String),
        }
        #(#items)*
        impl #ty { #query }
        pub(super) struct SourceData(#ty);
        impl SourceData {
            pub(super) fn query(&mut self, name: &str, args: &[Value]) -> Result<Value, String> {
                self.0.query(name, args).map_err(|error| format!("{error:?}"))
            }
        }
        pub(super) fn source_data() -> SourceData { SourceData(#ty) }
    }
    .to_string())
}

#[test]
fn generated_manifest_argument_survives_app_relocation() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let evaluator = base.join("web evaluator");
    let compiler = Compiler::Packed {
        bin: base.join("bin"),
        evaluator: evaluator.clone(),
    };
    let relative = Path::new(".exact/web-bake/exact-web-bake/crate/key");
    let shared = base.join("shared target");
    for root in [base.join("app"), base.join("moved app")] {
        for (directory, expected) in [
            (root.join(relative), relative),
            (shared.clone(), shared.as_path()),
        ] {
            let cargo = compiler.wasm_command(&root, &directory, &base);
            assert_eq!(cargo.get_current_dir(), Some(root.as_path()));
            let argument = |flag: &str| cargo.get_args().skip_while(|arg| *arg != flag).nth(1);
            assert_eq!(
                argument("--sysroot"),
                cfg!(windows).then_some(evaluator.as_os_str())
            );
            let manifest = argument("--manifest-path").unwrap();
            assert_eq!(Path::new(manifest), expected.join("Cargo.toml"));
        }
    }
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    match fs::read(path) {
        Ok(current) if current == bytes => return Ok(()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::write(path, bytes)
}

// Cargo publishes the same artifact name for every manifest using this crate name.
fn lock_artifact(cache: &Path) -> std::io::Result<fs::File> {
    let lock = fs::File::options()
        .write(true)
        .truncate(false)
        .create(true)
        .open(cache.join(".lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub fn build(
    app: &Path,
    package: &str,
    names: &BTreeSet<String>,
    work: &Work,
    snapshot: bool,
) -> Result<Vec<u8>, Refusal> {
    use sha2::{Digest, Sha256};
    let compiler = Compiler::locate()?;
    let (source, edition) = package_selection(&compiler, app, package, names, snapshot)?;
    let (root, dependency, resolution, default_target) = match &compiler {
        Compiler::Checkout => {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let (plan, workspace) = if let Some(path) = std::env::var_os("EXACT_WEB_BAKE_PLAN") {
                let plan = PathBuf::from(path).canonicalize().map_err(build_error)?;
                let workspace = compiler.metadata(&plan.join("Cargo.toml"))?.workspace_root;
                (plan, workspace)
            } else {
                (
                    root.join("plan").canonicalize().map_err(build_error)?,
                    root.clone(),
                )
            };
            let resolution = fs::read(workspace.join("Cargo.lock")).map_err(|error| build_error(format!(
                "Cannot read the plan workspace's Cargo.lock: {error}. Generate that workspace's lockfile and try again"
            )))?;
            let dependency = format!("exact-plan = {{ path = {plan:?} }}");
            let target = root.join("target/web-bake");
            (root, dependency, Some(resolution), target)
        }
        Compiler::Packed { .. } => (
            app.to_owned(),
            String::new(),
            None,
            app.join(".exact/web-bake"),
        ),
    };
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or(default_target, PathBuf::from);
    let target = std::path::absolute(target).map_err(build_error)?;
    let mut build_key = Sha256::new();
    build_key.update(edition.as_bytes());
    build_key.update(include_bytes!("wasm_abi.rs"));
    build_key.update(source.as_bytes());
    let hash = format!("{:x}", build_key.finalize());
    let crate_name = format!("exact_bake_{}", &hash[..32]);
    let manifest = format!(
        r#"[workspace]
[package]
name = {crate_name:?}
version = "0.0.0"
edition = {edition:?}

[lib]
path = "module.rs"
crate-type = ["cdylib"]

[dependencies]
{dependency}

[profile.release]
opt-level = "z"
lto = "fat"
codegen-units = 1
panic = "abort"
strip = true
"#
    );
    let cache = target.join("exact-web-bake").join(&crate_name);
    fs::create_dir_all(&cache).map_err(build_error)?;
    let _lock = lock_artifact(&cache).map_err(build_error)?;
    let directory = cache.join(format!("{:x}", Sha256::digest(manifest.as_bytes())));
    fs::create_dir_all(&directory).map_err(build_error)?;
    write_if_changed(&directory.join("Cargo.toml"), manifest.as_bytes()).map_err(build_error)?;
    write_if_changed(&directory.join("selected.rs"), source.as_bytes()).map_err(build_error)?;
    write_if_changed(
        &directory.join("module.rs"),
        concat!(
            "mod selected; use selected::{source_data, SourceData};\n",
            include_str!("wasm_abi.rs")
        )
        .as_bytes(),
    )
    .map_err(build_error)?;
    // Cargo prunes the workspace resolution to this crate's dependency closure.
    // Start from the same pins on every build while holding the artifact lock.
    if let Some(resolution) = resolution {
        write_if_changed(&directory.join("Cargo.lock"), &resolution).map_err(build_error)?;
    }
    run(&mut compiler.wasm_command(&root, &directory, &target))?;
    let path = target
        .join("wasm32-unknown-unknown/release")
        .join(format!("{crate_name}.wasm"));
    work.built();
    fs::read(path).map_err(build_error)
}

#[test]
fn seeded_artifact_lock_excludes_a_second_build_until_release() {
    let cache = tempfile::tempdir().unwrap();
    let guard = lock_artifact(cache.path()).unwrap();
    let contender = fs::File::options()
        .write(true)
        .open(cache.path().join(".lock"))
        .unwrap();
    assert!(matches!(
        contender.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(guard);
    contender.try_lock().unwrap();
}
