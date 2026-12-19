//! `Opcode::NativeProps` serialization matching `exact_runner::stdlib::native_props`,
//! implemented without `std` or `serde_json` so `exact-core-eval` remains `#![no_std]`.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::record::quote;
use exact_plan::Value;

const MAX_SCHEMA_DEPTH: usize = 64;

/// Read a serialized property by its decoded key. The last value of a repeated key wins.
pub fn string_property(input: &str, key: &str) -> Option<String> {
    if !input.contains('\\') && !input.contains(key) {
        return None;
    }
    parse_json(input)?.get(key)?.as_str().map(String::from)
}

pub fn serialize(pairs: &[Value]) -> Option<String> {
    let est = pairs
        .iter()
        .fold(2usize, |n, v| n.saturating_add(v.text_len().max(8) + 4));
    let mut out = String::with_capacity(est.min(4096));
    out.push('{');
    let mut typed_buf = String::new();
    for pair in pairs.chunks(2) {
        let [key, value] = pair else { return None };
        let value = match value {
            Value::Option(None) => continue,
            Value::Option(Some(inner)) => inner.as_ref(),
            v => v,
        };
        let (key, schema) = match key {
            Value::List(k) => {
                let [name, schema] = &k[..] else {
                    return None;
                };
                let parsed = parse_json(schema.as_str()?)?;
                (name.as_str()?, Some(parsed))
            }
            k => (k.as_str()?, None),
        };
        if out.len() > 1 {
            out.push(',');
        }
        quote(key, &mut out);
        out.push(':');
        match (value, schema) {
            (v, Some(schema)) => {
                typed_buf.clear();
                typed_json(v, &schema, &mut typed_buf)?;
                quote(&typed_buf, &mut out);
            }
            (v, None) if v.is_str() => quote(v.text(), &mut out),
            (Value::Number(n), None) => {
                out.push('"');
                exact_num::push_js(*n, &mut out);
                out.push('"');
            }
            (Value::Bool(b), None) => out.push_str(if *b { "\"true\"" } else { "\"false\"" }),
            _ => return None,
        }
    }
    out.push('}');
    Some(out)
}

fn typed_json(v: &Value, schema: &Json, out: &mut String) -> Option<()> {
    match v {
        Value::Option(None) => out.push_str("null"),
        Value::Option(Some(inner)) => {
            typed_json(inner, schema.get("o").unwrap_or(schema), out)?;
        }
        Value::List(items) => {
            let item = schema.get("l")?;
            out.push('[');
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                typed_json(x, item, out)?;
            }
            out.push(']');
        }
        Value::Record(fields) => {
            let names = schema.get("r")?.as_array()?;
            out.push('{');
            let mut first = true;
            for (field, x) in names.iter().zip(fields.iter()) {
                if matches!(x, Value::Option(None)) {
                    continue;
                }
                if !first {
                    out.push(',');
                }
                first = false;
                let pair = field.as_array()?;
                let name = pair.first()?.as_str()?;
                let field_schema = pair.get(1)?;
                quote(name, out);
                out.push(':');
                typed_json(x, field_schema, out)?;
            }
            out.push('}');
        }
        v if v.is_str() => quote(v.as_str()?, out),
        Value::Number(n) if n.is_finite() => exact_num::push_js(*n, out),
        Value::Number(_) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        _ => return None,
    }
    Some(())
}

enum Json {
    Null,
    Bool,
    Num,
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(entries) => entries.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(input: &str) -> Option<Json> {
    let mut p = Parser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    let value = p.value(0)?;
    p.ws();
    (p.pos == p.bytes.len()).then_some(value)
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_SCHEMA_DEPTH {
            return None;
        }
        self.ws();
        match self.peek()? {
            b'"' => self.string().map(Json::Str),
            b'[' => self.array(depth + 1),
            b'{' => self.object(depth + 1),
            b't' => self.lit(b"true").map(|()| Json::Bool),
            b'f' => self.lit(b"false").map(|()| Json::Bool),
            b'n' => self.lit(b"null").map(|()| Json::Null),
            b'-' | b'0'..=b'9' => self.number().map(|()| Json::Num),
            _ => None,
        }
    }

    fn lit(&mut self, word: &[u8]) -> Option<()> {
        if self.bytes.get(self.pos..self.pos + word.len()) == Some(word) {
            self.pos += word.len();
            Some(())
        } else {
            None
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        let hit = self.peek() == Some(b);
        self.pos += usize::from(hit);
        hit
    }

    fn digits(&mut self) -> Option<()> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
        (self.pos > start).then_some(())
    }

    fn number(&mut self) -> Option<()> {
        self.eat(b'-');
        match self.peek()? {
            b'0' => self.pos += 1,
            b'1'..=b'9' => self.digits()?,
            _ => return None,
        }
        if self.eat(b'.') {
            self.digits()?;
        }
        if self.eat(b'e') || self.eat(b'E') {
            let _ = self.eat(b'+') || self.eat(b'-');
            self.digits()?;
        }
        Some(())
    }

    fn hex4(&mut self) -> Option<u16> {
        let slice = self.bytes.get(self.pos..self.pos + 4)?;
        let s = core::str::from_utf8(slice).ok()?;
        let val = u16::from_str_radix(s, 16).ok()?;
        self.pos += 4;
        Some(val)
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat(b'"') {
            return None;
        }
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            match self.bytes[self.pos] {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xD800..=0xDBFF).contains(&hi) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return None;
                                }
                                self.pos += 2;
                                let lo = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return None;
                                }
                                let cp = 0x10000
                                    + (((u32::from(hi) - 0xD800) << 10) | (u32::from(lo) - 0xDC00));
                                out.push(char::from_u32(cp)?);
                            } else {
                                out.push(char::from_u32(u32::from(hi))?);
                            }
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1F => return None,
                _ => {
                    let start = self.pos;
                    while self.pos < self.bytes.len()
                        && !matches!(self.bytes[self.pos], b'"' | b'\\' | 0x00..=0x1F)
                    {
                        self.pos += 1;
                    }
                    out.push_str(core::str::from_utf8(&self.bytes[start..self.pos]).ok()?);
                }
            }
        }
        None
    }

    fn array(&mut self, depth: usize) -> Option<Json> {
        self.pos += 1;
        let mut items = Vec::new();
        self.ws();
        if self.eat(b']') {
            return Some(Json::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.ws();
            if self.eat(b']') {
                return Some(Json::Array(items));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json> {
        self.pos += 1;
        let mut entries = Vec::new();
        self.ws();
        if self.eat(b'}') {
            return Some(Json::Object(entries));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            if !self.eat(b':') {
                return None;
            }
            entries.push((k, self.value(depth)?));
            self.ws();
            if self.eat(b'}') {
                return Some(Json::Object(entries));
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }
}
