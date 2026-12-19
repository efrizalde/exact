//! Multi-target typed code generator from one Contract-typed schema
//! (LLP 1172.008 E3, E8, E13).
//!
//! Emits Swift 6, Kotlin, Rust, TypeScript `.d.ts` + JS unit-test mock harness,
//! `exact vocab` entries, Markdown reference docs, and `buildServer.json` BSP metadata.

use crate::{
    EnumDecl, ExecutionAffinity, FieldDecl, ModuleSchema, OperationDecl, ShapeDecl, TypeRef,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedFile {
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabEntry {
    pub package_id: String,
    pub kind: String,
    pub name: String,
    pub slice: String,
    pub doc: String,
}

/// The enums and shapes a set of slices reaches, each in schema declaration order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReachableTypes<'a> {
    pub enums: Vec<&'a EnumDecl>,
    pub shapes: Vec<&'a ShapeDecl>,
}

impl ReachableTypes<'_> {
    pub fn is_empty(&self) -> bool {
        self.enums.is_empty() && self.shapes.is_empty()
    }
}

/// The enums and shapes `slices` reach: each type named by their operations (arguments,
/// result and callbacks), published values, streams and views, and each type named by a
/// field of a reached shape, to a fixed point. This is a slice's type projection in its
/// `target_schema_digest` too, so a type no requested slice reaches is neither generated
/// nor hashed for it (P9).
pub fn reachable_types<'a>(schema: &'a ModuleSchema, slices: &[&str]) -> ReachableTypes<'a> {
    let wanted = |slice: &String| slices.contains(&slice.as_str());
    let mut pending: Vec<&TypeRef> = Vec::new();
    for op in schema.operations.iter().filter(|o| wanted(&o.slice)) {
        pending.extend(op.args.iter().map(|f| &f.ty));
        pending.push(&op.result);
        for cb in &op.callbacks {
            pending.extend(cb.args.iter().map(|f| &f.ty));
            pending.push(&cb.result);
        }
    }
    for pv in schema.published_values.iter().filter(|p| wanted(&p.slice)) {
        pending.push(&pv.ty);
    }
    for st in schema.streams.iter().filter(|s| wanted(&s.slice)) {
        pending.push(&st.item);
    }
    for v in schema.views.iter().filter(|v| wanted(&v.slice)) {
        pending.extend(v.props.iter().map(|f| &f.ty));
        for c in &v.commands {
            pending.extend(c.args.iter().map(|f| &f.ty));
        }
        pending.extend(v.events.iter().map(|e| &e.payload));
    }
    let shapes: BTreeMap<&str, &ShapeDecl> =
        schema.shapes.iter().map(|s| (s.name.as_str(), s)).collect();
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        match ty {
            TypeRef::Named { name } => {
                if reached.insert(name) {
                    if let Some(shape) = shapes.get(name.as_str()) {
                        pending.extend(shape.fields.iter().map(|f| &f.ty));
                    }
                }
            }
            TypeRef::Option { inner } => pending.push(inner),
            TypeRef::List { item, .. } => pending.push(item),
            _ => {}
        }
    }
    ReachableTypes {
        enums: (schema.enums.iter())
            .filter(|e| reached.contains(e.name.as_str()))
            .collect(),
        shapes: (schema.shapes.iter())
            .filter(|s| reached.contains(s.name.as_str()))
            .collect(),
    }
}

/// Refuses an empty slice list, a slice `schema` does not declare and a slice named twice.
fn declared_slices(schema: &ModuleSchema, slices: &[&str]) -> Result<(), String> {
    let package = &schema.package_id;
    if slices.is_empty() {
        return Err(format!("{package}: name at least one slice to generate"));
    }
    for (i, slice) in slices.iter().enumerate() {
        if schema.slice(slice).is_none() {
            let declared: Vec<&str> = schema.slices.iter().map(|s| s.name.as_str()).collect();
            return Err(format!(
                "{package} declares no slice `{slice}`; its slices are: {}",
                declared.join(", ")
            ));
        }
        if slices[..i].contains(slice) {
            return Err(format!("{package}: slice `{slice}` is named twice"));
        }
    }
    Ok(())
}

fn operations<'a>(schema: &'a ModuleSchema, slice: &str) -> Vec<&'a OperationDecl> {
    (schema.operations.iter())
        .filter(|o| o.slice == slice)
        .collect()
}

fn args_name(type_prefix: &str, op: &OperationDecl) -> String {
    format!("{type_prefix}_{}Args", pascal_ident(&op.name))
}

fn callback_name(type_prefix: &str, op: &OperationDecl, callback: &str) -> String {
    format!(
        "{type_prefix}_{}_{}Callback",
        pascal_ident(&op.name),
        pascal_ident(callback)
    )
}

fn interface_name(type_prefix: &str, slice: &str) -> String {
    format!("{type_prefix}{}Slice", pascal_slug(slice))
}

