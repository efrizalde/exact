//! Generates the plan format from `tables/format.json`: row structs, the
//! `Plan` container, the canonical encoder, the validating decoder, the opcode
//! and stdlib enums, the enum vocabularies, and `FORMAT_DIGEST`.
//!
//! The generator fails closed: a table or codec it cannot validate is a build
//! error. Output goes to `OUT_DIR/format.rs` and is never committed.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

#[path = "build/account_origin.rs"]
mod account_origin;
#[path = "build/check_code.rs"]
mod check_code;
#[path = "build/codec.rs"]
mod codec;
#[path = "build/collection.rs"]
mod collection;
#[path = "build/digest.rs"]
mod format_digest;
#[path = "build/rows.rs"]
mod rows_code;
use account_origin::{generate_account_origin, AccountOrigin};

const SCHEMA_PATH: &str = "tables/format.json";
const LENT_TABLES: &[&str] = &["bindings", "nodes"];

#[derive(Deserialize)]
struct Schema {
    #[serde(rename = "formatVersion")]
    format_version: u32,
    /// Extra header fields after the four fixed integers, in declaration
    /// order (LLP 1023 D5: `app_id`; LLP 1038 D2: `router`).
    #[serde(default)]
    header: Vec<Field>,
    tables: Vec<Table>,
    enums: BTreeMap<String, Vec<String>>,
    opcodes: Vec<Opcode>,
    stdlib: Vec<StdlibEntry>,
}

#[derive(Deserialize)]
struct Table {
    name: String,
    #[serde(default)]
    omit_empty_tail: bool,
    #[serde(default)]
    format_extension: bool,
    #[serde(default)]
    component_extension: bool,
    #[serde(default)]
    component_frames_extension: bool,
    #[serde(default)]
    paginated_extension: bool,
    #[serde(default)]
    failure_extension: bool,
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    codec: String,
}

#[derive(Deserialize)]
struct Opcode {
    name: String,
    operands: Vec<String>,
    format_extension: Option<String>,
}

#[derive(Deserialize)]
struct StdlibEntry {
    name: String,
    params: Vec<String>,
    /// The trailing parameters a call may omit, as the constant each
    /// defaults to (LLP 1088 D2), in JavaScript's spelling: for a `number`
    /// only `Number.MAX_VALUE`, an index past any end, since a plan's
    /// number constants are finite; for a literal choice only `""`, which
    /// no call can write (LLP 1116 D8: `formatNumber`'s currency code).
    #[serde(default)]
    optional: Vec<String>,
    /// Whether a call carries the format locale after its parameters, a
    /// string the compiler fills and no call writes (LLP 1054.000.003 D6).
    #[serde(default)]
    locale: bool,
    returns: String,
}

#[derive(Clone)]
enum Codec {
    U8,
    U16,
    U32,
    I32,
    F64,
    Bool,
    Str,
    Enum(String),
    Idx(String),
    Opt(String),
    Range(String),
    Code,
    Bytes,
}

fn parse_codec(s: &str) -> Codec {
    match s {
        "u8" => Codec::U8,
        "u16" => Codec::U16,
        "u32" => Codec::U32,
        "i32" => Codec::I32,
        "f64" => Codec::F64,
        "bool" => Codec::Bool,
        "str" => Codec::Str,
        "code" => Codec::Code,
        "bytes" => Codec::Bytes,
        other => {
            if let Some(n) = other.strip_prefix("enum:") {
                Codec::Enum(n.into())
            } else if let Some(t) = other.strip_prefix("idx:") {
                Codec::Idx(t.into())
            } else if let Some(t) = other.strip_prefix("opt:") {
                Codec::Opt(t.into())
            } else if let Some(t) = other.strip_prefix("range:") {
                Codec::Range(t.into())
            } else {
                panic!("format: unknown codec `{other}`")
            }
        }
    }
}

