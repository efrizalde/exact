//! Build/dev-time TypeScript/ES module compiler targeting verified `ibex3` `.ibc` bytecode
//! (`LLP 1208` D4; kept out of production mobile runtime binaries per P9).
#![forbid(unsafe_code)]

use exact_js_api::{BytecodeFormat, CompiledModule, RuntimeFault};
use exact_js_prelude::check_forbidden_globals;
use ibex_compile::{
    compile_module_with_exports, compile_with_resolver, CompileLimits, CompileOptions,
    ModuleFormat, ModuleResolver, ResolveError, ResolveRequest, ResolvedModule,
};
use std::ops::Range;

fn invalid_bytecode(detail: impl Into<String>) -> RuntimeFault {
    RuntimeFault::InvalidBytecode {
        detail: detail.into(),
    }
}

/// Compile a TypeScript or JavaScript ES module source string into verified `ibex3` `.ibc`
/// bytecode whose entry function returns its exports namespace object directly.
pub fn compile_module(module_name: &str, source: &str) -> Result<CompiledModule, RuntimeFault> {
    check_forbidden_globals(source)?;
    let is_ts = module_name.ends_with(".ts")
        || module_name.ends_with(".tsx")
        || module_name.ends_with(".mts");
    let opts = CompileOptions {
        is_typescript: is_ts,
        filename: module_name.to_string(),
        return_module_namespace: true,
        ..CompileOptions::default()
    };
    let bytes = compile_module_with_exports(source, &opts)
        .map_err(|e| invalid_bytecode(format!("ibex-compile failed for {module_name}: {e}")))?;
    Ok(CompiledModule {
        name: module_name.to_string(),
        format: BytecodeFormat::Ibex,
        bytes,
    })
}

/// Only a request for a dependency after type erasure selects the app bundler.
#[derive(Debug)]
pub enum AppEntry {
    Standalone(Vec<u8>),
    NeedsBundle(String),
}

pub fn compile_app_entry(source: &str) -> Result<AppEntry, RuntimeFault> {
    struct Entry<'a> {
        source: &'a str,
        dependency: Option<String>,
    }
    impl ModuleResolver for Entry<'_> {
        fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
            if req.importer_id.is_some() {
                if req.import_kind != ibex_compile::ImportKind::Esm {
                    return Err(ResolveError::new(format!(
                        "unsupported app import {:?}",
                        req.specifier
                    )));
                }
                self.dependency = Some(req.specifier.to_owned());
                return Err(ResolveError::new("app dependency needs bundling"));
            }
            Ok(esm(req.specifier, self.source))
        }
    }

    check_forbidden_globals(source)?;
    let opts = CompileOptions {
        filename: "app.ts".into(),
        is_typescript: true,
        return_module_namespace: true,
        ..CompileOptions::default()
    };
    let mut entry = Entry {
        source,
        dependency: None,
    };
    let result = compile_with_resolver("app.ts", &mut entry, &opts);
    match (result, entry.dependency) {
        (Ok(mut bytes), _) => {
            exact_js_prelude::admit_standalone(source)?.append_to(&mut bytes);
            Ok(AppEntry::Standalone(bytes))
        }
        (Err(_), Some(path)) => Ok(AppEntry::NeedsBundle(path)),
        (Err(e), None) => Err(invalid_bytecode(format!(
            "ibex-compile failed for app.ts: {e}"
        ))),
    }
}

fn esm(id: &str, source: &str) -> ResolvedModule {
    ResolvedModule {
        id: id.to_owned(),
        source: source.to_owned(),
        format: ModuleFormat::Esm,
        package_id: "app".into(),
        side_effects: true,
        inject_globals: Vec::new(),
    }
}

/// A formatted Rolldown/esbuild bundle that has passed native admission, with its export metadata.
///
/// Matches the admission contract used by `exact-engine-js-carrier`.
pub struct BundleInput<'a> {
    source: &'a str,
    range: Range<usize>,
}

impl<'a> BundleInput<'a> {
    pub fn admit(
        source: &'a str,
        range: Range<usize>,
        bindings: &'a [(String, String)],
    ) -> Result<Self, RuntimeFault> {
        check_forbidden_globals(source)?;
        if !source
            .get(range.clone())
            .is_some_and(|clause| clause.starts_with("export {") && clause.ends_with("};"))
        {
            return Err(invalid_export_range());
        }
        for (_, local) in bindings {
            check_forbidden_globals(local)?;
        }
        Ok(Self { source, range })
    }
}