/// Each top-level name a Kotlin or Swift build of `slices` declares, with what it is
/// generated from: the enums and shapes in `types`, and each slice's argument types,
/// callback handles and interface.
fn native_declarations(
    schema: &ModuleSchema,
    slices: &[&str],
    types: &ReachableTypes,
) -> Vec<(String, String)> {
    let type_prefix = pascal_slug(&schema.package_id);
    let mut names: Vec<(String, String)> = Vec::new();
    names.extend(
        types
            .enums
            .iter()
            .map(|e| (e.name.clone(), format!("enum `{}`", e.name))),
    );
    names.extend(
        types
            .shapes
            .iter()
            .map(|s| (s.name.clone(), format!("shape `{}`", s.name))),
    );
    for slice in slices {
        for op in operations(schema, slice) {
            let source = format!("slice `{slice}` operation `{}`", op.name);
            names.push((args_name(&type_prefix, op), format!("{source} arguments")));
            for cb in &op.callbacks {
                let handle = callback_name(&type_prefix, op, &cb.name);
                names.push((handle, format!("{source} callback `{}`", cb.name)));
            }
        }
        let interface = interface_name(&type_prefix, slice);
        names.push((interface, format!("slice `{slice}` interface")));
    }
    names
}

/// Refuses two sources that generate one name: a top-level declaration, or a file path.
fn distinct(package: &str, what: &str, names: &[(String, String)]) -> Result<(), String> {
    let mut first: BTreeMap<&str, &str> = BTreeMap::new();
    let mut clashes = Vec::new();
    for (name, source) in names {
        if let Some(earlier) = first.insert(name, source) {
            clashes.push(format!(
                "{earlier} and {source} both generate {what} `{name}`"
            ));
            first.insert(name, earlier);
        }
    }
    if clashes.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{package}: {}; rename one of each pair",
        clashes.join("; ")
    ))
}

fn types_label(slices: &[&str]) -> String {
    format!("types of slices: {}", slices.join(", "))
}

/// One target language's file layout and emitters, shared by its single-slice and package
/// generators.
struct Native<'a> {
    path: fn(&ModuleSchema, &str) -> String,
    header: &'a dyn Fn(&str) -> String,
    types: fn(&mut String, &ReachableTypes),
    slice: fn(&mut String, &ModuleSchema, &str),
}

fn native_slice(
    schema: &ModuleSchema,
    slice: &str,
    native: &Native,
) -> Result<GeneratedFile, String> {
    declared_slices(schema, &[slice])?;
    let types = reachable_types(schema, &[slice]);
    let names = native_declarations(schema, &[slice], &types);
    distinct(&schema.package_id, "the declaration", &names)?;
    let mut out = (native.header)(&format!("slice: {slice}"));
    (native.types)(&mut out, &types);
    (native.slice)(&mut out, schema, slice);
    Ok(GeneratedFile {
        relative_path: (native.path)(schema, slice),
        content: out,
    })
}

fn native_package(
    schema: &ModuleSchema,
    slices: &[&str],
    native: &Native,
) -> Result<Vec<GeneratedFile>, String> {
    declared_slices(schema, slices)?;
    let types = reachable_types(schema, slices);
    let names = native_declarations(schema, slices, &types);
    distinct(&schema.package_id, "the declaration", &names)?;
    let mut files = Vec::with_capacity(slices.len() + 1);
    if !types.is_empty() {
        let mut out = (native.header)(&types_label(slices));
        (native.types)(&mut out, &types);
        let path = (native.path)(schema, "types");
        files.push((path, out, "the shared types file".to_string()));
    }
    for slice in slices {
        let mut out = (native.header)(&format!("slice: {slice}"));
        (native.slice)(&mut out, schema, slice);
        files.push((
            (native.path)(schema, slice),
            out,
            format!("slice `{slice}`"),
        ));
    }
    let paths: Vec<(String, String)> = (files.iter())
        .map(|(path, _, source)| (path.clone(), source.clone()))
        .collect();
    distinct(&schema.package_id, "the file", &paths)?;
    Ok(files
        .into_iter()
        .map(|(relative_path, content, _)| GeneratedFile {
            relative_path,
            content,
        })
        .collect())
}

/// Generates Swift 6 (`-swift-version 6`) strict-concurrency typed stubs importing
/// `module_alias` (`ExactModules` or `ExactModules_<ToolchainABI>`) for one slice, with the
/// enums and shapes it reaches ([`reachable_types`]) and no other. Two slices of one package
/// compiled into one target take [`generate_swift6_package`] instead, which declares each
/// type once. Refuses two sources of one top-level name.
/// Contains zero `[String: Any]` dictionaries and zero mutable `static var`.
pub fn generate_swift6(
    schema: &ModuleSchema,
    slice: &str,
    module_alias: &str,
) -> Result<GeneratedFile, String> {
    let header = |label: &str| swift_header(schema, label, module_alias);
    native_slice(schema, slice, &swift_native(&header))
}

