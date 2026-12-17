//! Typed trampolines live in the provider target with its internal provider class.
use exact_module_schema::{codegen, FieldDecl, ModuleSchema, StreamContract, TypeRef};
use std::fmt::Write;

pub const WORKER: &str = "\
void *exact_mac_calls_start(const uint8_t *, size_t, const uint8_t *, size_t, const char *, void *, void (*)(void *, bool), void (*)(void *));\n\
bool exact_mac_calls_transfer(void *, void *);\n\
bool exact_mac_calls_pump(void *, void *);\n\
void exact_mac_calls_close(void *);\n";

pub const HEADER: &str = "\
void exact_app_modules_take(void *, void *, bool, void (*)(void *, uint64_t, uint64_t, uint64_t, uint64_t, bool, const uint8_t *, size_t, const uint8_t *, size_t), void (*)(void *, uint64_t));\n\
bool exact_app_modules_live(void *, uint64_t);\n\
bool exact_app_modules_publish(void *, uint64_t, const uint8_t *, size_t);\n\
bool exact_app_modules_reply(void *, uint64_t, bool, const uint8_t *, size_t);\n";

fn record(schema: &ModuleSchema, fields: &[FieldDecl], depth: usize) -> Option<String> {
    let layout = fields
        .iter()
        .filter_map(|field| {
            let value = layout(schema, &field.ty, depth)?;
            Some(format!("{:?}: {value}", field.name))
        })
        .collect::<Vec<_>>();
    (!layout.is_empty()).then(|| format!(".record([{}])", layout.join(", ")))
}

fn layout(schema: &ModuleSchema, ty: &TypeRef, depth: usize) -> Option<String> {
    match ty {
        TypeRef::Bytes { .. } => Some(".bytes".into()),
        TypeRef::Option { inner } => layout(schema, inner, depth),
        TypeRef::List { item, .. } => {
            layout(schema, item, depth).map(|child| format!(".list({child})"))
        }
        TypeRef::Named { name } if depth < schema.shapes.len() => {
            let shape = schema.shapes.iter().find(|s| s.name == *name)?;
            record(schema, &shape.fields, depth + 1)
        }
        _ => None,
    }
}

pub(super) fn input(schema: &ModuleSchema, fields: &[FieldDecl]) -> String {
    match record(schema, fields, 0) {
        Some(layout) => format!("ExactByteLayout{layout}.transcode(bytes, toProvider: true)"),
        None => "bytes".into(),
    }
}

pub(super) fn encode(schema: &ModuleSchema, ty: &TypeRef) -> String {
    let json = "JSONEncoder().encode(result)";
    match layout(schema, ty, 0) {
        Some(layout) => format!("ExactByteLayout{layout}.transcode({json}, toProvider: false)"),
        None => json.to_string(),
    }
}

fn codable_record(name: &str, fields: &[FieldDecl], out: &mut String) {
    if !fields
        .iter()
        .any(|f| f.optional || matches!(f.ty, TypeRef::Option { .. }))
    {
        writeln!(out, "extension {name}: Codable {{}}").unwrap();
        return;
    }
    // Synthesized Encodable omits nil properties. A record has every key,
    // with null for an empty option. Decodable still supplies CodingKeys.
    writeln!(out, "extension {name}: Codable {{").unwrap();
    out.push_str(
        "  public func encode(to encoder: Swift.Encoder) throws {
    var fields = encoder.container(keyedBy: CodingKeys.self)
",
    );
    for field in fields {
        let key = &field.name;
        writeln!(out, "    try fields.encode(self.{key}, forKey: .{key})").unwrap();
    }
    out.push_str("  }\n}\n");
}

