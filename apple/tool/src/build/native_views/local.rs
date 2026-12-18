//! App-owned Swift packages (LLP 1172.008.003 D2–D5).
use crate::{root, run_swift, strings};
use exact_module_schema::{codegen, local, BundleContribution, Target};
use exact_plan::Plan;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Packages {
    providers: Vec<Provider>,
    pub(in crate::build) receipt: Option<Vec<u8>>,
    graph: super::sdk::Graph,
    lock: PathBuf,
    operations: Vec<super::calls::Operation>,
    commands: String,
    bindings: String,
    pub(super) legacy: Vec<PathBuf>,
    pub(super) legacy_root: Option<PathBuf>,
    pub purposes: BTreeMap<String, String>,
    pub(super) routes: BTreeMap<String, String>,
    pub callbacks: BTreeSet<String>,
    pub(super) installed_abi: bool,
    pub(super) resident: bool,
    pub views: bool,
    pub calls: bool,
}

struct Provider {
    bindings: String,
    module: String,
    directory: PathBuf,
    sources: Vec<PathBuf>,
}

pub fn has_calls(plan: &Plan) -> bool {
    plan.modules
        .iter()
        .any(|m| plan.str(m.package).starts_with("local/"))
}

pub fn has_views(plan: &Plan) -> bool {
    plan.views
        .iter()
        .any(|v| plan.str(v.package).starts_with("local/"))
}

pub fn ios(plan: &Plan, app: &Path) -> Result<Packages, String> {
    resolve(plan, app, Target::Ios)
}

pub fn macos(plan: &Plan, app: &Path) -> Result<Packages, String> {
    resolve(plan, app, Target::Macos)
}