/// Generates one Swift target for `slices` of one package: `{prefix}_types.swift` declares
/// each enum and shape the slices reach, once (omitted when they reach none), and
/// `{prefix}_{slice}.swift` holds each slice's argument structs, callback handles and
/// protocol. Refuses an empty, unknown or repeated slice name, two sources of one top-level
/// name, and a slice whose file is the types file.
pub fn generate_swift6_package(
    schema: &ModuleSchema,
    slices: &[&str],
    module_alias: &str,
) -> Result<Vec<GeneratedFile>, String> {
    let header = |label: &str| swift_header(schema, label, module_alias);
    native_package(schema, slices, &swift_native(&header))
}

fn swift_native<'a>(header: &'a dyn Fn(&str) -> String) -> Native<'a> {
    Native {
        path: swift_path,
        header,
        types: emit_swift_types,
        slice: emit_swift_slice,
    }
}

fn swift_path(schema: &ModuleSchema, stem: &str) -> String {
    format!(
        "generated/swift/{}_{stem}.swift",
        pascal_slug(&schema.package_id)
    )
}

fn swift_header(schema: &ModuleSchema, label: &str, module_alias: &str) -> String {
    let mut out = String::new();
    writeln!(
        out,
        "// Generated by exact-module-schema for {} ({label}).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "// Do not edit by hand (LLP 1172.008 E3, P15).").unwrap();
    writeln!(out, "import {module_alias}\n").unwrap();
    out
}

fn emit_swift_types(out: &mut String, types: &ReachableTypes) {
    for e in &types.enums {
        emit_swift_enum(out, e);
    }
    for s in &types.shapes {
        emit_swift_shape(out, s);
    }
}

/// The argument structs, callback handles and protocol of `slice`.
fn emit_swift_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = pascal_slug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let arg_ty = args_name(&type_prefix, op);
        writeln!(out, "public struct {arg_ty}: Sendable, Equatable {{").unwrap();
        for f in &op.args {
            let swift_ty = swift_type(&f.ty, f.optional);
            writeln!(out, "    public let {}: {swift_ty}", f.name).unwrap();
        }
        write!(out, "    public init(").unwrap();
        for (i, f) in op.args.iter().enumerate() {
            if i > 0 {
                write!(out, ", ").unwrap();
            }
            let swift_ty = swift_type(&f.ty, f.optional);
            write!(out, "{}: {swift_ty}", f.name).unwrap();
        }
        writeln!(out, ") {{").unwrap();
        for f in &op.args {
            writeln!(out, "        self.{} = {}", f.name, f.name).unwrap();
        }
        writeln!(out, "    }}").unwrap();
        writeln!(out, "    public func validate() throws {{").unwrap();
        for f in &op.args {
            emit_swift_validation(out, &f.name, &f.ty, f.optional);
        }
        writeln!(out, "    }}").unwrap();
        writeln!(out, "}}\n").unwrap();

        for cb in &op.callbacks {
            let cb_handle = callback_name(&type_prefix, op, &cb.name);
            writeln!(out, "public struct {cb_handle}: Sendable {{").unwrap();
            writeln!(out, "    public let authority: CallbackAuthority").unwrap();
            writeln!(out, "    public let budgetMs: UInt32 = {}", cb.budget_ms).unwrap();
            writeln!(out, "    public init(authority: CallbackAuthority) {{").unwrap();
            writeln!(out, "        self.authority = authority").unwrap();
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}\n").unwrap();
        }
    }

    let proto = interface_name(&type_prefix, slice);
    writeln!(
        out,
        "public protocol {proto}: ExactModuleSlice, Sendable {{"
    )
    .unwrap();
    for op in &ops {
        let arg_ty = args_name(&type_prefix, op);
        let ret_ty = swift_type(&op.result, false);
        if op.affinity == ExecutionAffinity::Main {
            writeln!(out, "    @MainActor").unwrap();
        }
        writeln!(
            out,
            "    func {}(context: CallContext, args: {arg_ty}) async throws -> {ret_ty}",
            op.name
        )
        .unwrap();
    }
    writeln!(out, "    func destroy(sessionId: UInt64) async").unwrap();
    writeln!(out, "}}").unwrap();
}

fn emit_swift_enum(out: &mut String, e: &EnumDecl) {
    writeln!(
        out,
        "public enum {}: String, Sendable, Equatable, CaseIterable {{",
        e.name
    )
    .unwrap();
    for m in &e.members {
        let case_name = swift_case_ident(m);
        writeln!(out, "    case {case_name} = {:?}", m).unwrap();
    }
    writeln!(out, "}}\n").unwrap();
}