fn pascal(s: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for ch in s.chars() {
        if ch == '_' || ch == '-' {
            up = true;
        } else if up {
            out.extend(ch.to_uppercase());
            up = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn rust_type(c: &Codec) -> String {
    match c {
        Codec::U8 => "u8".into(),
        Codec::U16 => "u16".into(),
        Codec::U32 => "u32".into(),
        Codec::I32 => "i32".into(),
        Codec::F64 => "f64".into(),
        Codec::Bool => "bool".into(),
        Codec::Str => "StrId".into(),
        Codec::Enum(n) => n.clone(),
        Codec::Idx(t) => format!("{}Id", pascal(t)),
        Codec::Opt(t) => format!("Option<{}Id>", pascal(t)),
        Codec::Range(t) => format!("{}Range", pascal(t)),
        Codec::Code => "Code".into(),
        Codec::Bytes => "Bytes".into(),
    }
}

/// The `icons` row's `path` uses the `str` wire codec and the Rust type
/// `IconPathId`, so nothing reads it as a string (LLP 1121 stage 14 C2).
/// An even-odd icon's path carries its rule's `evenodd:` marker, which only
/// `exact_kernel::Icon` strips; `IconPathId`'s one method is the way out,
/// which `exact_runner::icon_of` alone calls (a guard test holds that).
fn icon_path(table: &str, field: &str) -> bool {
    table == "icons" && field == "path"
}

/// A row field's Rust type: its codec's, but [`icon_path`]'s.
fn field_type(table: &str, field: &Field) -> String {
    if icon_path(table, &field.name) {
        return "IconPathId".into();
    }
    rust_type(&parse_codec(&field.codec))
}

fn codec_width(codec: &Codec) -> usize {
    match codec {
        Codec::U8 | Codec::Bool | Codec::Enum(_) => 1,
        Codec::U16 => 2,
        Codec::U32 | Codec::I32 | Codec::Str | Codec::Idx(_) | Codec::Opt(_) => 4,
        Codec::F64 | Codec::Range(_) | Codec::Code | Codec::Bytes => 8,
    }
}

fn row_width(table: &Table) -> usize {
    table
        .fields
        .iter()
        .map(|f| codec_width(&parse_codec(&f.codec)))
        .sum()
}

fn read_at(codec: &Codec, offset: usize) -> String {
    let number = |ty: &str, width: usize, at: usize| {
        let bytes = (at..at + width)
            .map(|i| format!("bytes[{i}]"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{ty}::from_le_bytes([{bytes}])")
    };
    let u32_at = |at| number("u32", 4, at);
    match codec {
        Codec::U8 => format!("bytes[{offset}]"),
        Codec::U16 => number("u16", 2, offset),
        Codec::U32 => u32_at(offset),
        Codec::I32 => number("i32", 4, offset),
        Codec::F64 => number("f64", 8, offset),
        Codec::Bool => format!("bytes[{offset}] == 1"),
        Codec::Str => format!("StrId({})", u32_at(offset)),
        Codec::Enum(e) => format!("{e}::from_wire(bytes[{offset}]).unwrap_or({e}::ALL[0])"),
        Codec::Idx(t) => format!("{}Id({})", pascal(t), u32_at(offset)),
        Codec::Opt(t) => format!(
            "{{ let v = {}; (v != u32::MAX).then_some({}Id(v)) }}",
            u32_at(offset),
            pascal(t)
        ),
        Codec::Range(t) => format!(
            "{}Range {{ start: {}, len: {} }}",
            pascal(t),
            u32_at(offset),
            u32_at(offset + 4)
        ),
        Codec::Code | Codec::Bytes => format!(
            "{} {{ offset: {}, len: {} }}",
            rust_type(codec),
            u32_at(offset),
            u32_at(offset + 4)
        ),
    }
}

fn rows(w: &mut String) {
    rows_code::write(w);
}

fn validate(schema: &Schema) {
    assert_eq!(
        schema.format_version, 7,
        "format: unsupported formatVersion"
    );
    let tables: BTreeSet<&str> = schema.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tables.len(), schema.tables.len(), "format: duplicate table");
    for name in LENT_TABLES {
        let table = schema
            .tables
            .iter()
            .find(|t| &t.name == name)
            .expect("format: lent table exists");
        assert!(
            row_width(table) > 0,
            "format: lent rows must have a nonzero width"
        );
    }
    for f in &schema.header {
        // @ref LLP 1038 D2 — optional table references in the header.
        if f.codec != "string" {
            match parse_codec(&f.codec) {
                Codec::Opt(t) => assert!(tables.contains(t.as_str()), "format: header table `{t}`"),
                _ => panic!("format: unsupported header codec `{}`", f.codec),
            }
        }
    }
    let base_len = schema
        .tables
        .iter()
        .position(|t| t.format_extension)
        .unwrap();
    assert_eq!(schema.tables[base_len].name, "list_maxima");
    for (i, t) in schema.tables.iter().enumerate() {
        assert_eq!(
            t.format_extension,
            i >= base_len,
            "format: trailing extensions"
        );
        // Optional tables append in wire order. Their admission groups can interleave.
        assert_eq!(
            usize::from(t.component_extension)
                + usize::from(t.paginated_extension)
                + usize::from(t.failure_extension),
            usize::from(i > base_len),
            "list_maxima is the only extension in the base decoder"
        );
        assert!(!t.component_frames_extension || t.component_extension);
        assert!(
            !t.omit_empty_tail || i + 1 == base_len,
            "format: omit_empty_tail"
        );
        let mut names = BTreeSet::new();
        for f in &t.fields {
            assert!(
                names.insert(&f.name),
                "format: duplicate field `{}` in `{}`",
                f.name,
                t.name
            );
            match parse_codec(&f.codec) {
                Codec::Idx(r) | Codec::Opt(r) | Codec::Range(r) => {
                    assert!(
                        tables.contains(r.as_str()),
                        "format: `{}` refers to unknown table `{r}`",
                        t.name
                    )
                }
                Codec::Enum(e) => {
                    assert!(schema.enums.contains_key(&e), "format: unknown enum `{e}`")
                }
                _ => {}
            }
        }
    }
    for (name, values) in &schema.enums {
        assert!(
            !values.is_empty() && values.len() <= 255,
            "format: enum `{name}` size"
        );
        let set: BTreeSet<_> = values.iter().collect();
        assert_eq!(set.len(), values.len(), "format: enum `{name}` duplicates");
    }
    let mut ops = BTreeSet::new();
    let mut extensions = false;
    for op in &schema.opcodes {
        if let Some(table) = &op.format_extension {
            assert!(
                schema
                    .tables
                    .iter()
                    .any(|t| t.format_extension && t.name == *table),
                "format: opcode {} names unknown extension {table}",
                op.name
            );
            extensions = true;
        } else {
            assert!(!extensions, "format: extension opcodes must be trailing");
        }
        assert!(
            ops.insert(&op.name),
            "format: duplicate opcode `{}`",
            op.name
        );
        for o in &op.operands {
            match parse_codec(o) {
                Codec::Idx(r) => assert!(
                    tables.contains(r.as_str()),
                    "format: opcode `{}` operand table `{r}`",
                    op.name
                ),
                Codec::Enum(e) => assert!(
                    e == "Stdlib" || schema.enums.contains_key(&e),
                    "format: opcode `{}` enum `{e}`",
                    op.name
                ),
                Codec::U8 | Codec::U16 | Codec::U32 | Codec::F64 | Codec::Str => {}
                _ => panic!(
                    "format: opcode `{}` has an operand codec with no VM meaning",
                    op.name
                ),
            }
        }
    }
    assert!(schema.opcodes.len() <= 255, "format: opcodes exceed u8");
    // @ref LLP 1038 D3 — reserved shapes and typed lists in the roster.
    let mut fns = BTreeSet::new();
    for f in &schema.stdlib {
        assert!(fns.insert(&f.name), "format: duplicate stdlib `{}`", f.name);
        let returns = std::iter::once((&f.returns, false));
        for (t, param) in f.params.iter().map(|p| (p, true)).chain(returns) {
            // A parameter spelled as string literals, `"a" | "b"` (LLP
            // 1054.000.003 D9): a string the compiler requires written as one.
            let literal = |l: &str| {
                l.len() > 2
                    && l.starts_with('"')
                    && l.ends_with('"')
                    && !l[1..l.len() - 1].contains('"')
            };
            // A whole-number literal in a range, `0..=100` (LLP 1102 §3.2:
            // `toFixed`'s digits), likewise written at the call; it may close
            // a list of string literals (`formatNumber`'s code or digits).
            let range = |l: &str| {
                l.split_once("..=").is_some_and(|(a, b)| {
                    a.parse::<u32>()
                        .is_ok_and(|a| b.parse::<u32>().is_ok_and(|b| a <= b))
                })
            };
            let choices: Vec<&str> = t.split(" | ").collect();
            let (last, first) = choices.split_last().expect("a type");
            let literals =
                param && first.iter().all(|l| literal(l)) && (literal(last) || range(last));
            let range = param && range(t);
            assert!(
                literals
                    || range
                    || (param && t == "number | string")
                    || matches!(
                        t.as_str(),
                        "number"
                            | "string"
                            | "bool"
                            | "any"
                            | "Router"
                            | "Entry"
                            | "Geometry"
                            | "SharedFiles"
                            | "list<Router>"
                            | "list<Entry>"
                            | "list<string>"
                            | "list<number>"
                            | "option<string>"
                            | "option<number>"
                    ),
                "format: stdlib `{}` type `{t}`",
                f.name
            );
        }
    }
    for f in &schema.stdlib {
        assert!(
            f.optional.len() <= f.params.len()
                && f.params[f.params.len() - f.optional.len()..]
                    .iter()
                    .zip(&f.optional)
                    .all(|(p, d)| match d.as_str() {
                        "Number.MAX_VALUE" => p == "number",
                        "\"\"" => p.starts_with('"'),
                        _ => false,
                    }),
            "format: stdlib `{}` optional defaults must be trailing: `Number.MAX_VALUE` for a number, `\"\"` for a literal choice",
            f.name
        );
    }
    assert!(schema.stdlib.len() <= 255, "format: stdlib exceeds u8");
}

#[path = "src/code_links.rs"]
mod code_links;

fn flat_code() -> bool {
    println!("cargo:rerun-if-env-changed=EXACT_ORIGIN_CODE");
    println!("cargo:rerun-if-env-changed=EXACT_CORE_LINKS");
    println!("cargo:rerun-if-changed=src/code_links.rs");
    if let Ok(storage) = std::env::var("EXACT_ORIGIN_CODE") {
        return match storage.as_str() {
            "flat" => true,
            "paged" => false,
            _ => panic!("regenerate the origin archive with flat or paged code"),
        };
    }
    let Some(path) = std::env::var_os("EXACT_CORE_LINKS") else {
        return false;
    };
    let path = Path::new(&path);
    println!("cargo:rerun-if-changed={}", path.display());
    let links = std::fs::read_to_string(path).expect("read the generated core links");
    links.starts_with(code_links::header(false))
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(exact_flat_code)");
    if flat_code() {
        println!("cargo:rustc-cfg=exact_flat_code");
    }
    println!("cargo:rerun-if-changed={SCHEMA_PATH}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/codec.rs");
    println!("cargo:rerun-if-changed=build/digest.rs");
    println!("cargo:rerun-if-changed=build/rows.rs");
    let text = std::fs::read_to_string(SCHEMA_PATH).expect("read tables/format.json");
    let value: serde_json::Value = serde_json::from_str(&text).expect("format.json parses");
    let schema: Schema = serde_json::from_value(value.clone()).expect("format.json shape");
    validate(&schema);
    collection::generate(&schema);
    // Only format declarations define compatibility: discard keys beginning
    // with `_` at every depth before hashing, so prose edits preserve it.
    let digest = format_digest::core_abi_digest(value.clone());
    let table_digests: Vec<u64> = value["tables"]
        .as_array()
        .expect("format declares tables")
        .iter()
        .map(|t| format_digest::table_digest(t, &value["opcodes"]))
        .collect();

    let mut w = String::new();
    let _ = writeln!(
        w,
        "// Generated by build.rs from {SCHEMA_PATH}. Do not edit."
    );
    let _ = writeln!(w, "use crate::bytes::{{Reader, Writer}};");
    let _ = writeln!(
        w,
        "use crate::{{Bytes, Code, CodeError, IconPathId, PlanError, StrId}};"
    );
    let _ = writeln!(w);
    let _ = writeln!(
        w,
        "/// Compatibility digest of the Format-7 core plan ABI (`LLP 1248` D4)."
    );
    let _ = writeln!(w, "pub const FORMAT_DIGEST: u64 = {digest:#018x};");
    let _ = writeln!(w, "/// The format version the digest was computed under.");
    let _ = writeln!(
        w,
        "pub const FORMAT_VERSION: u32 = {};",
        schema.format_version
    );
    let _ = writeln!(w);
    codec::write_table_ids(&mut w, &schema, &table_digests);

    // ---- enums ------------------------------------------------------------
    let mut enums: Vec<(&String, &Vec<String>)> = schema.enums.iter().collect();
    enums.sort();
    let stdlib_names: Vec<String> = schema.stdlib.iter().map(|f| f.name.clone()).collect();
    let mut all_enums: Vec<(String, Vec<String>)> = enums
        .iter()
        .map(|(n, v)| ((*n).clone(), (*v).clone()))
        .collect();
    all_enums.push(("Stdlib".into(), stdlib_names));
    for (name, values) in &all_enums {
        let _ = writeln!(w, "/// `{name}` vocabulary; the wire ordinal is the index.");
        let _ = writeln!(w, "#[repr(u8)]");
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]"
        );
        let _ = writeln!(w, "pub enum {name} {{");
        for (i, v) in values.iter().enumerate() {
            let _ = writeln!(w, "    /// `{v}`");
            let _ = writeln!(w, "    {} = {i},", pascal(v));
        }
        let _ = writeln!(w, "}}");
        let _ = writeln!(w, "impl {name} {{");
        let _ = writeln!(w, "    /// Every value, in wire order.");
        let _ = writeln!(
            w,
            "    pub const ALL: [{name}; {}] = [{}];",
            values.len(),
            values
                .iter()
                .map(|v| format!("{name}::{}", pascal(v)))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(w, "    /// From the wire ordinal.");
        let _ = writeln!(
            w,
            "    pub fn from_wire(v: u8) -> Option<Self> {{ Self::ALL.get(v as usize).copied() }}"
        );
        let _ = writeln!(w, "    /// The declared name.");
        let _ = writeln!(w, "    pub fn name(self) -> &'static str {{ match self {{");
        for v in values {
            let _ = writeln!(w, "        {name}::{} => \"{v}\",", pascal(v));
        }
        let _ = writeln!(w, "    }} }}");
        let _ = writeln!(w, "    /// From the declared name.");
        let _ = writeln!(w, "    pub fn from_name(s: &str) -> Option<Self> {{ Self::ALL.into_iter().find(|v| v.name() == s) }}");
        if name == "Stdlib" {
            let _ = writeln!(
                w,
                "    /// The plan's argument count: the declared parameters, then the\n    /// format locale of a [`Stdlib::localized`] entry."
            );
            let _ = writeln!(
                w,
                "    pub fn arity(self) -> usize {{ self.params().len() + usize::from(self.localized()) }}"
            );
            let _ = writeln!(
                w,
                "    /// Whether a call carries the format locale as its last argument, which\n    /// the compiler fills and no call writes (LLP 1054.000.003 D6)."
            );
            let _ = writeln!(w, "    pub fn localized(self) -> bool {{ {} }}", {
                let names: Vec<String> = schema
                    .stdlib
                    .iter()
                    .filter(|f| f.locale)
                    .map(|f| format!("Stdlib::{}", pascal(&f.name)))
                    .collect();
                if names.is_empty() {
                    "false".to_string()
                } else {
                    format!("matches!(self, {})", names.join(" | "))
                }
            });
            let _ = writeln!(
                w,
                "    /// Declared parameter types, as the table spells them."
            );
            let _ = writeln!(
                w,
                "    pub fn params(self) -> &'static [&'static str] {{ match self {{"
            );
            for f in &schema.stdlib {
                let ps: Vec<String> = f.params.iter().map(|p| format!("{p:?}")).collect();
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => &[{}],",
                    pascal(&f.name),
                    ps.join(", ")
                );
            }
            let _ = writeln!(w, "    }} }}");
            let _ = writeln!(
                w,
                "    /// The fewest arguments a call may write: the trailing optional\n    /// ones are filled with [`Stdlib::defaults`] (LLP 1088 D2)."
            );
            let _ = writeln!(
                w,
                "    pub fn min_arity(self) -> usize {{ self.params().len() - self.defaults().len() }}"
            );
            let _ = writeln!(
                w,
                "    /// The values the trailing optional parameters take when a call omits them."
            );
            let _ = writeln!(
                w,
                "    pub fn defaults(self) -> &'static [StdlibDefault] {{ match self {{"
            );
            for f in schema.stdlib.iter().filter(|f| !f.optional.is_empty()) {
                let ds: Vec<&str> = f
                    .optional
                    .iter()
                    .map(|d| match d.as_str() {
                        "Number.MAX_VALUE" => "StdlibDefault::Number(f64::MAX)",
                        _ => "StdlibDefault::Str(\"\")",
                    })
                    .collect();
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => &[{}],",
                    pascal(&f.name),
                    ds.join(", ")
                );
            }
            let _ = writeln!(w, "        _ => &[],");
            let _ = writeln!(w, "    }} }}");
            let _ = writeln!(
                w,
                "    /// The defaults a call of `given` arguments leaves for the parameters it omits."
            );
            let _ = writeln!(
                w,
                "    pub fn omitted(self, given: usize) -> &'static [StdlibDefault] {{ let d = self.defaults(); &d[(given + d.len()).saturating_sub(self.params().len()).min(d.len())..] }}"
            );
            let _ = writeln!(w, "    /// Declared return type, as the table spells it.");
            let _ = writeln!(
                w,
                "    pub fn returns(self) -> &'static str {{ match self {{"
            );
            for f in &schema.stdlib {
                let _ = writeln!(
                    w,
                    "        Stdlib::{} => \"{}\",",
                    pascal(&f.name),
                    f.returns
                );
            }
            let _ = writeln!(w, "    }} }}");
        }
        let _ = writeln!(w, "}}");
        let _ = writeln!(w);
        if name == "Stdlib" {
            let _ = writeln!(
                w,
                "/// The constant a trailing optional parameter takes when a call omits it\n/// (LLP 1088 D2): a number, or the empty string no call can write for a\n/// literal choice (LLP 1116 D8).\n#[derive(Debug, Clone, Copy, PartialEq)]\npub enum StdlibDefault {{\n    /// A number constant.\n    Number(f64),\n    /// A string constant.\n    Str(&'static str),\n}}\n"
            );
        }
    }

    // ---- opcodes ----------------------------------------------------------
    let _ = writeln!(
        w,
        "/// The expression VM's opcodes; the wire byte is the index."
    );
    let _ = writeln!(w, "#[repr(u8)]");
    let _ = writeln!(w, "#[derive(Clone, Copy, PartialEq, Eq, Hash)]");
    let _ = writeln!(w, "pub enum Opcode {{");
    let mut names = String::new();
    let mut offsets = vec![0];
    for (i, op) in schema.opcodes.iter().enumerate() {
        let _ = writeln!(w, "    /// `{}` {:?}", op.name, op.operands);
        let _ = writeln!(w, "    {} = {i},", op.name);
        names.push_str(&op.name);
        offsets.push(names.len());
    }
    let _ = writeln!(w, "}}");
    // Derived Debug adds a pointer per opcode to the device's constant data.
    let _ = writeln!(
        w,
        r#"impl core::fmt::Debug for Opcode {{
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {{
        const NAMES: &str = {names:?};
        const OFFSETS: &[u16] = &{offsets:?};
        let i = *self as usize;
        f.write_str(&NAMES[OFFSETS[i] as usize..OFFSETS[i + 1] as usize])
    }}
}}"#
    );
    let _ = writeln!(w, "/// One operand's layout.");
    let _ = writeln!(w, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
    let _ = writeln!(
        w,
        "pub enum Operand {{ U8, U16, U32, F64, Str, Enum(&'static str), Idx(&'static str) }}"
    );
    let _ = writeln!(w, "impl Opcode {{");
    let _ = writeln!(w, "    /// Every opcode, in wire order.");
    let _ = writeln!(
        w,
        "    pub const ALL: [Opcode; {}] = [{}];",
        schema.opcodes.len(),
        schema
            .opcodes
            .iter()
            .map(|o| format!("Opcode::{}", o.name))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(w, "    /// From the wire byte.");
    let _ = writeln!(
        w,
        "    pub fn from_wire(v: u8) -> Option<Self> {{ Self::ALL.get(v as usize).copied() }}"
    );
    let pages = schema
        .opcodes
        .iter()
        .filter(|op| op.format_extension.as_deref() == Some("resource_pages"))
        .map(|op| format!("Opcode::{}", op.name))
        .collect::<Vec<_>>()
        .join(" | ");
    let _ = writeln!(
        w,
        "    fn requires_pages(self) -> bool {{ matches!(self, {pages}) }}"
    );
    let _ = writeln!(w, "    /// The operand layout.");
    let _ = writeln!(
        w,
        "    #[inline] pub fn operands(self) -> &'static [Operand] {{ const LAYOUTS: &[&[Operand]] = &["
    );
    for op in &schema.opcodes {
        let ops: Vec<String> = op
            .operands
            .iter()
            .map(|o| match parse_codec(o) {
                Codec::U8 => "Operand::U8".into(),
                Codec::U16 => "Operand::U16".into(),
                Codec::U32 => "Operand::U32".into(),
                Codec::F64 => "Operand::F64".into(),
                Codec::Str => "Operand::Str".into(),
                Codec::Enum(e) => format!("Operand::Enum(\"{e}\")"),
                Codec::Idx(t) => format!("Operand::Idx(\"{t}\")"),
                _ => unreachable!(),
            })
            .collect();
        let _ = writeln!(w, "        &[{}],", ops.join(", "));
    }
    let _ = writeln!(w, "    ]; LAYOUTS[self as usize] }}");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);

    rows(&mut w);

    // ---- ids, ranges, rows ------------------------------------------------
    for t in &schema.tables {
        let p = pascal(&t.name);
        let _ = writeln!(w, "/// Validated row index into `{}`.", t.name);
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]"
        );
        let _ = writeln!(w, "pub struct {p}Id(pub u32);");
        let _ = writeln!(w, "/// Validated contiguous run of `{}` rows.", t.name);
        let _ = writeln!(
            w,
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]"
        );
        let _ = writeln!(w, "pub struct {p}Range {{ pub start: u32, pub len: u32 }}");
        let _ = writeln!(w, "impl {p}Range {{");
        let _ = writeln!(w, "    /// The row ids in the run.");
        let _ = writeln!(w, "    pub fn iter(self) -> impl Iterator<Item = {p}Id> {{ (self.start..self.start + self.len).map({p}Id) }}");
        let _ = writeln!(w, "    /// Whether the run is empty.");
        let _ = writeln!(w, "    pub fn is_empty(self) -> bool {{ self.len == 0 }}");
        let _ = writeln!(w, "}}");
        let _ = writeln!(w, "/// One `{}` row.", t.name);
        let copy = if LENT_TABLES.contains(&t.name.as_str()) {
            ", Copy"
        } else {
            ""
        };
        let _ = writeln!(w, "#[derive(Debug, Clone{copy}, PartialEq)]");
        let _ = writeln!(w, "pub struct {p}Row {{");
        for f in &t.fields {
            let _ = writeln!(w, "    /// `{}`", f.name);
            let _ = writeln!(w, "    pub {}: {},", f.name, field_type(&t.name, f));
        }
        let _ = writeln!(w, "}}");
        if LENT_TABLES.contains(&t.name.as_str()) {
            let width = row_width(t);
            let _ = writeln!(
                w,
                "impl rows::Row for {p}Row {{ const WIDTH: usize = {width};"
            );
            let _ = writeln!(w, "    #[inline] fn read(bytes: &[u8]) -> Self {{ Self {{");
            let mut offset = 0;
            for f in &t.fields {
                let codec = parse_codec(&f.codec);
                let read = match icon_path(&t.name, &f.name) {
                    true => read_at(&codec, offset).replacen("StrId(", "IconPathId(", 1),
                    false => read_at(&codec, offset),
                };
                let _ = writeln!(w, "        {}: {read},", f.name);
                offset += codec_width(&codec);
            }
            let _ = writeln!(w, "    }} }} }}");
        }
        let _ = writeln!(w);
    }

    // ---- Plan -------------------------------------------------------------
    let _ = writeln!(w, "/// A plan: pools plus tables. Constructed by a compiler or decoded from bytes; a decoded plan is validated whole before any row is readable.");
    let _ = writeln!(w, "#[derive(Debug, Clone, PartialEq, Default)]");
    let _ = writeln!(w, "pub struct Plan {{");
    let _ = writeln!(
        w,
        "    /// The kernel schema digest the plan's ordinals were emitted against."
    );
    let _ = writeln!(w, "    pub kernel_schema_digest: u64,");
    let _ = writeln!(
        w,
        "    /// The compiler identity (crate version plus configuration digest)."
    );
    let _ = writeln!(w, "    pub compiler_identity: u64,");
    for f in &schema.header {
        let _ = writeln!(
            w,
            "    /// Header field `{}` (declared in format.json's `header`).",
            f.name
        );
        let ty = if f.codec == "string" {
            "String".into()
        } else {
            rust_type(&parse_codec(&f.codec))
        };
        let _ = writeln!(w, "    pub {}: {ty},", f.name);
    }
    let _ = writeln!(w, "    /// Interned strings.");
    let _ = writeln!(w, "    pub strings: crate::pool::Strings,");
    let _ = writeln!(
        w,
        "    /// Bytecode pool. Use `code_at` to read a range without expanding the pool."
    );
    let _ = writeln!(w, "    pub code: crate::code_pool::CodePool,");
    let _ = writeln!(
        w,
        "    /// Data pool (compiled values): borrowed from a static plan's bytes, else owned."
    );
    let _ = writeln!(w, "    pub data: alloc::borrow::Cow<'static, [u8]>,");
    for t in &schema.tables {
        let _ = writeln!(w, "    /// `{}` rows.", t.name);
        let container = if LENT_TABLES.contains(&t.name.as_str()) {
            "Rows"
        } else {
            "Vec"
        };
        let _ = writeln!(
            w,
            "    pub {}: {container}<{}Row>,",
            t.name,
            pascal(&t.name)
        );
    }
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
    let _ = writeln!(w, "/// Magic at byte 0 of an encoded plan.");
    let _ = writeln!(w, "pub const MAGIC: &[u8; 4] = b\"EXPL\";");
    let _ = writeln!(w);
    let _ = writeln!(w, "impl Plan {{");
    for t in &schema.tables {
        let p = pascal(&t.name);
        let _ = writeln!(w, "    /// One `{}` row by validated id.", t.name);
        let singular = t.name.trim_end_matches('s');
        let accessor = if matches!(singular, "type" | "match" | "ref" | "fn" | "mod") {
            format!("{singular}_")
        } else {
            singular.to_string()
        };
        if LENT_TABLES.contains(&t.name.as_str()) {
            let _ = writeln!(w, "    #[inline] pub fn {accessor}(&self, id: {p}Id) -> {p}Row {{ self.{}.get(id.0 as usize).expect(\"validated row id\") }}", t.name);
        } else {
            let _ = writeln!(
                w,
                "    pub fn {accessor}(&self, id: {p}Id) -> &{p}Row {{ &self.{}[id.0 as usize] }}",
                t.name
            );
        }
    }
    let _ = writeln!(w, "    /// One interned string.");
    let _ = writeln!(
        w,
        "    pub fn str(&self, id: StrId) -> &str {{ &self.strings[id.0 as usize] }}"
    );
    let _ = writeln!(
        w,
        "    /// Contiguous access expands a paged pool once. Prefer `code_at` during execution."
    );
    let _ = writeln!(w, "    pub fn code(&self, c: Code) -> &[u8] {{ &self.code[c.offset as usize..(c.offset + c.len) as usize] }}");
    let _ = writeln!(w, "    /// The bytes of one data range.");
    let _ = writeln!(w, "    pub fn bytes(&self, b: Bytes) -> &[u8] {{ &self.data[b.offset as usize..(b.offset + b.len) as usize] }}");
    // Every code range a row names: what a scan of the plan's calls walks,
    // one validated body at a time (LLP 1054.000.003 D8). Plain loops and a
    // `dyn` callback: this is in every web core, and an iterator chain or a
    // generic callback is compiled once per table.
    let _ = writeln!(w, "    /// Call `f` with every code range a table row names, table by table: each one a validated body, so a walk of each is a walk of every instruction a run can reach.");
    let _ = write!(w, "    pub fn each_code(&self, f: &mut dyn FnMut(Code)) {{");
    for t in &schema.tables {
        for fl in t
            .fields
            .iter()
            .filter(|fl| matches!(parse_codec(&fl.codec), Codec::Code))
        {
            let _ = write!(
                w,
                " for r in self.{}.iter() {{ f(r.{}); }}",
                t.name, fl.name
            );
        }
    }
    let _ = writeln!(w, " }}");
    let _ = writeln!(w, "    /// Visit interned strings referenced directly by table fields. Walk code operands separately.");
    let _ = write!(
        w,
        "    pub fn each_table_string(&self, f: &mut dyn FnMut(StrId)) {{"
    );
    for t in &schema.tables {
        for fl in &t.fields {
            if matches!(parse_codec(&fl.codec), Codec::Str) {
                let _ = write!(
                    w,
                    " for r in self.{}.iter() {{ f(StrId(r.{}.0)); }}",
                    t.name, fl.name
                );
            }
        }
    }
    let _ = writeln!(w, " }}");
    for (method, ty) in [("code", "Code"), ("bytes", "Bytes")] {
        let _ = writeln!(
            w,
            "    /// Visit every {method} range in the tables when rewriting its pool."
        );
        let _ = write!(
            w,
            "    pub fn each_{method}_mut(&mut self, f: &mut dyn FnMut(&mut {ty})) {{"
        );
        for t in &schema.tables {
            for fl in t.fields.iter().filter(|fl| fl.codec == method) {
                let mutable = if LENT_TABLES.contains(&t.name.as_str()) {
                    ".to_mut()"
                } else {
                    ""
                };
                let _ = write!(
                    w,
                    " for r in self.{}{mutable}.iter_mut() {{ f(&mut r.{}); }}",
                    t.name, fl.name
                );
            }
        }
        let _ = writeln!(w, " }}");
    }
    codec::write_encode_and_structure(&mut w, &schema);
    codec::write_decode_and_validate(&mut w, &schema);

    let table_names: Vec<&str> = schema.tables.iter().map(|t| t.name.as_str()).collect();
    check_code::write_check_code(&mut w, &all_enums, &table_names);
    let _ = writeln!(w, "}}");
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("format.rs");
    std::fs::write(out, w).unwrap();
}