pub(super) fn adapter(schema: &ModuleSchema, module: &str, stem: &str, out: &mut String) {
    let types = codegen::reachable_types(schema, &["core"]);
    for shape in types.shapes {
        codable_record(&shape.name, &shape.fields, out);
    }
    for e in types.enums {
        writeln!(out, "extension {}: Codable {{}}", e.name).unwrap();
    }
    if schema.operations.is_empty()
        && schema.published_values.is_empty()
        && schema.streams.is_empty()
    {
        return;
    }
    let args = |name: &str| format!("{module}_{}Args", codegen::pascal_slug(name));
    for op in &schema.operations {
        writeln!(out, "extension {}: Decodable {{}}", args(&op.name)).unwrap();
    }
    writeln!(out,r#"
@MainActor public func {module}Invoke(_ instance: ExactModule, _ name: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool = {{ _ in false }}) async throws -> Data {{
  guard let provider = instance as? {stem}Module else {{ throw ModuleCallError.declaredRefusal(reason: "wrong provider") }}
  switch name {{"#).unwrap();
    for op in &schema.operations {
        let name = &op.name;
        let arg = args(name);
        let result = codegen::swift_type(&op.result, false);
        let input = input(schema, &op.args);
        let activation = if op.requires_user_activation {
            r#"    guard context.userActivation && context.foreground else { throw ModuleCallError.declaredRefusal(reason: "Presentation needs a foreground user action") }
"#
        } else {
            ""
        };
        writeln!(
            out,
            r#"  case {name:?}:
{activation}    let args = try JSONDecoder().decode({arg}.self, from: {input})
    try args.validate()
    let call: (CallContext, {arg}) async throws -> {result} = provider.{name}(context:args:)"#
        )
        .unwrap();
        if op.result == TypeRef::Unit {
            out.push_str("    try await call(context, args)\n    return Data(\"null\".utf8)\n");
        } else {
            writeln!(
                out,
                "    let result = try await call(context, args)\n    return try {}",
                encode(schema, &op.result)
            )
            .unwrap();
        }
    }
    for stream in &schema.streams {
        let item = codegen::swift_type(&stream.item, false);
        let name = &stream.name;
        let output = encode(schema, &stream.item);
        let source = if matches!(stream.contract, StreamContract::LatestValue { .. }) {
            format!("let (stream, producer) = ExactLatestSamples<{item}>.observe(provider.{name}(context: context), provider.context)\n    defer {{ producer.cancel() }}")
        } else {
            format!("let stream: AsyncStream<{item}> = provider.{name}(context: context)")
        };
        writeln!(
            out,
            r#"  case {name:?}:
    {source}
    var last: Data?
    for await result in stream {{
      try Task.checkCancellation()
      let sample = try {output}
      guard publish(sample) else {{ throw CancellationError() }}
      last = sample
    }}
    guard let last else {{ throw ModuleCallError.declaredRefusal(reason: "empty stream") }}
    return last"#
        )
        .unwrap();
    }
    for value in &schema.published_values {
        let result = codegen::swift_type(&value.ty, false);
        let name = &value.name;
        let output = encode(schema, &value.ty);
        writeln!(
            out,
            r#"  case {name:?}:
    let result: {result} = provider.{name}
    return try {output}"#
        )
        .unwrap();
    }
    out.push_str("  default: throw ModuleCallError.declaredRefusal(reason: name)\n  }\n}\n");
    if schema
        .streams
        .iter()
        .any(|stream| matches!(stream.contract, StreamContract::LatestValue { .. }))
    {
        out.push_str(include_str!("../../../../native-views/LatestSamples.swift"));
    }
}

pub(super) struct Operation {
    pub(super) key: String,
    pub(super) module: String,
    pub(super) name: String,
    pub(super) grants: String,
}

// This file belongs to the host. Only the session owner may acquire a live instance
// and bind its grants. The registration library never sees AppModuleHost.
pub(super) const HOST: &str = r#"import Foundation
import struct ExactModules.CallContext
@MainActor func invokeAppModule(_ host: AppModuleHost, _ target: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool = { _ in false }) async throws -> Data {
  try await invokeRegisteredModule({ type, grants in
    guard let provider = host.module(type) else { return nil }
    (host.services as? ExactSDKHost)?.bind(provider.context, context, grants: grants)
    return provider
  }, target, context, bytes, publish)
}
"#;

pub(super) fn registry(entries: &[Operation], commands: &str, separate: bool, out: &mut String) {
    let mut operations = String::new();
    for Operation {
        key,
        module,
        name,
        grants,
    } in entries
    {
        writeln!(operations, "  case {key:?}:").unwrap();
        if separate {
            writeln!(
                operations,
                "    if let provider = resolve({module}Provider(), [{grants}]) {{"
            )
            .unwrap();
        } else {
            writeln!(
                operations,
                r#"    if let provider = host.module({module}Provider()) {{
      (host.services as? ExactSDKHost)?.bind(provider.context, context, grants: [{grants}])"#
            )
            .unwrap();
        }
        writeln!(
            operations,
            r#"      return try await {module}Invoke(provider, {name:?}, context, bytes, publish)
    }}"#
        )
        .unwrap();
    }
    let (imports, access, entry, default) = if separate {
        ("import ExactModules", "@inline(never) public ",
        "invokeRegisteredModule(_ resolve: @MainActor (ExactModule.Type, Set<String>) -> ExactModule?", "")
    } else {
        (
            "import struct ExactModules.CallContext\nimport enum ExactModules.ModuleCallError",
            "",
            "invokeAppModule(_ host: AppModuleHost",
            " = { _ in false }",
        )
    };
    writeln!(out,r#"
import Foundation
{imports}
{access}func appModuleCommand(_ target: String) -> (String, String)? {{
  switch target {{
{commands}
  default: return nil
  }}
}}

@MainActor {access}func {entry}, _ target: String, _ context: CallContext, _ bytes: Data, _ publish: @MainActor (Data) -> Bool{default}) async throws -> Data {{
  switch target {{
{operations}
  default: break
  }}
  throw ModuleCallError.declaredRefusal(reason: target)
}}"#).unwrap();
}

pub const VIEW_ONLY_ACK:&str = "@MainActor func completeModuleCommands(_ view: SessionView, _ accepted: Bool) { AppModuleHost.attached(to: view)?.applied(accepted) }\n";

pub(crate) fn pump(modules: bool, js: bool, views: bool, out: &mut String) {
    if views {
        out.push_str(super::NATIVE_VIEW_HOOKS);
        if !modules {
            out.push_str(VIEW_ONLY_ACK);
        }
    } else if modules {
        out.push_str("@MainActor func disposeNativeViews(_ view: SessionView) { AppModuleHost.detach(from: view) }\n");
    }

    match (modules,js) {
        (true,true) => out.push_str(r#"
@MainActor func pumpIbexCarrier(_ view: SessionView) -> Bool {
  guard let session = view.session else { return false }
  for _ in 0..<2 {
    view.pumpAppModules()
    if let worker = IbexCarrierHost.attached(to: view), !worker.pump(session) {
      view.refuse("The app worker stopped. Reopen this screen.")
      break
    }
  }
  return false
}
"#),
        (true,false) => out.push_str("@MainActor func pumpIbexCarrier(_ view: SessionView) -> Bool { view.pumpAppModules(); return false }\n"),
        (false,true) => out.push_str("func pumpIbexCarrier(_ view: SessionView) -> Bool { IbexCarrierHost.attached(to: view)?.pumpSession(view.session) ?? false }\n"),
        (false,false) => {}
    }
}
