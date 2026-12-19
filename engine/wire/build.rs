//! P15 code generator: generates Rust (`wire.rs`) and ES-module JavaScript (`wire.mjs`)
//! codecs directly from `tables/actor_v2.toml` (LLP 1192 D1, LLP 1210.003 D2).

use std::collections::BTreeMap;
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;
use toml::Value;

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_str().expect("string"))
        .collect()
}

fn fields(v: &Value) -> Vec<(&str, &str)> {
    strings(v)
        .into_iter()
        .map(|s| s.split_once(':').expect("name:type"))
        .collect()
}

fn rust_type(ty: &str) -> &'static str {
    match ty {
        "u8" => "u8",
        "u16" => "u16",
        "u32" => "u32",
        "u64" => "u64",
        "bool" => "bool",
        "text" => "String",
        "bytes" => "Vec<u8>",
        other => panic!("unsupported actor_v2 field type: {other}"),
    }
}

fn field_width(ty: &str) -> usize {
    match ty {
        "u8" | "bool" => 1,
        "u16" => 2,
        "u32" | "text" | "bytes" => 4, // Variable fields start with a u32 byte count.
        "u64" => 8,
        other => panic!("unsupported actor_v2 field type {other}"),
    }
}

fn emit_rust_reserve(out: &mut String, fields: &[(&str, &str)], prefix: &str, header: usize) {
    let mut size = header;
    let mut variable = String::new();
    for &(name, ty) in fields {
        size += field_width(ty);
        if matches!(ty, "text" | "bytes") {
            let len = format!("{prefix}.{name}.len()");
            writeln!(out, "budget.check_{ty}({len})?;").unwrap();
            write!(variable, " + {len}").unwrap();
        }
    }
    writeln!(out, "buf.reserve({size}{variable});").unwrap();
}

fn emit_rust_encode_field(out: &mut String, prefix: &str, name: &str, ty: &str) {
    match ty {
        "u8" => writeln!(out, "        buf.push({prefix}.{name});").unwrap(),
        "bool" => writeln!(out, "        buf.push(u8::from({prefix}.{name}));").unwrap(),
        "u16" | "u32" | "u64" => writeln!(
            out,
            "        buf.extend_from_slice(&{prefix}.{name}.to_le_bytes());"
        )
        .unwrap(),
        "text" | "bytes" => {
            writeln!(out, "        let b: &[u8] = {prefix}.{name}.as_ref();").unwrap();
            writeln!(
                out,
                "        buf.extend_from_slice(&(b.len() as u32).to_le_bytes());"
            )
            .unwrap();
            writeln!(out, "        buf.extend_from_slice(b);").unwrap();
        }
        other => panic!("unsupported encode type: {other}"),
    }
}

fn emit_rust_decode_field(out: &mut String, name: &str, ty: &str, check_version: bool) {
    let arg = if matches!(ty, "text" | "bytes") {
        "budget"
    } else {
        ""
    };
    writeln!(out, "        let {name} = r.read_{ty}({arg})?;").unwrap();
    if check_version && name == "version" {
        writeln!(
            out,
            "        if version != VERSION {{ return Err(WireError::VersionDisagreement {{ expected: VERSION, got: version }}); }}"
        )
        .unwrap();
    }
}

fn emit_js_size_field(out: &mut String, expr: &str, ty: &str, idx: usize) {
    let width = field_width(ty);
    let (value, limit, field) = match ty {
        "text" => (format!("encoder.encode({expr})"), "MAX_TEXT", "max_text"),
        "bytes" => (
            format!("{expr} instanceof Uint8Array ? {expr} : new Uint8Array({expr})"),
            "MAX_PAYLOAD",
            "max_bytes",
        ),
        _ => return writeln!(out, "  size += {width};").unwrap(),
    };
    writeln!(out, "  const _d{idx} = {value};").unwrap();
    writeln!(
        out,
        "  if (_d{idx}.length > {limit}) throw new Error('budget:{field}');"
    )
    .unwrap();
    writeln!(out, "  size += {width} + _d{idx}.length;").unwrap();
}