fn emit_swift_shape(out: &mut String, s: &ShapeDecl) {
    writeln!(out, "public struct {}: Sendable, Equatable {{", s.name).unwrap();
    for f in &s.fields {
        writeln!(
            out,
            "    public let {}: {}",
            f.name,
            swift_type(&f.ty, f.optional)
        )
        .unwrap();
    }
    write!(out, "    public init(").unwrap();
    for (i, f) in s.fields.iter().enumerate() {
        if i > 0 {
            write!(out, ", ").unwrap();
        }
        write!(out, "{}: {}", f.name, swift_type(&f.ty, f.optional)).unwrap();
    }
    writeln!(out, ") {{").unwrap();
    for f in &s.fields {
        writeln!(out, "        self.{} = {}", f.name, f.name).unwrap();
    }
    writeln!(out, "    }}").unwrap();
    writeln!(out, "}}\n").unwrap();
}

fn emit_swift_validation(out: &mut String, name: &str, ty: &TypeRef, optional: bool) {
    let indent = if optional { "            " } else { "        " };
    let val = if optional { "v" } else { name };
    let mut checks = String::new();
    match ty {
        TypeRef::Int { min, max } => {
            if let Some(lo) = min {
                writeln!(
                    checks,
                    "{indent}if {val} < {lo} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"below minimum {lo}\") }}",
                    name
                )
                .unwrap();
            }
            if let Some(hi) = max {
                writeln!(
                    checks,
                    "{indent}if {val} > {hi} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"above maximum {hi}\") }}",
                    name
                )
                .unwrap();
            }
        }
        TypeRef::Float { min, max } => {
            writeln!(
                checks,
                "{indent}if !{val}.isFinite {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"must be finite\") }}",
                name
            )
            .unwrap();
            if let Some(lo) = min {
                writeln!(
                    checks,
                    "{indent}if {val} < {lo} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"below minimum {lo}\") }}",
                    name
                )
                .unwrap();
            }
            if let Some(hi) = max {
                writeln!(
                    checks,
                    "{indent}if {val} > {hi} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"above maximum {hi}\") }}",
                    name
                )
                .unwrap();
            }
        }
        TypeRef::String {
            max_bytes: Some(max),
        } => {
            writeln!(
                checks,
                "{indent}if {val}.utf8.count > {max} {{ throw ModuleCallError.invalidArgument(field: {:?}, detail: \"exceeds {max} bytes\") }}",
                name
            )
            .unwrap();
        }
        _ => {}
    }
    if !checks.is_empty() {
        if optional {
            writeln!(out, "        if let v = {name} {{").unwrap();
            out.push_str(&checks);
            writeln!(out, "        }}").unwrap();
        } else {
            out.push_str(&checks);
        }
    }
}

pub fn swift_type(ty: &TypeRef, optional: bool) -> String {
    let base = match ty {
        TypeRef::Unit => "Void".into(),
        TypeRef::Bool => "Bool".into(),
        TypeRef::Int { .. } => "Int64".into(),
        TypeRef::Float { .. } => "Double".into(),
        TypeRef::String { .. } => "String".into(),
        TypeRef::Bytes { .. } => "[UInt8]".into(),
        TypeRef::Option { inner } => format!("{}?", swift_type(inner, false)),
        TypeRef::List { item, .. } => format!("[{}]", swift_type(item, false)),
        TypeRef::Handle { .. } => "ModuleHandleRef".into(),
        TypeRef::Named { name } => name.clone(),
    };
    if optional && !base.ends_with('?') {
        format!("{base}?")
    } else {
        base
    }
}

/// Generates typed Kotlin bindings for one slice, with zero `JSONObject` hand-parsing and
/// direct push callbacks, and the enums and shapes it reaches ([`reachable_types`]) and no
/// other. Two slices of one package compiled into one app take [`generate_kotlin_package`]
/// instead, which declares each type once. Refuses two sources of one top-level name.
pub fn generate_kotlin(schema: &ModuleSchema, slice: &str) -> Result<GeneratedFile, String> {
    let header = |label: &str| kotlin_header(schema, label);
    native_slice(schema, slice, &kotlin_native(&header))
}

/// Generates one Kotlin package for `slices` of one package: `{prefix}_types.kt` declares
/// each enum and shape the slices reach, once (omitted when they reach none), and
/// `{prefix}_{slice}.kt` holds each slice's argument classes, callback handles and
/// interface. Refuses an empty, unknown or repeated slice name, two sources of one top-level
/// name, and a slice whose file is the types file.
pub fn generate_kotlin_package(
    schema: &ModuleSchema,
    slices: &[&str],
) -> Result<Vec<GeneratedFile>, String> {
    let header = |label: &str| kotlin_header(schema, label);
    native_package(schema, slices, &kotlin_native(&header))
}

fn kotlin_native<'a>(header: &'a dyn Fn(&str) -> String) -> Native<'a> {
    Native {
        path: kotlin_path,
        header,
        types: emit_kotlin_types,
        slice: emit_kotlin_slice,
    }
}