/// Compile an admitted ES bundle into verified `ibex3` `.ibc` bytecode whose entry returns
/// the frozen ES module exports namespace object directly (`return_module_namespace = true`).
pub fn compile_bundle(
    module_name: &str,
    input: &BundleInput<'_>,
    range: Option<Range<usize>>,
) -> Result<CompiledModule, RuntimeFault> {
    let expected_range = range.ok_or_else(missing_export_range)?;
    if expected_range != input.range {
        return Err(invalid_export_range());
    }
    let opts = CompileOptions {
        is_typescript: false,
        filename: module_name.to_string(),
        return_module_namespace: true,
        ..CompileOptions::default()
    };
    let bytes = compile_module_with_exports(input.source, &opts)
        .map_err(|e| invalid_bytecode(format!("ibex-compile failed for {module_name}: {e}")))?;
    Ok(CompiledModule {
        name: module_name.to_string(),
        format: BytecodeFormat::Ibex,
        bytes,
    })
}

/// The most function units a package graph may compile to: the `.ibc` function index's
/// 16-bit range. A pinned SDK bundle (the effect fixture has 19,084) passes the default
/// 8,192 that bounds an app's own module.
pub const PACKAGE_MAX_FUNCTIONS: usize = 1 << 16;

/// Compile an in-memory ES module graph into verified `ibex3` `.ibc` bytecode whose entry
/// returns `entry`'s exports namespace. Each import specifier names a module of `modules`
/// exactly, as `(specifier, source)`; any other import is refused. Package bundles are
/// compiled as written: it skips app admission (`check_forbidden_globals`, which
/// `compile_module` applies), so it serves conformance runs and tooling over pinned
/// packages, never an app's own code.
pub fn compile_module_graph(
    entry: &str,
    modules: &[(&str, &str)],
) -> Result<CompiledModule, RuntimeFault> {
    struct Graph<'a>(&'a [(&'a str, &'a str)]);
    impl ModuleResolver for Graph<'_> {
        fn resolve(&mut self, req: ResolveRequest<'_>) -> Result<ResolvedModule, ResolveError> {
            let (id, source) = self
                .0
                .iter()
                .find(|(id, _)| *id == req.specifier)
                .ok_or_else(|| ResolveError::new(format!("no module {:?}", req.specifier)))?;
            Ok(esm(id, source))
        }
    }
    let opts = CompileOptions {
        filename: entry.to_string(),
        return_module_namespace: true,
        limits: CompileLimits {
            max_functions: PACKAGE_MAX_FUNCTIONS,
            ..CompileLimits::default()
        },
        ..CompileOptions::default()
    };
    let bytes = compile_with_resolver(entry, &mut Graph(modules), &opts)
        .map_err(|e| invalid_bytecode(format!("ibex-compile failed for {entry}: {e}")))?;
    Ok(CompiledModule {
        name: entry.to_string(),
        format: BytecodeFormat::Ibex,
        bytes,
    })
}

fn invalid_export_range() -> RuntimeFault {
    invalid_bytecode("export range must name the parsed export clause; rebuild app.ts")
}

fn missing_export_range() -> RuntimeFault {
    invalid_bytecode("missing export range; compile the verified TypeScript bundle")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_runtime_dependencies_select_the_app_bundler() {
        let source = "import type { T } from './types'; export const a: T = 1;";
        let AppEntry::Standalone(bytes) = compile_app_entry(source).unwrap() else {
            panic!("type imports do not need the toolchain");
        };
        assert_eq!(bytes, compile_module("app.ts", source).unwrap().bytes);
        for source in ["import './data';", "export { load } from './data';"] {
            assert!(
                matches!(compile_app_entry(source).unwrap(), AppEntry::NeedsBundle(id) if id == "./data")
            );
        }
        assert!(compile_app_entry("export const broken = ;").is_err());
        assert!(compile_app_entry("export const lazy = () => import('./other');").is_err());
        assert!(matches!(
            compile_app_entry("import './data'; export const x = window;"),
            Err(RuntimeFault::ForbiddenGlobal { .. })
        ));
    }

    #[test]
    fn seeded_compile_module_refuses_escaped_quote_forbidden_global_bypass() {
        let src = r#"const s = "\""; export function run() { return window; }"#;
        let err = compile_module("bypass.ts", src).expect_err("escaped-quote bypass must fail");
        assert!(
            matches!(err, RuntimeFault::ForbiddenGlobal { ref name } if name == "window"),
            "expected ForbiddenGlobal(window), got {err:?}"
        );
    }

    #[test]
    fn seeded_standalone_entry_checks_app_admission() {
        for expr in [
            "Date.now()",
            "crypto.randomUUID()",
            "Math.random()",
            "a[key]",
        ] {
            let src = format!("export function run(a: any, key: string) {{ return {expr}; }}");
            assert!(compile_app_entry(&src).is_err(), "{expr}");
        }

        let granted = r#"export const grants = `clock
crypto.random`;
export function run() { return Date.now() + crypto.randomUUID(); }"#;
        let AppEntry::Standalone(bytes) = compile_app_entry(granted).unwrap() else {
            panic!("no imports");
        };
        let expected = compile_module("app.ts", granted)
            .unwrap()
            .with_grants(exact_js_api::StatelessGrants::BOTH);
        assert_eq!(bytes, expected.bytes);
        assert!(compile_app_entry("export const grants = getGrants();").is_err());
    }
}