pub(super) fn resolve(plan: &Plan, app: &Path, target: Target) -> Result<Packages, String> {
    check(plan, app, target).map_err(|errors| {
        errors
            .into_iter()
            .map(|error| error.message)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub struct ViewRefusal {
    pub node: Option<exact_plan::NodesId>,
    pub message: String,
}

pub fn check_macos(plan: &Plan, app: &Path) -> Result<Packages, Vec<ViewRefusal>> {
    check(plan, app, Target::Macos)
}

pub(crate) fn check(plan: &Plan, app: &Path, target: Target) -> Result<Packages, Vec<ViewRefusal>> {
    let general = |message| {
        vec![ViewRefusal {
            node: None,
            message,
        }]
    };
    let mut seen = BTreeSet::new();
    let mut uses = Vec::new();
    for (index, node) in plan.nodes.iter().enumerate() {
        for id in node.bindings.iter() {
            let b = plan.binding(id);
            if b.kind != exact_plan::BindingKind::Prop
                || b.id != exact_schema::PropId::NativeViewModuleName as u16
            {
                continue;
            }
            let tag = crate::selection::literal_string(plan, b.expr);
            if tag
                .and_then(|name| plan.view_named(name))
                .is_some_and(|v| plan.str(v.package).starts_with("local/"))
            {
                continue;
            }
            if seen.insert(tag) {
                uses.push((exact_plan::NodesId(index as u32), tag));
            }
        }
    }
    let mut result = Packages {
        calls: has_calls(plan),
        routes: local::protocol_routes(app).map_err(general)?,
        lock: app.join("modules/Package.resolved"),
        views: has_views(plan) || !uses.is_empty(),
        ..Packages::default()
    };
    if !uses.is_empty() {
        result.legacy_root = Some(app.join("modules/apple"));
        result.legacy = super::discover_swift_sources(app).map_err(general)?;
        if result.legacy.is_empty() {
            const FIX: &str =
                "Define an `ExactModule` subclass and `let exactModule: ExactModule.Type = ...`.";
            return Err(uses
                .into_iter()
                .map(|(node, tag)| {
                    let view = tag.map_or_else(
                        || "A native view".into(),
                        |name| format!("Native view `{name}`"),
                    );
                    ViewRefusal {
                        node: Some(node),
                        message: format!(
                            "{view} requires an implementation in `modules/apple/*.swift`. {FIX}"
                        ),
                    }
                })
                .collect());
        }
    }
    resolve_packages(plan, app, target, result).map_err(general)
}

fn resolve_packages(
    plan: &Plan,
    app: &Path,
    target: Target,
    mut result: Packages,
) -> Result<Packages, String> {
    let mut seen = BTreeMap::new();
    for id in plan
        .package_extensions()
        .into_values()
        .filter(|id| id.starts_with("local/"))
    {
        let slug = local::slug(id)?;
        let stem = codegen::pascal_slug(slug);
        let module = format!("Local{stem}");
        if let Some(first) = seen.insert(module.clone(), id) {
            return Err(format!(
                "Swift target {module} belongs to both {first} and {id}"
            ));
        }
        let schema = local::load(app, id, target)?;
        let access = local::apple_access(app, id, target, &schema.slices[0].grants)?;
        result.purposes.extend(access.purposes);
        result.callbacks.extend(access.schemes);
        let grants = access
            .names
            .iter()
            .map(|name| format!("{name:?}"))
            .collect::<Vec<_>>()
            .join(", ");
        let folder = app.join("modules").join(slug);
        let mut sources = Vec::new();
        for item in &schema.slices[0].contributions {
            if let BundleContribution::AdapterSources {
                target: selected,
                paths,
            } = item
            {
                if *selected == target {
                    sources.extend(paths.iter().map(|path| folder.join(path)));
                }
            }
        }
        let mut bindings = codegen::generate_swift6(&schema, "core", "ExactModules")?.content;
        bindings.push_str("import Foundation\nimport ExactAppModules\n");
        writeln!(
            bindings,
            "@MainActor public func {module}Provider() -> ExactModule.Type {{ {stem}Module.self }}"
        )
        .unwrap();
        // Updates may use any public sibling of this package. Generate the
        // complete dispatch table while keeping unselected packages absent.
        result.views |= !schema.views.is_empty();
        result.calls |= !schema.operations.is_empty()
            || !schema.published_values.is_empty()
            || !schema.streams.is_empty()
            || schema.views.iter().any(|v| !v.commands.is_empty());
        for decl in &schema.views {
            let tag = local::view_tag(id, &decl.name);
            writeln!(
                result.bindings,
                "  case {tag:?}: return ({module}Provider(), {:?})",
                decl.name
            )
            .unwrap();
            for command in &decl.commands {
                let key = format!("{id}.{}.{}", decl.name, command.name);
                writeln!(
                    result.commands,
                    "  case {key:?}: return ({tag:?}, {:?})",
                    command.name
                )
                .unwrap();
            }
        }
        for view in plan.views.iter().filter(|v| plan.str(v.package) == id) {
            let tag = plan.str(view.tag);
            if !schema
                .views
                .iter()
                .any(|d| local::view_tag(id, &d.name) == tag)
            {
                return Err(format!("{id} has no view for {tag}"));
            }
        }
        super::calls::adapter(&schema, &module, &stem, &mut bindings);
        super::views::emit(&schema, &module, &stem, &mut bindings);
        if bindings.contains("ExactByteLayout.") {
            bindings.push_str(include_str!("../../../../native-views/NativeBytes.swift"));
        }
        for row in plan.modules.iter().filter(|m| plan.str(m.package) == id) {
            let name = plan.str(row.declared);
            if schema.streams.iter().any(|s| s.name == name) != row.live {
                return Err(format!("{id}.{name} has an incompatible subscription mode"));
            }
            if row.live {
                continue;
            }
            if let Some((view, method)) = name.split_once('.') {
                let tag = local::view_tag(id, view);
                let metadata: serde_json::Value = serde_json::from_str(plan.str(row.substitute))
                    .map_err(|e| format!("{id}.{name}: {e}"))?;
                if metadata["viewCommand"]["tag"] != tag
                    || metadata["viewCommand"]["command"] != method
                    || !schema
                        .views
                        .iter()
                        .any(|v| v.name == view && v.commands.iter().any(|c| c.name == method))
                {
                    return Err(format!("{id} does not declare view command {name}"));
                }
                continue;
            }
            if !schema.operations.iter().any(|op| op.name == name)
                && !schema.published_values.iter().any(|v| v.name == name)
            {
                return Err(format!("{id} does not provide {name}"));
            }
        }
        for name in schema
            .operations
            .iter()
            .map(|op| &op.name)
            .chain(schema.published_values.iter().map(|v| &v.name))
            .chain(schema.streams.iter().map(|s| &s.name))
        {
            result.operations.push(super::calls::Operation {
                key: format!("{id}.{name}"),
                module: module.clone(),
                name: name.clone(),
                grants: grants.clone(),
            });
        }
        result.graph.select(&folder.join(target.as_str()))?;
        result.providers.push(Provider {
            module,
            sources,
            directory: folder.join(target.as_str()),
            bindings,
        });
    }
    result
        .routes
        .retain(|scheme, _| !result.callbacks.contains(scheme));
    result.receipt = local::release(app, plan, target)?;
    Ok(result)
}

/// The app links one defining image for shared SDK types. A package is its own
/// Swift target, so names of app authors' private helpers and files can repeat.
pub struct Build<'a> {
    pub out: &'a Path,
    pub cache: &'a Path,
    pub resources: &'a Path,
    pub sdk: &'a str,
    pub sdk_name: &'a str,
    pub triple: &'a str,
    pub clipboard: bool,
}

#[derive(Clone, Copy)]
enum Product {
    Archive,
    PublicAPI,
    InstalledProvider,
    InstalledRegistration,
}

impl Build<'_> {
    fn compile_registration(
        &self,
        registry: String,
        search: &[String],
        product: Product,
        flags: &[String],
    ) -> Result<PathBuf, String> {
        let source = self.out.join("ExactRegistration.swift");
        fs::write(&source, registry).map_err(|e| e.to_string())?;
        self.compile("ExactRegistration", &[source], search, product, flags)
    }

    fn compile(
        &self,
        name: &str,
        sources: &[PathBuf],
        search: &[String],
        product: Product,
        compiler_flags: &[String],
    ) -> Result<PathBuf, String> {
        let mut command = strings(&["swiftc", "-parse-as-library"]);
        command.extend_from_slice(compiler_flags);
        command.extend(strings(&[
            "-whole-module-optimization",
            "-swift-version",
            "6",
            "-module-name",
            name,
            "-sdk",
            self.sdk,
            "-target",
            self.triple,
        ]));
        let archive = matches!(product, Product::Archive | Product::PublicAPI);
        let output = if archive {
            command.extend(strings(&[
                "-I",
                &self.out.display().to_string(),
                "-emit-library",
                "-static",
            ]));
            self.out.join(format!("lib{name}.a"))
        } else {
            command.push("-emit-object".into());
            self.out.join(format!("{name}.o"))
        };
        if !matches!(product, Product::InstalledRegistration) {
            command.extend(strings(&[
                "-emit-module",
                "-emit-module-path",
                &self
                    .out
                    .join(format!("{name}.swiftmodule"))
                    .display()
                    .to_string(),
            ]));
        }
        if matches!(product, Product::PublicAPI | Product::InstalledRegistration) {
            command.push("-enable-library-evolution".into());
        }
        if matches!(product, Product::PublicAPI) {
            command.extend([
                "-emit-module-interface-path".into(),
                self.out
                    .join(format!("{name}.swiftinterface"))
                    .display()
                    .to_string(),
            ]);
        }
        command.extend_from_slice(search);
        let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
        command.extend(sources.iter().map(|p| {
            if !archive {
                if let Ok(relative) = p.strip_prefix(&cwd) {
                    return Path::new(".").join(relative).display().to_string();
                }
            }
            p.display().to_string()
        }));
        command.extend(["-o".into(), output.display().to_string()]);
        let result = if archive {
            run_swift(&command, self.cache)
        } else {
            crate::run_swift_in(Path::new("."), &command, self.cache)
        };
        result
            .map(|_| output)
            .map_err(|e| format!("compile Swift package {name}: {e:?}"))
    }
}

#[derive(Clone, Copy)]
enum Composition<'a> {
    Embedded,
    Development,
    Installed(&'a Path),
}

impl Packages {
    pub(in crate::build) fn has_module(&self, name: &str) -> bool {
        self.providers.iter().any(|p| p.module == name)
    }

    /// Publish a fixed registration surface even when the sample app does not use every entry.
    pub(in crate::build) fn enable_installed_abi(&mut self) {
        self.installed_abi = true;
        self.calls = true;
        self.views = true;
    }

    /// Compile only the selected app code. The caller supplies the matching host
    /// object and links the two SDK archives once in the final executable.
    pub fn attach_installed(&self, ctx: &Build<'_>, sdk_dir: &Path) -> Result<Vec<String>, String> {
        if !self.can_reuse_host() {
            return Err("installed Swift providers require local packages without legacy modules/apple sources".into());
        }
        for name in ["ExactModules", "ExactAppModules"] {
            for file in [format!("{name}.swiftmodule"), format!("lib{name}.a")] {
                let path = sdk_dir.join(file);
                if !path.is_file() {
                    return Err(format!(
                        "missing installed Swift SDK input {}",
                        path.display()
                    ));
                }
            }
        }
        fs::create_dir_all(ctx.out).map_err(|e| e.to_string())?;
        let mode = Composition::Installed(sdk_dir);
        let mut flags = strings(&["-Onone"]);
        // Swift otherwise embeds absolute provider paths in runtime diagnostics.
        if let Some(root) = self.lock.parent().and_then(Path::parent) {
            for arg in ["-file-prefix-map", "-debug-prefix-map"] {
                flags.extend([arg.into(), format!("{}=app", root.display())]);
            }
            flags.extend(strings(&["-file-compilation-dir", "app"]));
        }
        let mut registry = String::new();
        self.register_routes(&mut registry);
        let (mut args, mut search) = self.compile_providers(ctx, mode, &flags, &mut registry)?;
        self.emit_registration(&mut registry, mode);
        // Providers see only the SDKs. Only registration imports the selected
        // providers, so a removed provider cannot leak into a later build.
        search.extend(["-I".into(), ctx.out.display().to_string()]);
        let object =
            ctx.compile_registration(registry, &search, Product::InstalledRegistration, &flags)?;
        args.insert(0, object.display().to_string());
        self.write_receipt(ctx)?;
        Ok(args)
    }

    pub fn local_views(&self) -> bool {
        self.installed_abi || !self.bindings.is_empty()
    }

    pub fn selected(&self) -> bool {
        !self.providers.is_empty() || !self.legacy.is_empty()
    }

    pub fn attach(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
    ) -> Result<Vec<String>, String> {
        self.attach_swift(ctx, sources, false)
    }

    pub fn can_reuse_host(&self) -> bool {
        !self.providers.is_empty() && self.legacy.is_empty() && self.legacy_root.is_none()
    }

    pub fn attach_development(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
    ) -> Result<Vec<String>, String> {
        self.attach_swift(ctx, sources, self.can_reuse_host())
    }

    fn write_receipt(&self, ctx: &Build<'_>) -> Result<(), String> {
        if let Some(bytes) = &self.receipt {
            fs::write(ctx.resources.join("ExactModules.json"), bytes).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn compile_providers(
        &self,
        ctx: &Build<'_>,
        mode: Composition<'_>,
        flags: &[String],
        registry: &mut String,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let mut graph = self.graph.clone();
        let mut args = Vec::new();
        let mut search = Vec::new();
        if let Some(root) = &self.legacy_root {
            graph.select(root)?;
            graph.frameworks(root, ctx.sdk_name)?;
        }
        if self.providers.is_empty() {
            search.extend(graph.build(ctx, &self.lock, &mut args)?);
            args.extend_from_slice(&search);
            graph.link(ctx.resources, ctx.triple, &mut args)?;
            return Ok((args, search));
        }
        let separate = !matches!(mode, Composition::Embedded);
        let product = if let Composition::Installed(sdk) = mode {
            search.extend(["-I".into(), sdk.display().to_string()]);
            Product::InstalledProvider
        } else {
            Product::Archive
        };
        if separate {
            registry.push_str("import ExactAppModules\n");
        } else {
            registry.push_str("@_exported import ExactAppModules\n");
        }
        for provider in &self.providers {
            graph.frameworks(&provider.directory, ctx.sdk_name)?;
        }
        let mut libs = vec![];
        search.extend(graph.build(ctx, &self.lock, &mut libs)?);
        let mut frameworks = vec![];
        graph.link(ctx.resources, ctx.triple, &mut frameworks)?;
        if !separate {
            args.extend_from_slice(&search);
        }
        search.extend(
            frameworks
                .chunks_exact(2)
                .filter(|x| x[0] == "-F")
                .flatten()
                .cloned(),
        );
        for provider in &self.providers {
            let name = &provider.module;
            if separate {
                registry.push_str("internal ");
            }
            writeln!(registry, "import {name}").unwrap();
            let glue = ctx.out.join(format!("{name}Bindings.swift"));
            fs::write(&glue, &provider.bindings).map_err(|e| e.to_string())?;
            let mut files = provider.sources.clone();
            files.push(glue);
            let output = ctx.compile(name, &files, &search, product, flags)?;
            args.push(if matches!(product, Product::InstalledProvider) {
                output.display().to_string()
            } else {
                format!("-l{name}")
            });
        }
        args.extend(libs);
        args.extend(frameworks);
        Ok((args, search))
    }

    fn emit_registration(&self, registry: &mut String, mode: Composition<'_>) {
        let installed = matches!(mode, Composition::Installed(_));
        let separate = !matches!(mode, Composition::Embedded);
        if self.calls || installed {
            super::calls::registry(&self.operations, &self.commands, separate, registry);
        }
        if self.views || installed {
            registry.push_str("@MainActor ");
            if separate {
                registry.push_str("@inline(never) public ");
            }
            registry.push_str("func exactAppModule(_ tag: String) -> (ExactModule.Type, String)? {\n  switch tag {\n");
            registry.push_str(&self.bindings);
            if self.legacy.is_empty() {
                registry.push_str("  default: return nil\n");
            } else {
                registry.push_str("  default: return (exactModule, tag)\n");
            }
            registry.push_str("  }\n}\n");
        }
    }

    fn attach_swift(
        &self,
        ctx: &Build<'_>,
        sources: &mut Vec<PathBuf>,
        separate: bool,
    ) -> Result<Vec<String>, String> {
        let mut registry = String::new();
        if let Some(swift) =
            self.route_source(ctx.sdk_name == "macosx", separate.then_some(&mut registry))
        {
            let path = ctx.out.join("ProtocolRoutes.swift");
            fs::write(&path, swift).map_err(|e| e.to_string())?;
            sources.push(path);
        }
        if !self.selected() {
            return Ok(Vec::new());
        }
        let sdk = root().join("modules/apple-runtime");
        let mut args = Vec::new();
        let mut flags = strings(&["-Osize"]);
        let mode = if separate {
            flags.extend(
                super::reuse::cache_flags(ctx.cache)
                    .map_err(|e| format!("probe Swift compiler: {e:?}"))?,
            );
            Composition::Development
        } else {
            Composition::Embedded
        };
        if self.providers.is_empty() {
            sources.push(sdk.join("ExactAppModules.swift"));
        } else {
            if !ctx.clipboard {
                ctx.compile(
                    "ExactModules",
                    &[sdk.join("ExactModules.swift")],
                    &[],
                    Product::PublicAPI,
                    &flags,
                )?;
            }
            let mut runtime = vec![
                sdk.join("ExactAppModules.swift"),
                sdk.join("ExactSDK.swift"),
            ];
            // The published SDK must support later grants, independent of the
            // example app. Each service checks the current call and manifest.
            if self.installed_abi || !self.purposes.is_empty() {
                runtime.push(sdk.join("ExactCapturePermission.swift"));
            }
            if self.installed_abi || !self.callbacks.is_empty() {
                runtime.push(sdk.join("ExactAuthentication.swift"));
            }
            ctx.compile("ExactAppModules", &runtime, &[], Product::PublicAPI, &flags)?;
            args.extend(strings(&["-L", &ctx.out.display().to_string()]));
            if separate {
                args.push("-lExactRegistration".into());
            }
        }
        // On AppKit scanning tiny app targets for replay costs more than compiling them.
        if separate && ctx.sdk_name == "macosx" {
            flags = strings(&["-Onone"]);
        }
        if ctx.sdk_name == "iphoneos" && std::env::var_os("EXACT_DEVICE_DSYM").is_some() {
            flags.push("-gline-tables-only".into());
        }
        let (links, search) = self.compile_providers(ctx, mode, &flags, &mut registry)?;
        args.extend(links);
        if !self.providers.is_empty() {
            args.push("-lExactAppModules".into());
            if !ctx.clipboard {
                args.push("-lExactModules".into());
            }
        }
        let host = root().join("apple/native-views");
        sources.push(host.join("NativeProviders.swift"));
        if self.calls {
            sources.push(host.join("NativeCalls.swift"));
        }
        if self.views {
            sources.push(host.join("NativeMount.swift"));
            sources.extend(self.legacy.iter().cloned());
        }
        self.emit_registration(&mut registry, mode);
        if separate {
            ctx.compile_registration(registry, &search, Product::PublicAPI, &flags)?;
            registry =
                "@_exported import ExactAppModules\n@_exported import ExactRegistration\n".into();
            if self.calls {
                registry.push_str(super::calls::HOST);
            }
        }
        let path = ctx.out.join("AppModules.swift");
        fs::write(&path, registry).map_err(|e| e.to_string())?;
        sources.push(path);
        self.write_receipt(ctx)?;
        Ok(args)
    }
}

#[cfg(test)]
const READING_TYPES: &str = "type Reading = { value: number? }
type Report = {
  id: string,
  label: string?,
  flag: bool?,
  reading: Reading?,
  samples: number[]?,
  values: option<number>[],
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ios_encodes_every_field_of_records_with_options() {
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let dir = root.join("modules/meter");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
        fs::write(root.join("app.json"), r#"{"packages":["local/meter"]}"#).unwrap();
        fs::write(
            dir.join("module.contract"),
            format!("{READING_TYPES}module:\n  async report() -> Report\n"),
        )
        .unwrap();
        let schema = local::load(root, "local/meter", Target::Ios).unwrap();
        let mut bindings = String::new();
        super::super::calls::adapter(&schema, "LocalMeter", "Meter", &mut bindings);
        for key in [
            "value", "id", "label", "flag", "reading", "samples", "values",
        ] {
            assert!(
                bindings.contains(&format!("encode(self.{key}, forKey: .{key})")),
                "{bindings}"
            );
        }
    }

    #[test]
    fn selects_a_live_provider_and_emits_an_ordered_subscription() {
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let dir = root.join("modules/first");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
        fs::write(
            root.join("app.json"),
            r#"{"app":{"id":"dev.exact.live","name":"Live"},"packages":["local/first"]}"#,
        )
        .unwrap();
        fs::write(
            dir.join("module.contract"),
            "module:\n  stream samples: string lossless(10)\n",
        )
        .unwrap();
        let entry = root.join("app.contract");
        fs::write(
            &entry,
            r#"use samples from "local/first"
component App:
  resource latest = samples() as shape string
  view:
    text latest
"#,
        )
        .unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let local = ios(&plan, root).unwrap();
        assert!(local.providers[0].bindings.contains("AsyncStream<String>"));
        assert!(local.calls);
    }

    #[test]
    fn permission_requires_an_app_declared_purpose_for_the_selected_grant() {
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let dir = root.join("modules/camera");
        fs::create_dir_all(dir.join("ios")).unwrap();
        fs::write(dir.join("ios/Provider.swift"), "").unwrap();
        fs::write(
            dir.join("module.contract"),
            "module:\n  requires media.camera\n  present scan() -> string\n",
        )
        .unwrap();
        let entry = root.join("app.contract");
        fs::write(
            &entry,
            r#"use scan from "local/camera"
component App:
  mutation answer as shape string
  action capture:
    send answer = scan()
  view:
    button "Scan" press=capture
"#,
        )
        .unwrap();
        let mut manifest = serde_json::json!({"app":{"name":"Scan","id":"test.scan"},"packages":["local/camera"],"grants":["media.camera"]});
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let refused = resolve(&plan, root, Target::Ios).err().unwrap();
        assert!(refused.contains("NSCameraUsageDescription"), "{refused}");
        manifest["apple"] =
            serde_json::json!({"permissions":{"NSCameraUsageDescription":"Scan item codes."}});
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let package = resolve(&plan, root, Target::Ios).unwrap();
        assert_eq!(
            package.purposes["NSCameraUsageDescription"],
            "Scan item codes."
        );
        fs::write(
            dir.join("module.contract"),
            "module:\n  requires auth.redirect\n  present scan() -> string\n",
        )
        .unwrap();
        manifest["grants"] = serde_json::json!(["auth.redirect"]);
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let refused = resolve(&plan, root, Target::Ios).err().unwrap();
        assert!(refused.contains("urlSchemes"), "{refused}");
        manifest["host"] = serde_json::json!({"ios":{"urlSchemes":["appauth"]}});
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let package = resolve(&plan, root, Target::Ios).unwrap();
        assert!(package.callbacks.contains("appauth") && package.purposes.is_empty());
        manifest["protocol_handlers"] = serde_json::json!([
            {"protocol":"sample","url":"/p/%s"},
            {"protocol":"appauth","url":"/unexpected/%s"}
        ]);
        fs::create_dir_all(dir.join("macos")).unwrap();
        fs::write(dir.join("macos/Provider.swift"), "").unwrap();
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let ios = resolve(&plan, root, Target::Ios).unwrap();
        assert_eq!(ios.url_schemes(), ["sample", "appauth"]);
        assert!(!ios.routes.contains_key("appauth"));
        let fallback = resolve(&plan, root, Target::Macos).unwrap();
        assert_eq!(fallback.callbacks.len(), 2);
        assert!(fallback.routes.is_empty());
        manifest["host"]["macos"] = serde_json::json!({"urlSchemes":["appauth"]});
        fs::write(root.join("app.json"), manifest.to_string()).unwrap();
        let mac = resolve(&plan, root, Target::Macos).unwrap();
        assert_eq!(mac.url_schemes(), ios.url_schemes());
        assert_eq!(mac.routes, ios.routes);
    }

    #[test]
    fn only_reachable_providers_supply_views_on_the_selected_host() {
        let app = tempfile::tempdir().unwrap();
        let root = app.path();
        let mut plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
        fs::write(root.join("app.json"), r#"{"app":{"id":"dev.exact.providers"},"packages":["local/first","local/other","local/unused"]}"#).unwrap();
        assert!(resolve(&plan, root, Target::Ios)
            .unwrap()
            .providers
            .is_empty());
        for slug in ["first", "other"] {
            let dir = root.join("modules").join(slug);
            let package = format!("local/{slug}");
            let tag = format!("local-s5-{slug}-map-view");
            plan.add_view(&tag, (&package, &package), false, &[], "");
            fs::create_dir_all(dir.join("ios")).unwrap();
            fs::write(
                dir.join("module.contract"),
                "module:\n  view map-view:\n    prop city: string\n",
            )
            .unwrap();
            fs::write(dir.join("ios/Provider.swift"), "").unwrap();
        }
        let providers = resolve(&plan, root, Target::Ios).unwrap();
        assert_eq!(providers.providers.len(), 2);
        assert!(providers.providers[0].bindings.contains("FirstModule.self"));
        assert!(providers.providers[1].bindings.contains("OtherModule.self"));
        assert!(resolve(&plan, root, Target::Macos).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                root.join("app.json"),
                root.join("modules/first/ios/Other.swift"),
            )
            .unwrap();
            assert!(resolve(&plan, root, Target::Ios).is_err());
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "builds a transitive SwiftPM graph and runs two AppKit providers"]
fn isolated_swift_targets_share_one_runtime_and_retire_each_mount() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let mut plan = contract::compile("component App:\n  view:\n    text \"Hello\"\n").unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"dev.exact.providers"},"packages":["local/one","local/two"],
           "grants":["media.camera","auth.redirect"],
           "apple":{"permissions":{"NSCameraUsageDescription":"Scan item codes."}},
           "protocol_handlers":[{"protocol":"appauth","url":"/authorize?url=%s"}]}"#,
    )
    .unwrap();
    for (name, title) in [("one", "One"), ("two", "Two")] {
        let package = format!("local/{name}");
        plan.add_view(
            &local::view_tag(&package, "tap-view"),
            (&package, &package),
            false,
            &[],
            "",
        );
        let dir = app.join("modules").join(name);
        let sdk = dir.join("macos/SDK").join(format!("{title}Reader"));
        let sources = sdk.join("Sources").join(format!("{title}Reader"));
        fs::create_dir_all(&sources).unwrap();
        if name == "one" {
            let shared = sdk.join("Dependencies/Shared/Sources/Shared");
            fs::create_dir_all(&shared).unwrap();
            fs::write(shared.join("Marker.txt"), title).unwrap();
            fs::write(
                shared.join("Shared.swift"),
                "import Foundation\npublic func marker() -> Bundle { Bundle.module }",
            )
            .unwrap();
            fs::write(
                sdk.join("Dependencies/Shared/Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"Shared", products:[.library(name:"Shared",targets:["Shared"])],
  targets:[.target(name:"Shared",resources:[.copy("Marker.txt")])])
"#,
            )
            .unwrap();
            fs::write(
                sdk.join("Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"Reader", products:[.library(name:"Reader",targets:["Reader"])],
  dependencies:[.package(path:"Dependencies/Shared")],
  targets:[.target(name:"Reader",dependencies:[.product(name:"Shared",package:"Shared")])])
"#
                .replace("Reader", &format!("{title}Reader")),
            )
            .unwrap();
        } else {
            fs::write(
                sdk.join("Package.swift"),
                r#"// swift-tools-version: 6.0
import PackageDescription
let package = Package(name:"TwoReader", products:[.library(name:"TwoReader",targets:["TwoReader"])],
  targets:[.target(name:"TwoReader")])
"#,
            )
            .unwrap();
        }
        fs::write(
            sources.join("Reader.swift"),
            format!("public func readLabel() -> String {{ \"{title}\" }}"),
        )
        .unwrap();
        fs::write(
            dir.join("module.contract"),
            format!(
                "{READING_TYPES}module:
  requires media.camera
  requires auth.redirect
  async read(label: string) -> string
  async echo(value: bytes) -> bytes
  async reading(value: number?) -> Reading
  async report(input: Report) -> Report
  stream progress: string latest-value
  view tap-view:
    prop label: string
    event changed(value: string)
    command focus() once
"
            ),
        )
        .unwrap();
        fs::write(
            dir.join("macos/Provider.swift"),
            r#"import AppKit
import ExactAppModules
import NAMEReader
import struct ExactModules.CallContext
final class NAMEImpl: LocalNAME_TapView {
    let box = NSView()
    override var view: NSView { box }
    override func destroy() { events.message("retired") }
    override func update(_ props: Props) { precondition(props.label == "initial") }
    override func perform(_ command: Command) throws {
      switch command { case .focus: try emitChanged("focus") }
    }
}
final class NAMEModule: ExactModule {
    override class var views: [String: ExactNativeFactory] {
        [NAMEImpl.tag: NAMEImpl.factory { _,events in NAMEImpl(events: events) }]
    }
    func progress(context: CallContext) -> AsyncStream<String> {
      AsyncStream { continuation in
        continuation.yield("first")
        continuation.yield("last")
        continuation.finish()
      }
    }
    func reading(context: CallContext, args: LocalNAME_ReadingArgs) async throws -> Reading {
      Reading(value: args.value)
    }
    func report(context: CallContext, args: LocalNAME_ReportArgs) async throws -> Report {
      args.input
    }
    func echo(context: CallContext, args: LocalNAME_EchoArgs) async throws -> [UInt8] { args.value }
    func read(context: CallContext, args: LocalNAME_ReadArgs) async throws -> String {
      precondition(args.label != "retired", "retired operation invoked")
      return readLabel() + args.label
    }
}
"#
            .replace("NAME", title),
        )
        .unwrap();
    }
    let packages = macos(&plan, app).unwrap();
    let mut sources = vec![];
    let sdk = crate::run("xcrun", &strings(&["--sdk", "macosx", "--show-sdk-path"])).unwrap();
    let links = packages
        .attach(
            &Build {
                out: app,
                cache: app,
                resources: app,
                sdk: &sdk,
                sdk_name: "macosx",
                triple: "arm64-apple-macos14",
                clipboard: false,
            },
            &mut sources,
        )
        .unwrap();
    assert!(app.join("ExactModules.json").is_file());
    assert!(app.join("Shared_Shared.bundle").is_dir());
    let main = app.join("Exercise.swift");
    fs::write(&main,r##"import AppKit
import LocalOne
import LocalTwo
import enum ExactModules.ModuleCallError
import struct ExactModules.CallContext
typealias SceneNativeEvent = ExactNativeAction
@MainActor final class SessionView: NSView {
    let session = UnsafeMutableRawPointer(bitPattern: 1)
    func take() { fatalError("reply after retirement") }
}
func exact_app_modules_take(
    _ session: UnsafeMutableRawPointer, _ owner: UnsafeMutableRawPointer,
    _ activated: Bool,
    _ issue: (UnsafeMutableRawPointer?, UInt64, UInt64, UInt64, UInt64, Bool,
              UnsafePointer<UInt8>?, Int, UnsafePointer<UInt8>?, Int) -> Void,
    _ cancel: (UnsafeMutableRawPointer?, UInt64) -> Void
) {
    let name: StaticString = "local/one.read"
    let args: StaticString = #"{"label":"retired"}"#
    issue(owner, 42, 1, 1, 1, false, name.utf8Start, name.utf8CodeUnitCount,
          args.utf8Start, args.utf8CodeUnitCount)
}
func exact_app_modules_live(_ session: UnsafeMutableRawPointer, _ id: UInt64) -> Bool { false }
func exact_app_modules_publish(_ session: UnsafeMutableRawPointer, _ id: UInt64,
    _ data: UnsafePointer<UInt8>?, _ size: Int) -> Bool { fatalError("late sample") }
func exact_app_modules_reply(_ session: UnsafeMutableRawPointer, _ id: UInt64, _ ok: Bool,
    _ data: UnsafePointer<UInt8>?, _ size: Int) -> Bool { fatalError("late reply") }
@main struct Exercise {
  @MainActor static func main() async throws {
    let host = NSView()
    let manager = AppModuleHost.owned(by: host)
    let context = CallContext(sessionId: 1, generation: 1, owner: 1, requestId: 1, origin: .app, userActivation: false, foreground: true)
    let module = manager.module(LocalOneProvider())!
    let bytes = try await LocalOneInvoke(module, "read", context, Data(#"{"label":"!"}"#.utf8))
    precondition(String(decoding: bytes, as: UTF8.self) == #""One!""#)
    func checkRecord(_ reply: Data, _ expected: Data) throws {
      let actual = try JSONSerialization.jsonObject(with: reply) as! NSDictionary
      let record = try JSONSerialization.jsonObject(with: expected) as! NSDictionary
      precondition(actual == record)
    }
    for reading in [#"{"value":42}"#, #"{"value":null}"#] {
      let input = Data(reading.utf8)
      let reply = try await LocalOneInvoke(module, "reading", context, input)
      try checkRecord(reply, input)
    }
    for report in [
      #"{"id":"a","label":null,"flag":null,"reading":null,"samples":null,"values":[1,null]}"#,
      #"{"id":"b","label":"","flag":false,"reading":{"value":null},"samples":[0],"values":[]}"#
    ] {
      let input = Data(#"{"input":\#(report)}"#.utf8)
      let reply = try await LocalOneInvoke(module, "report", context, input)
      try checkRecord(reply, Data(report.utf8))
    }
    let echo = try await LocalOneInvoke(module, "echo", context, Data(#"{"value":"YWJj"}"#.utf8))
    precondition(String(decoding: echo, as: UTF8.self) == #""YWJj""#)
    do {
      _ = try await LocalOneInvoke(module, "echo", context, Data(#"{"value":"AB=="}"#.utf8))
      fatalError("noncanonical base64 was accepted")
    } catch {}
    let sdk = ExactSDKHost(anchor: host)
    let owner = module.context
    let request = CallContext(sessionId: 1, generation: 7, owner: 1, requestId: 2, origin: .userGesture, userActivation: true, foreground: true)
    let other = CallContext(sessionId: 1, generation: 7, owner: 2, requestId: 3, origin: .userGesture, userActivation: true, foreground: true)
    sdk.begin(request, live: { true })
    sdk.begin(other, live: { true })
    sdk.bind(owner, request, grants: [])
    sdk.bind(owner, other, grants: [])
    do {
      _ = try await owner.request(.camera,for:request)
      fatalError("camera request skipped grant check")
    } catch {}
    do {
      let _: String = try await owner.present(request) { _,_ in fatalError("presentation without a window") }
      fatalError("headless presentation")
    } catch {}
    let started=AsyncStream<Void>.makeStream()
    var pending: ExactSDKReply<String>?
    var revoked = 0
    let task = Task { @MainActor in
      try await owner.withSDKResult(request, facility: "reader") { (reply: ExactSDKReply<String>) in
        pending = reply
        started.continuation.yield(())
        return { revoked += 1 }
      }
    }
    for await _ in started.stream { break }
    precondition(pending != nil)
    do {
      let _: String = try await owner.withSDKResult(other, facility: "reader") { _ in fatalError("overlap") }
      fatalError("duplicate facility reservation")
    } catch {}
    sdk.retire(2)
    let cancelled = await task.result
    if case .success = cancelled { fatalError("retired result delivered") }
    precondition(revoked == 1 && pending!.send("late") == false)
    let answer: String = try await owner.withSDKResult(other, facility: "reader") { reply in
      precondition(reply.send("fresh") && !reply.send("duplicate"))
      return {}
    }
    precondition(answer == "fresh")
    do {
      let _: String = try await owner.withSDKResult(other, facility:"reader") { reply in
        precondition(reply.send("already queued"))
        sdk.retire(3)
        return {}
      }
      fatalError("result resumed after retirement")
    } catch ModuleCallError.cancelled(let id) { precondition(id == 3) }
    sdk.begin(other, live: { true })
    sdk.bind(owner, other, grants: [])
    do {
      let _: String = try await owner.withSDKResult(other, facility:"reader") { reply in
        precondition(reply.fail(ModuleCallError.busy(resource: "late")))
        sdk.retire(3)
        return {}
      }
      fatalError("error resumed after retirement")
    } catch ModuleCallError.cancelled(let id) { precondition(id == 3) }
    sdk.close()
    var samples = [String]()
    let latest=ExactLatestSamples<String>(module.context) { samples.append($0) }
    latest.offer("first")
    latest.offer("second")
    precondition(samples.isEmpty)
    latest.flush()
    latest.offer("third")
    latest.finish(flushing:true)
    latest.offer("late")
    latest.flush()
    precondition(samples == ["second","third"])
    let stopped=ExactLatestSamples<String>(module.context) { samples.append($0) }
    stopped.offer("cancelled")
    stopped.finish(flushing:false)
    stopped.flush()
    precondition(samples == ["second","third"])
    let terminal=try await LocalOneInvoke(module, "progress", context,Data()) { sample in
      samples.append(String(decoding:sample,as:UTF8.self))
      return true
    }
    precondition(samples.last == #""last""# && terminal == Data(#""last""#.utf8))
    let mount = NativeMount()
    var received = [String]()
    func show(_ name: String, _ generation: UInt32) {
      try! mount.configure(owner: host, parent: host, node: 1, generation: generation, payload: "local-s3-\(name)-tap-view\0{\"@exact:id\":\"panel\",\"label\":\"initial\"}") {
        _, value in received.append(value)
      }
    }
    show("one", 0)
    mount.instance!.events.message("uncommitted")
    precondition(received.isEmpty)
    manager.applied(false)
    precondition(host.subviews.isEmpty)
    show("one", 1)
    manager.applied(true)
    let old = mount.instance!
    let focus = manager.capture(tag: "local-s3-one-tap-view", id: "panel", command: "focus", args: [:])
    precondition(focus())
    show("one", 1)
    precondition(old === mount.instance)
    show("one", 2)
    manager.applied(true)
    precondition(old !== mount.instance && !focus())
    old.events.message("late")
    show("two", 2)
    manager.applied(true)
    let next = mount.instance!
    next.events.message("fresh")
    mount.teardown()
    next.events.message("late")
    AppModuleHost.detach(from: host)
    let event = try JSONSerialization.jsonObject(with: Data(received[0].utf8)) as! [String: Any]
    precondition(event["exact:event"] as? String == "changed" && event["args"] as? [String] == ["focus"])
    precondition(received.dropFirst() == ["fresh"] && host.subviews.isEmpty)
    precondition(manager.module(LocalTwoProvider()) == nil)
    let retired = SessionView()
    retired.pumpAppModules()
    let late = AppModuleHost.attached(to: retired)!
    await late.requests[42]!.value
    precondition(late.requests.isEmpty)
    AppModuleHost.detach(from: retired)

    let first = NSView(), second = NSView()
    let a = NativeMount(), b = NativeMount()
    let tag = "local-s3-one-tap-view"
    var deliveries: [Int] = []
    func bind(_ mount: NativeMount, _ owner: NSView, _ id: String, _ node: UInt32) {
      try! mount.configure(owner: owner, parent: owner, node: node, generation: 1,
          payload: tag + "\0{\"@exact:id\":\"\(id)\",\"label\":\"initial\"}") {
        _,_ in deliveries.append(Int(node))
      }
      AppModuleHost.owned(by: owner).applied(true)
    }
    func target(_ owner: NSView, _ id: String) -> () -> Bool {
      AppModuleHost.owned(by: owner).capture(tag: tag, id: id, command: "focus", args: [:])
    }
    bind(a, first, "box", 1)
    bind(b, second, "box", 2)
    let before = target(first, "box")
    precondition(before() && target(second, "box")() && deliveries == [1,2])
    bind(a, first, "renamed", 1)
    precondition(!before() && !target(first, "box")(), "old ID still accepted")
    let current = target(first, "renamed")
    precondition(current() && deliveries == [1,2,1])
    bind(b, first, "renamed", 2)
    precondition(!target(second, "box")() && !current() && !target(first, "renamed")(), "ambiguous ID")
    b.teardown()
    precondition(target(first, "renamed")() && deliveries == [1,2,1,1])
    a.teardown()
    AppModuleHost.detach(from: first)
    AppModuleHost.detach(from: second)
  }
}
"##).unwrap();
    let bin = app.join("exercise");
    let mut command = strings(&[
        "swiftc",
        "-target",
        "arm64-apple-macos14",
        "-parse-as-library",
        "-I",
        &app.display().to_string(),
        "-o",
        &bin.display().to_string(),
    ]);
    sources.push(root().join("apple/native-views/LatestSamples.swift"));
    sources.push(main);
    command.extend(sources.iter().map(|p| p.display().to_string()));
    command.extend(links);
    run_swift(&command, app).unwrap();
    crate::run(bin.to_str().unwrap(), &[]).unwrap();
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "executes the Swift frame dispatcher with a reentrant session shutdown"]
fn cancelling_a_timer_or_frame_prevents_queued_callbacks() {
    let app = tempfile::tempdir().unwrap();
    let file = app.path().join("Frames.swift");
    let source = include_str!("../../../../../modules/apple-runtime/ExactAppModules.swift");
    fs::write(
        &file,
        source.to_owned()
            + r#"
extension ExactModuleContext {
    func verify() async {
        var fired = [String]()
        let timer = after(60000) { fired.append("timer") }
        timers.values.first!.fire()
        timer.stop()
        let frame = frames { _ in fired.append("frame") }
        frame.stop()
        fireFrames(timestamp: 1)
        await withCheckedContinuation { continuation in
            Task { @MainActor in continuation.resume() }
        }
        precondition(fired.isEmpty, "delivered after stop: \(fired)")
        var count = 0
        let tickets = (0..<2).map { _ in
            frames { _ in
                count += 1
                self.close()
            }
        }
        withExtendedLifetime(tickets) { fireFrames(timestamp: 1) }
        precondition(count == 1, "callback ran after the owner closed")
    }
}
@main struct Exercise {
    @MainActor static func main() async { await ExactModuleContext().verify() }
}
"#,
    )
    .unwrap();
    let bin = app.path().join("frames");
    run_swift(
        &strings(&[
            "swiftc",
            "-swift-version",
            "6",
            "-parse-as-library",
            "-target",
            "arm64-apple-macos14",
            file.to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ]),
        app.path(),
    )
    .unwrap();
    crate::run(bin.to_str().unwrap(), &[]).unwrap();
}

#[cfg(all(test, target_os = "macos"))]
#[path = "registration_tests.rs"]
mod registration_tests;