fn kotlin_path(schema: &ModuleSchema, stem: &str) -> String {
    format!(
        "generated/kotlin/{}_{stem}.kt",
        pascal_slug(&schema.package_id)
    )
}

fn kotlin_header(schema: &ModuleSchema, label: &str) -> String {
    let mut out = String::new();
    writeln!(
        out,
        "// Generated by exact-module-schema for {} ({label}).",
        schema.package_id
    )
    .unwrap();
    writeln!(
        out,
        "package exact.modules.{}\n",
        snake_slug(&schema.package_id)
    )
    .unwrap();
    writeln!(out, "import exact.runtime.CallContext").unwrap();
    writeln!(out, "import exact.runtime.CallbackAuthority").unwrap();
    writeln!(out, "import exact.runtime.ModuleHandleRef\n").unwrap();
    out
}

fn emit_kotlin_types(out: &mut String, types: &ReachableTypes) {
    for e in &types.enums {
        writeln!(out, "enum class {}(val wire: String) {{", e.name).unwrap();
        for (i, m) in e.members.iter().enumerate() {
            let sep = if i + 1 == e.members.len() { ";" } else { "," };
            writeln!(
                out,
                "    {}({:?}){sep}",
                m.to_ascii_uppercase().replace('-', "_"),
                m
            )
            .unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }
    for s in &types.shapes {
        writeln!(out, "data class {}(", s.name).unwrap();
        for (i, f) in s.fields.iter().enumerate() {
            let comma = if i + 1 == s.fields.len() { "" } else { "," };
            writeln!(
                out,
                "    val {}: {}{comma}",
                f.name,
                kotlin_type(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, ")\n").unwrap();
    }
}

/// The argument classes, callback handles and interface of `slice`.
fn emit_kotlin_slice(out: &mut String, schema: &ModuleSchema, slice: &str) {
    let type_prefix = pascal_slug(&schema.package_id);
    let ops = operations(schema, slice);
    for op in &ops {
        let arg_ty = args_name(&type_prefix, op);
        if op.args.is_empty() {
            writeln!(out, "object {arg_ty} {{").unwrap();
            writeln!(out, "    fun validate() {{}}").unwrap();
            writeln!(out, "}}\n").unwrap();
        } else {
            writeln!(out, "data class {arg_ty}(").unwrap();
            for (i, f) in op.args.iter().enumerate() {
                let comma = if i + 1 == op.args.len() { "" } else { "," };
                writeln!(
                    out,
                    "    val {}: {}{comma}",
                    f.name,
                    kotlin_type(&f.ty, f.optional)
                )
                .unwrap();
            }
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    fun validate() {{").unwrap();
            for f in &op.args {
                if let TypeRef::Int { min, max } = &f.ty {
                    if let Some(lo) = min {
                        if f.optional {
                            writeln!(
                                out,
                                "        {}?.let {{ require(it >= {lo}L) {{ \"{}: below minimum {lo}\" }} }}",
                                f.name, f.name
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "        require({} >= {lo}L) {{ \"{}: below minimum {lo}\" }}",
                                f.name, f.name
                            )
                            .unwrap();
                        }
                    }
                    if let Some(hi) = max {
                        if f.optional {
                            writeln!(
                                out,
                                "        {}?.let {{ require(it <= {hi}L) {{ \"{}: above maximum {hi}\" }} }}",
                                f.name, f.name
                            )
                            .unwrap();
                        } else {
                            writeln!(
                                out,
                                "        require({} <= {hi}L) {{ \"{}: above maximum {hi}\" }}",
                                f.name, f.name
                            )
                            .unwrap();
                        }
                    }
                }
            }
            writeln!(out, "    }}").unwrap();
            writeln!(out, "}}\n").unwrap();
        }
        for cb in &op.callbacks {
            let cb_handle = callback_name(&type_prefix, op, &cb.name);
            writeln!(out, "data class {cb_handle}(").unwrap();
            writeln!(out, "    val authority: CallbackAuthority,").unwrap();
            writeln!(out, ") {{").unwrap();
            writeln!(out, "    val budgetMs: Long").unwrap();
            writeln!(out, "        get() = {}L", cb.budget_ms).unwrap();
            writeln!(out, "}}\n").unwrap();
        }
    }

    let iface = interface_name(&type_prefix, slice);
    writeln!(out, "interface {iface} {{").unwrap();
    for op in &ops {
        let arg_ty = args_name(&type_prefix, op);
        let ret_ty = kotlin_type(&op.result, false);
        writeln!(
            out,
            "    suspend fun {}(context: CallContext, args: {arg_ty}): {ret_ty}",
            op.name
        )
        .unwrap();
    }
    writeln!(out, "    fun destroy(sessionId: Long)").unwrap();
    writeln!(out, "}}").unwrap();
}

fn kotlin_type(ty: &TypeRef, optional: bool) -> String {
    let base = match ty {
        TypeRef::Unit => "Unit".into(),
        TypeRef::Bool => "Boolean".into(),
        TypeRef::Int { .. } => "Long".into(),
        TypeRef::Float { .. } => "Double".into(),
        TypeRef::String { .. } => "String".into(),
        TypeRef::Bytes { .. } => "ByteArray".into(),
        TypeRef::Option { inner } => format!("{}?", kotlin_type(inner, false)),
        TypeRef::List { item, .. } => format!("List<{}>", kotlin_type(item, false)),
        TypeRef::Handle { .. } => "ModuleHandleRef".into(),
        TypeRef::Named { name } => name.clone(),
    };
    if optional && !base.ends_with('?') {
        format!("{base}?")
    } else {
        base
    }
}

/// Generates typed Rust bindings and binary-wire validation helpers (zero JSON crossings).
/// Declares the enums and shapes `slice` reaches ([`reachable_types`]) and no other, and
/// refuses two sources of one top-level name.
pub fn generate_rust(schema: &ModuleSchema, slice: &str) -> Result<GeneratedFile, String> {
    rust_bindings(schema, slice, false)
}

fn rust_bindings(schema: &ModuleSchema, slice: &str, linux: bool) -> Result<GeneratedFile, String> {
    declared_slices(schema, &[slice])?;
    let types = reachable_types(schema, &[slice]);
    let mod_name = format!("{}_{}", snake_slug(&schema.package_id), snake_slug(slice));
    let ops = operations(schema, slice);
    let trait_name = format!("{}Shim", pascal_slug(&mod_name));
    let mut names: Vec<(String, String)> = (types.enums.iter())
        .map(|e| (e.name.clone(), format!("enum `{}`", e.name)))
        .chain(
            types
                .shapes
                .iter()
                .map(|s| (s.name.clone(), format!("shape `{}`", s.name))),
        )
        .collect();
    for op in &ops {
        let source = format!("slice `{slice}` operation `{}` arguments", op.name);
        names.push((format!("{}Args", pascal_ident(&op.name)), source));
    }
    names.push((trait_name.clone(), format!("slice `{slice}` trait")));
    distinct(&schema.package_id, "the declaration", &names)?;
    let mut out = String::new();
    writeln!(
        out,
        "// Generated by exact-module-schema for {} (slice: {slice}).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "// Do not edit by hand (LLP 1172.008 E3, P15).").unwrap();
    writeln!(out, "#![forbid(unsafe_code)]\n").unwrap();

    for e in &types.enums {
        writeln!(out, "#[derive(Clone, Copy, Debug, PartialEq, Eq)]").unwrap();
        writeln!(out, "pub enum {} {{", e.name).unwrap();
        for m in &e.members {
            writeln!(out, "    {},", pascal_slug(m)).unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }

    for s in &types.shapes {
        writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
        writeln!(out, "pub struct {} {{", s.name).unwrap();
        for f in &s.fields {
            writeln!(
                out,
                "    pub {}: {},",
                snake_ident(&f.name),
                rust_type(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, "}}\n").unwrap();
    }

    for op in &ops {
        let arg_ty = format!("{}Args", pascal_ident(&op.name));
        writeln!(out, "#[derive(Clone, Debug, PartialEq)]").unwrap();
        writeln!(out, "pub struct {arg_ty} {{").unwrap();
        for f in &op.args {
            writeln!(
                out,
                "    pub {}: {},",
                snake_ident(&f.name),
                rust_type(&f.ty, f.optional)
            )
            .unwrap();
        }
        writeln!(out, "}}\n").unwrap();
        writeln!(out, "impl {arg_ty} {{").unwrap();
        writeln!(out, "    pub fn validate(&self) -> Result<(), String> {{").unwrap();
        for f in &op.args {
            emit_rust_validation(&mut out, f);
        }
        writeln!(out, "        Ok(())").unwrap();
        writeln!(out, "    }}").unwrap();
        writeln!(out, "}}\n").unwrap();
    }

    if linux {
        return Ok(GeneratedFile {
            relative_path: "api.rs".into(),
            content: out,
        });
    }
    writeln!(out, "pub trait {trait_name}: Send + Sync {{").unwrap();
    for op in &ops {
        let arg_ty = format!("{}Args", pascal_ident(&op.name));
        let ret_ty = rust_type(&op.result, false);
        writeln!(
            out,
            "    fn {}(&self, args: &{arg_ty}) -> Result<{ret_ty}, String>;",
            snake_ident(&op.name)
        )
        .unwrap();
    }
    writeln!(out, "    fn destroy(&self, session_id: u64);").unwrap();
    writeln!(out, "}}").unwrap();

    Ok(GeneratedFile {
        relative_path: format!("generated/rust/{mod_name}.rs"),
        content: out,
    })
}

mod linux;

/// Emit the worker and GTK bindings of a Linux package (LLP 1231.000 D29).
pub fn generate_linux(schema: &ModuleSchema) -> Result<String, String> {
    let id = &schema.package_id;
    if !schema.streams.is_empty() || !schema.published_values.is_empty() {
        return Err(format!("Linux has no streams or published values for {id}"));
    }
    if schema.operations.is_empty() && schema.views.is_empty() {
        return Err(format!("{id} needs an operation or view on Linux"));
    }
    let mut out = rust_bindings(schema, "core", true)?.content;
    out.push_str("pub use exact_linux::providers::Context;\n");
    out.push_str("use exact_linux::providers::{Fields, Json, Service};\n");
    linux::results(schema, &mut out)?;
    linux::emit(schema, &mut out)?;
    linux::operations(schema, &mut out)?;
    Ok(out)
}

fn emit_rust_validation(out: &mut String, f: &FieldDecl) {
    let field = snake_ident(&f.name);
    match &f.ty {
        TypeRef::Int { min, max } => {
            if let Some(lo) = min {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v < {lo} {{ return Err(\"{field}: below minimum {lo}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} < {lo} {{ return Err(\"{field}: below minimum {lo}\".into()); }}").unwrap();
                }
            }
            if let Some(hi) = max {
                if f.optional {
                    writeln!(out, "        if let Some(v) = self.{field} {{ if v > {hi} {{ return Err(\"{field}: above maximum {hi}\".into()); }} }}").unwrap();
                } else {
                    writeln!(out, "        if self.{field} > {hi} {{ return Err(\"{field}: above maximum {hi}\".into()); }}").unwrap();
                }
            }
        }
        TypeRef::Float { min, max } => {
            let check = |var: &str| {
                let mut s = format!(
                    "if !{var}.is_finite() {{ return Err(\"{field}: must be finite\".into()); }}"
                );
                if let Some(lo) = min {
                    s.push_str(&format!(" if {var} < {lo:?} {{ return Err(\"{field}: below minimum {lo}\".into()); }}"));
                }
                if let Some(hi) = max {
                    s.push_str(&format!(" if {var} > {hi:?} {{ return Err(\"{field}: above maximum {hi}\".into()); }}"));
                }
                s
            };
            if f.optional {
                writeln!(
                    out,
                    "        if let Some(v) = self.{field} {{ {} }}",
                    check("v")
                )
                .unwrap();
            } else {
                writeln!(out, "        {}", check(&format!("self.{field}"))).unwrap();
            }
        }
        _ => {}
    }
}

fn rust_type(ty: &TypeRef, optional: bool) -> String {
    let base = match ty {
        TypeRef::Unit => "()".into(),
        TypeRef::Bool => "bool".into(),
        TypeRef::Int { .. } => "i64".into(),
        TypeRef::Float { .. } => "f64".into(),
        TypeRef::String { .. } => "String".into(),
        TypeRef::Bytes { .. } => "Vec<u8>".into(),
        TypeRef::Option { inner } => format!("Option<{}>", rust_type(inner, false)),
        TypeRef::List { item, .. } => format!("Vec<{}>", rust_type(item, false)),
        TypeRef::Handle { .. } => "u64".into(),
        TypeRef::Named { name } => name.clone(),
    };
    if optional && !base.starts_with("Option<") {
        format!("Option<{base}>")
    } else {
        base
    }
}

/// Generates TypeScript `.d.ts` definitions from the schema (LLP 1172.008 E3).
pub fn generate_typescript_dts(schema: &ModuleSchema) -> GeneratedFile {
    let mut out = String::new();
    writeln!(
        out,
        "// Generated by exact-module-schema for {}.",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "declare module {:?} {{", schema.package_id).unwrap();
    for e in &schema.enums {
        let union = e
            .members
            .iter()
            .map(|m| format!("{m:?}"))
            .collect::<Vec<_>>()
            .join(" | ");
        writeln!(out, "  export type {} = {union};", e.name).unwrap();
    }
    for s in &schema.shapes {
        writeln!(out, "  export interface {} {{", s.name).unwrap();
        for f in &s.fields {
            let opt = if f.optional { "?" } else { "" };
            writeln!(out, "    {}{opt}: {};", f.name, ts_type(&f.ty)).unwrap();
        }
        writeln!(out, "  }}").unwrap();
    }
    for op in &schema.operations {
        let args = op
            .args
            .iter()
            .map(|f| {
                let opt = if f.optional { "?" } else { "" };
                format!("{}{opt}: {}", f.name, ts_type(&f.ty))
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(
            out,
            "  export function {}({args}): Promise<{}>;",
            op.name,
            ts_type(&op.result)
        )
        .unwrap();
    }
    writeln!(out, "}}").unwrap();
    GeneratedFile {
        relative_path: format!("generated/ts/{}.d.ts", snake_slug(&schema.package_id)),
        content: out,
    }
}

/// Generates a JS unit-test mock harness for direct `app.ts` unit testing (LLP 1172.008 E13).
pub fn generate_js_mock_harness(schema: &ModuleSchema) -> GeneratedFile {
    let mut out = String::new();
    writeln!(
        out,
        "// Generated unit-test mock harness for {} (LLP 1172.008 E13).",
        schema.package_id
    )
    .unwrap();
    writeln!(out, "export function createMock(overrides = {{}}) {{").unwrap();
    writeln!(out, "  const calls = [];").unwrap();
    writeln!(out, "  return {{").unwrap();
    writeln!(out, "    calls,").unwrap();
    for op in &schema.operations {
        writeln!(
            out,
            "    async {}(...args) {{ calls.push({{ op: {:?}, args }}); if (overrides.{}) return overrides.{}(...args); throw new Error(\"unmocked operation: {}::{}\"); }},",
            op.name, op.name, op.name, op.name, schema.package_id, op.name
        )
        .unwrap();
    }
    writeln!(out, "  }};").unwrap();
    writeln!(out, "}}").unwrap();
    GeneratedFile {
        relative_path: format!("generated/ts/{}.mock.mjs", snake_slug(&schema.package_id)),
        content: out,
    }
}

/// Generates `exact vocab` entries and Markdown reference docs from the schema (LLP 1172.008 E3).
pub fn generate_vocab_and_docs(schema: &ModuleSchema) -> (Vec<VocabEntry>, String) {
    let mut entries = Vec::new();
    let mut md = format!("# {}\n\n", schema.package_id);
    if !schema.doc.is_empty() {
        md.push_str(&schema.doc);
        md.push_str("\n\n");
    }
    md.push_str("## Operations\n\n");
    for op in &schema.operations {
        entries.push(VocabEntry {
            package_id: schema.package_id.clone(),
            kind: "operation".into(),
            name: op.name.clone(),
            slice: op.slice.clone(),
            doc: op.doc.clone(),
        });
        writeln!(md, "- `{}` (slice `{}`): {}", op.name, op.slice, op.doc).unwrap();
    }
    if !schema.streams.is_empty() {
        md.push_str("\n## Streams\n\n");
        for st in &schema.streams {
            entries.push(VocabEntry {
                package_id: schema.package_id.clone(),
                kind: "stream".into(),
                name: st.name.clone(),
                slice: st.slice.clone(),
                doc: st.doc.clone(),
            });
            writeln!(md, "- `{}` (slice `{}`): {}", st.name, st.slice, st.doc).unwrap();
        }
    }
    if !schema.views.is_empty() {
        md.push_str("\n## Views\n\n");
        for v in &schema.views {
            entries.push(VocabEntry {
                package_id: schema.package_id.clone(),
                kind: "view".into(),
                name: v.name.clone(),
                slice: v.slice.clone(),
                doc: v.doc.clone(),
            });
            writeln!(md, "- `<{}>` (slice `{}`): {}", v.name, v.slice, v.doc).unwrap();
        }
    }
    (entries, md)
}

/// Generates `buildServer.json` BSP metadata for SourceKit-LSP editor resolution (LLP 1172.008 E8).
pub fn generate_build_server_json(
    app_name: &str,
    module_alias: &str,
    swift_module_paths: &[String],
) -> String {
    let doc = serde_json::json!({
        "name": "exact-build-server",
        "version": "1",
        "bspVersion": "2.0",
        "languages": ["swift"],
        "argv": ["exact", "bsp", "--app", app_name, "--module-alias", module_alias],
        "modulePaths": swift_module_paths,
    });
    serde_json::to_string_pretty(&doc).unwrap()
}

fn ts_type(ty: &TypeRef) -> String {
    match ty {
        TypeRef::Unit => "void".into(),
        TypeRef::Bool => "boolean".into(),
        TypeRef::Int { .. } | TypeRef::Float { .. } => "number".into(),
        TypeRef::String { .. } => "string".into(),
        TypeRef::Bytes { .. } => "Uint8Array".into(),
        TypeRef::Option { inner } => format!("{} | null", ts_type(inner)),
        TypeRef::List { item, .. } => format!("Array<{}>", ts_type(item)),
        TypeRef::Handle { handle_kind, .. } => format!("ExactHandle<{handle_kind:?}>"),
        TypeRef::Named { name } => name.clone(),
    }
}

pub fn pascal_slug(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(pascal_ident)
        .collect()
}

fn pascal_ident(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn snake_slug(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|p| p.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join("_")
}

fn snake_ident(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn swift_case_ident(s: &str) -> String {
    let mut out = String::new();
    let mut cap_next = false;
    for ch in s.chars() {
        if ch == '-' || ch == '_' {
            cap_next = true;
        } else if cap_next {
            out.push(ch.to_ascii_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}