fn emit_js_write_field(out: &mut String, expr: &str, ty: &str, idx: usize) {
    match ty {
        "u8" => writeln!(out, "  view.setUint8(off, {expr}); off += 1;").unwrap(),
        "bool" => writeln!(out, "  view.setUint8(off, {expr} ? 1 : 0); off += 1;").unwrap(),
        "u16" => writeln!(out, "  view.setUint16(off, {expr}, true); off += 2;").unwrap(),
        "u32" => writeln!(out, "  view.setUint32(off, {expr}, true); off += 4;").unwrap(),
        "u64" => writeln!(
            out,
            "  view.setBigUint64(off, BigInt({expr}), true); off += 8;"
        )
        .unwrap(),
        "text" | "bytes" => {
            writeln!(
                out,
                "  view.setUint32(off, _d{idx}.length, true); off += 4;"
            )
            .unwrap();
            writeln!(out, "  out.set(_d{idx}, off); off += _d{idx}.length;").unwrap();
        }
        other => panic!("unsupported js write type: {other}"),
    }
}

fn emit_js_read_field(out: &mut String, name: &str, ty: &str, check_version: bool) {
    match ty {
        "u8" => writeln!(out, "  const {name} = r.readU8();").unwrap(),
        "bool" => writeln!(out, "  const {name} = r.readBool();").unwrap(),
        "u16" => {
            writeln!(out, "  const {name} = r.readU16();").unwrap();
            if check_version && name == "version" {
                writeln!(
                    out,
                    "  if ({name} !== VERSION) throw new Error(`version_disagreement:${{VERSION}}:${{{name}}}`);"
                )
                .unwrap();
            }
        }
        "u32" => writeln!(out, "  const {name} = r.readU32();").unwrap(),
        "u64" => writeln!(out, "  const {name} = r.readU64();").unwrap(),
        "text" => writeln!(out, "  const {name} = r.readText(budget);").unwrap(),
        "bytes" => writeln!(out, "  const {name} = r.readBytes(budget);").unwrap(),
        other => panic!("unsupported js read type: {other}"),
    }
}

fn main() {
    println!("cargo:rerun-if-changed=tables/actor_v2.toml");
    let text = fs::read_to_string("tables/actor_v2.toml").expect("read tables/actor_v2.toml");
    let t: Value = toml::from_str(&text).expect("parse tables/actor_v2.toml");

    let proto = &t["protocol"];
    let version = proto["version"].as_integer().unwrap() as u16;
    let max_payload = proto["max_payload"].as_integer().unwrap() as usize;
    let max_text = proto["max_text"].as_integer().unwrap() as usize;
    let max_alloc_bytes = proto["max_alloc_bytes"].as_integer().unwrap() as usize;
    let max_items = proto["max_items"].as_integer().unwrap() as usize;
    let max_depth = proto["max_depth"].as_integer().unwrap() as usize;

    let mut rs = String::new();
    let mut js = String::new();

    writeln!(
        rs,
        "// Generated from tables/actor_v2.toml (P15). Edit the table, never this file.\n\
         pub const VERSION: u16 = {version};\n\
         pub const MAX_PAYLOAD: usize = {max_payload};\n\
         pub const MAX_TEXT: usize = {max_text};\n\
         pub const MAX_ALLOC_BYTES: usize = {max_alloc_bytes};\n\
         pub const MAX_ITEMS: usize = {max_items};\n\
         pub const MAX_DEPTH: usize = {max_depth};\n"
    )
    .unwrap();

    writeln!(
        js,
        "// Generated from tables/actor_v2.toml (P15). Edit the table, never this file.\n\
         export const VERSION = {version};\n\
         export const MAX_PAYLOAD = {max_payload};\n\
         export const MAX_TEXT = {max_text};\n\
         export const MAX_ALLOC_BYTES = {max_alloc_bytes};\n\
         export const MAX_ITEMS = {max_items};\n\
         export const MAX_DEPTH = {max_depth};\n\
         const encoder = new TextEncoder();\n\
         const decoder = new TextDecoder('utf-8', {{ fatal: true }});\n\
         export const DEFAULT_BUDGET = Object.freeze({{\n\
           maxBytes: MAX_PAYLOAD,\n\
           maxText: MAX_TEXT,\n\
           maxAllocBytes: MAX_ALLOC_BYTES,\n\
           maxItems: MAX_ITEMS,\n\
           maxDepth: MAX_DEPTH,\n\
         }});\n"
    )
    .unwrap();

    writeln!(
        rs,
        "#[derive(Clone, Debug, PartialEq, Eq)]\n\
         pub enum WireError {{\n\
             VersionDisagreement {{ expected: u16, got: u16 }},\n\
             Truncated,\n\
             TrailingBytes {{ remaining: usize }},\n\
             UnknownMessage(u8),\n\
             UnknownVariant {{ enum_name: &'static str, value: u8 }},\n\
             InvalidBool(u8),\n\
             InvalidUtf8,\n\
             Budget(BudgetError),\n\
         }}\n\
         impl From<BudgetError> for WireError {{\n\
             fn from(e: BudgetError) -> Self {{ Self::Budget(e) }}\n\
         }}\n\
         struct Reader<'a> {{ bytes: &'a [u8], pos: usize }}\n\
         impl<'a> Reader<'a> {{\n\
             fn new(bytes: &'a [u8]) -> Self {{ Self {{ bytes, pos: 0 }} }}\n\
             #[inline] fn remaining(&self) -> usize {{ self.bytes.len() - self.pos }}\n\
             #[inline] fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {{\n\
                 if n > self.bytes.len() - self.pos {{ return Err(WireError::Truncated); }}\n\
                 let start = self.pos;\n\
                 self.pos = start + n;\n\
                 Ok(&self.bytes[start..start + n])\n\
             }}\n\
             #[inline] fn read_u8(&mut self) -> Result<u8, WireError> {{ Ok(self.take(1)?[0]) }}\n\
             fn read_bool(&mut self) -> Result<bool, WireError> {{\n\
                 match self.read_u8()? {{ 0 => Ok(false), 1 => Ok(true), v => Err(WireError::InvalidBool(v)) }}\n\
             }}\n\
             #[inline] fn read_u16(&mut self) -> Result<u16, WireError> {{\n\
                 Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))\n\
             }}\n\
             #[inline] fn read_u32(&mut self) -> Result<u32, WireError> {{\n\
                 Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))\n\
             }}\n\
             #[inline] fn read_u64(&mut self) -> Result<u64, WireError> {{\n\
                 Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))\n\
             }}\n\
             fn read_text(&mut self, budget: &DecodeBudget) -> Result<String, WireError> {{\n\
                 let len = self.read_u32()? as usize;\n\
                 if len == 0 {{ return Ok(String::new()); }}\n\
                 budget.check_text(len)?;\n\
                 budget.check_alloc(len, self.remaining())?;\n\
                 let slice = self.take(len)?;\n\
                 std::str::from_utf8(slice).map(str::to_owned).map_err(|_| WireError::InvalidUtf8)\n\
             }}\n\
             fn read_bytes(&mut self, budget: &DecodeBudget) -> Result<Vec<u8>, WireError> {{\n\
                 let len = self.read_u32()? as usize;\n\
                 if len == 0 {{ return Ok(Vec::new()); }}\n\
                 budget.check_bytes(len)?;\n\
                 budget.check_alloc(len, self.remaining())?;\n\
                 Ok(self.take(len)?.to_vec())\n\
             }}\n\
             fn finish(&self) -> Result<(), WireError> {{\n\
                 let rem = self.remaining();\n\
                 if rem == 0 {{ Ok(()) }} else {{ Err(WireError::TrailingBytes {{ remaining: rem }}) }}\n\
             }}\n\
         }}\n"
    )
    .unwrap();

    writeln!(
        js,
        "class Reader {{\n\
           constructor(bytes) {{\n\
             this.bytes = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);\n\
             this.view = new DataView(this.bytes.buffer, this.bytes.byteOffset, this.bytes.byteLength);\n\
             this.pos = 0;\n\
           }}\n\
           remaining() {{ return this.bytes.length - this.pos; }}\n\
           take(n) {{\n\
             if (n < 0 || this.pos + n > this.bytes.length) throw new Error('truncated');\n\
             const s = this.bytes.subarray(this.pos, this.pos + n);\n\
             this.pos += n;\n\
             return s;\n\
           }}\n\
           readU8() {{ const v = this.view.getUint8(this.pos); this.pos += 1; return v; }}\n\
           readBool() {{\n\
             if (this.remaining() < 1) throw new Error('truncated');\n\
             const v = this.readU8();\n\
             if (v === 0) return false;\n\
             if (v === 1) return true;\n\
             throw new Error(`invalid_bool:${{v}}`);\n\
           }}\n\
           readU16() {{ if (this.remaining() < 2) throw new Error('truncated'); const v = this.view.getUint16(this.pos, true); this.pos += 2; return v; }}\n\
           readU32() {{ if (this.remaining() < 4) throw new Error('truncated'); const v = this.view.getUint32(this.pos, true); this.pos += 4; return v; }}\n\
           readU64() {{ if (this.remaining() < 8) throw new Error('truncated'); const v = this.view.getBigUint64(this.pos, true); this.pos += 8; return v; }}\n\
           readText(budget) {{\n\
             const len = this.readU32();\n\
             if (len === 0) return '';\n\
             if (len > budget.maxText) throw new Error('budget:max_text');\n\
             const cap = Math.min(budget.maxAllocBytes, this.remaining() * 64);\n\
             if (len > cap) throw new Error('budget:max_alloc_bytes');\n\
             return decoder.decode(this.take(len));\n\
           }}\n\
           readBytes(budget) {{\n\
             const len = this.readU32();\n\
             if (len === 0) return new Uint8Array(0);\n\
             if (len > budget.maxBytes) throw new Error('budget:max_bytes');\n\
             const cap = Math.min(budget.maxAllocBytes, this.remaining() * 64);\n\
             if (len > cap) throw new Error('budget:max_alloc_bytes');\n\
             return new Uint8Array(this.take(len));\n\
           }}\n\
           finish() {{ if (this.remaining() !== 0) throw new Error(`trailing_bytes:${{this.remaining()}}`); }}\n\
         }}\n"
    )
    .unwrap();

    // Enums
    for (name, values) in t["enum"].as_table().unwrap() {
        let variants = strings(values);
        writeln!(
            rs,
            "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]"
        )
        .unwrap();
        writeln!(rs, "#[repr(u8)]").unwrap();
        writeln!(rs, "pub enum {name} {{").unwrap();
        for (i, v) in variants.iter().enumerate() {
            writeln!(rs, "    {v} = {i},").unwrap();
        }
        writeln!(rs, "}}").unwrap();
        writeln!(rs, "impl {name} {{").unwrap();
        writeln!(rs, "    pub fn decode(v: u8) -> Result<Self, WireError> {{").unwrap();
        writeln!(rs, "        match v {{").unwrap();
        for (i, v) in variants.iter().enumerate() {
            writeln!(rs, "            {i} => Ok(Self::{v}),").unwrap();
        }
        writeln!(
            rs,
            "            other => Err(WireError::UnknownVariant {{ enum_name: {name:?}, value: other }}),"
        )
        .unwrap();
        writeln!(rs, "        }}\n    }}\n}}").unwrap();

        let map: BTreeMap<&str, usize> =
            variants.iter().enumerate().map(|(i, v)| (*v, i)).collect();
        writeln!(
            js,
            "export const {name} = Object.freeze({});",
            serde_json::to_string(&map).unwrap()
        )
        .unwrap();
    }

    // Envelope
    let env_fields = fields(&t["envelope"]["fields"]);
    writeln!(rs, "\n#[derive(Clone, Debug, PartialEq, Eq)]").unwrap();
    writeln!(rs, "pub struct Envelope {{").unwrap();
    for (fname, fty) in &env_fields {
        writeln!(rs, "    pub {fname}: {},", rust_type(fty)).unwrap();
    }
    writeln!(rs, "}}").unwrap();
    let encoder = r#"
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let mut buf = Vec::new();
        self.encode_into(&mut buf)?;
        Ok(buf)
    }

    /// Append one frame. A budget refusal leaves the buffer unchanged.
    pub fn encode_into(&self, buf: &mut Vec<u8>) -> Result<(), WireError> {
        let budget = DecodeBudget::default();
"#;
    writeln!(rs, "impl Envelope {{{encoder}").unwrap();
    emit_rust_reserve(&mut rs, &env_fields, "self", 0);
    for (fname, fty) in &env_fields {
        emit_rust_encode_field(&mut rs, "self", fname, fty);
    }
    writeln!(rs, "        Ok(())\n    }}").unwrap();
    writeln!(
        rs,
        "    pub fn decode(bytes: &[u8], budget: &DecodeBudget) -> Result<Self, WireError> {{\n\
             let mut r = Reader::new(bytes);"
    )
    .unwrap();
    for (fname, fty) in &env_fields {
        emit_rust_decode_field(&mut rs, fname, fty, true);
    }
    writeln!(rs, "        r.finish()?;").unwrap();
    let fnames: Vec<&str> = env_fields.iter().map(|(n, _)| *n).collect();
    writeln!(
        rs,
        "        Ok(Self {{ {} }})\n    }}\n}}",
        fnames.join(", ")
    )
    .unwrap();

    writeln!(
        js,
        "\nexport function encodeEnvelope(env) {{\n  let size = 0;"
    )
    .unwrap();
    for (idx, (fname, fty)) in env_fields.iter().enumerate() {
        emit_js_size_field(&mut js, &format!("env.{fname}"), fty, idx);
    }
    writeln!(
        js,
        "  const out = new Uint8Array(size);\n\
           const view = new DataView(out.buffer);\n\
           let off = 0;"
    )
    .unwrap();
    for (idx, (fname, fty)) in env_fields.iter().enumerate() {
        emit_js_write_field(&mut js, &format!("env.{fname}"), fty, idx);
    }
    writeln!(js, "  return out;\n}}").unwrap();

    writeln!(js, "export function decodeEnvelope(bytes, budget = DEFAULT_BUDGET) {{\n  const r = new Reader(bytes);").unwrap();
    for (fname, fty) in &env_fields {
        emit_js_read_field(&mut js, fname, fty, true);
    }
    writeln!(
        js,
        "  r.finish();\n  return {{ {} }};\n}}",
        fnames.join(", ")
    )
    .unwrap();

    // Messages
    let msgs = t["message"].as_table().unwrap();
    let mut msg_ids = BTreeMap::new();
    for (mname, mval) in msgs {
        let id = mval["id"].as_integer().unwrap() as u8;
        let mfields = fields(&mval["fields"]);
        msg_ids.insert(mname.as_str(), id);

        writeln!(rs, "\n#[derive(Clone, Debug, PartialEq, Eq)]").unwrap();
        writeln!(rs, "pub struct {mname} {{").unwrap();
        for (fname, fty) in &mfields {
            writeln!(rs, "    pub {fname}: {},", rust_type(fty)).unwrap();
        }
        writeln!(rs, "}}").unwrap();
    }

    writeln!(rs, "\n#[derive(Clone, Debug, PartialEq, Eq)]").unwrap();
    writeln!(rs, "pub enum Message {{").unwrap();
    for mname in msgs.keys() {
        writeln!(rs, "    {mname}({mname}),").unwrap();
    }
    writeln!(rs, "}}").unwrap();

    writeln!(rs, "impl Message {{{encoder}        match self {{").unwrap();
    for (mname, mval) in msgs {
        let id = mval["id"].as_integer().unwrap() as u8;
        let mfields = fields(&mval["fields"]);
        writeln!(rs, "            Self::{mname}(m) => {{").unwrap();
        emit_rust_reserve(&mut rs, &mfields, "m", 3);
        writeln!(
            rs,
            "                buf.extend_from_slice(&VERSION.to_le_bytes());"
        )
        .unwrap();
        writeln!(rs, "                buf.push({id});").unwrap();
        for (fname, fty) in &mfields {
            emit_rust_encode_field(&mut rs, "m", fname, fty);
        }
        writeln!(rs, "            }}").unwrap();
    }
    writeln!(rs, "        }}\n        Ok(())\n    }}").unwrap();

    writeln!(
        rs,
        "    pub fn decode(bytes: &[u8], budget: &DecodeBudget) -> Result<Self, WireError> {{\n\
             let mut r = Reader::new(bytes);\n\
             let version = r.read_u16()?;\n\
             if version != VERSION {{ return Err(WireError::VersionDisagreement {{ expected: VERSION, got: version }}); }}\n\
             let id = r.read_u8()?;\n\
             let msg = match id {{"
    )
    .unwrap();
    for (mname, mval) in msgs {
        let id = mval["id"].as_integer().unwrap() as u8;
        let mfields = fields(&mval["fields"]);
        writeln!(rs, "            {id} => {{").unwrap();
        for (fname, fty) in &mfields {
            emit_rust_decode_field(&mut rs, fname, fty, false);
        }
        let mnames: Vec<&str> = mfields.iter().map(|(n, _)| *n).collect();
        writeln!(
            rs,
            "                Self::{mname}({mname} {{ {} }})\n            }}",
            mnames.join(", ")
        )
        .unwrap();
    }
    writeln!(
        rs,
        "            other => return Err(WireError::UnknownMessage(other)),\n        }};"
    )
    .unwrap();
    writeln!(rs, "        r.finish()?;\n        Ok(msg)\n    }}\n}}").unwrap();

    writeln!(
        js,
        "\nexport const MESSAGE_IDS = Object.freeze({});",
        serde_json::to_string(&msg_ids).unwrap()
    )
    .unwrap();
    writeln!(
        js,
        "export function encodeMessage(kind, body) {{\n  let size = 3;"
    )
    .unwrap();
    for (mname, mval) in msgs {
        let id = mval["id"].as_integer().unwrap() as u8;
        let mfields = fields(&mval["fields"]);
        writeln!(js, "  if (kind === {mname:?}) {{").unwrap();
        for (idx, (fname, fty)) in mfields.iter().enumerate() {
            emit_js_size_field(&mut js, &format!("body.{fname}"), fty, idx);
        }
        writeln!(
            js,
            "    const out = new Uint8Array(size);\n\
                 const view = new DataView(out.buffer);\n\
                 let off = 0;\n\
                 view.setUint16(off, VERSION, true); off += 2;\n\
                 view.setUint8(off, {id}); off += 1;"
        )
        .unwrap();
        for (idx, (fname, fty)) in mfields.iter().enumerate() {
            emit_js_write_field(&mut js, &format!("body.{fname}"), fty, idx);
        }
        writeln!(js, "    return out;\n  }}").unwrap();
    }
    writeln!(js, "  throw new Error(`unknown_message:${{kind}}`);\n}}").unwrap();

    writeln!(
        js,
        "export function decodeMessage(bytes, budget = DEFAULT_BUDGET) {{\n\
           const r = new Reader(bytes);\n\
           const version = r.readU16();\n\
           if (version !== VERSION) throw new Error(`version_disagreement:${{VERSION}}:${{version}}`);\n\
           const id = r.readU8();"
    )
    .unwrap();
    for (mname, mval) in msgs {
        let id = mval["id"].as_integer().unwrap() as u8;
        let mfields = fields(&mval["fields"]);
        writeln!(js, "  if (id === {id}) {{").unwrap();
        for (fname, fty) in &mfields {
            emit_js_read_field(&mut js, fname, fty, false);
        }
        let mnames: Vec<&str> = mfields.iter().map(|(n, _)| *n).collect();
        writeln!(
            js,
            "    r.finish();\n    return {{ kind: {mname:?}, body: {{ {} }} }};\n  }}",
            mnames.join(", ")
        )
        .unwrap();
    }
    writeln!(js, "  throw new Error(`unknown_message:${{id}}`);\n}}").unwrap();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out_dir.join("wire.rs"), rs).unwrap();
    fs::write(out_dir.join("wire.mjs"), js).unwrap();
}
