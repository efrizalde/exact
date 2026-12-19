//! JSON text to values, as serde_json 1.0 reads it: its grammar, its errors
//! and the line and column it reports them at, and its recursion limit of
//! 128 — except that a number with a fraction or an exponent (or past 64
//! bits) is correctly rounded (`exact_num`), so a value JavaScript wrote
//! arrives as exactly JavaScript's value. serde_json's parser can land one
//! unit in the last place away for 16–17 digit numbers.

use crate::json::{Json, Number, Object};
use exact_plan::Value;
use std::fmt;
use std::sync::Arc;

/// Why text is not JSON, and where: serde_json's message and position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: Code,
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    EofWhileParsingList,
    EofWhileParsingObject,
    EofWhileParsingString,
    EofWhileParsingValue,
    ExpectedColon,
    ExpectedListCommaOrEnd,
    ExpectedObjectCommaOrEnd,
    ExpectedSomeIdent,
    ExpectedSomeValue,
    InvalidEscape,
    InvalidNumber,
    NumberOutOfRange,
    InvalidUnicodeCodePoint,
    ControlCharacterWhileParsingString,
    KeyMustBeAString,
    LoneLeadingSurrogateInHexEscape,
    TrailingComma,
    TrailingCharacters,
    UnexpectedEndOfHexEscape,
    RecursionLimitExceeded,
}

impl Code {
    fn text(self) -> &'static str {
        match self {
            Code::EofWhileParsingList => "EOF while parsing a list",
            Code::EofWhileParsingObject => "EOF while parsing an object",
            Code::EofWhileParsingString => "EOF while parsing a string",
            Code::EofWhileParsingValue => "EOF while parsing a value",
            Code::ExpectedColon => "expected `:`",
            Code::ExpectedListCommaOrEnd => "expected `,` or `]`",
            Code::ExpectedObjectCommaOrEnd => "expected `,` or `}`",
            Code::ExpectedSomeIdent => "expected ident",
            Code::ExpectedSomeValue => "expected value",
            Code::InvalidEscape => "invalid escape",
            Code::InvalidNumber => "invalid number",
            Code::NumberOutOfRange => "number out of range",
            Code::InvalidUnicodeCodePoint => "invalid unicode code point",
            Code::ControlCharacterWhileParsingString => {
                "control character (\\u0000-\\u001F) found while parsing a string"
            }
            Code::KeyMustBeAString => "key must be a string",
            Code::LoneLeadingSurrogateInHexEscape => "lone leading surrogate in hex escape",
            Code::TrailingComma => "trailing comma",
            Code::TrailingCharacters => "trailing characters",
            Code::UnexpectedEndOfHexEscape => "unexpected end of hex escape",
            Code::RecursionLimitExceeded => "recursion limit exceeded",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at line {} column {}",
            self.code.text(),
            self.line,
            self.column
        )
    }
}

impl std::error::Error for Error {}

/// `bytes` as one JSON value, with nothing but whitespace after it.
pub fn parse(bytes: &[u8]) -> Result<Json, Error> {
    let mut parser = Parser::new(bytes);
    let value = parser.value(Tree)?;
    parser.end()?;
    Ok(value)
}

/// What a caller makes of each kind of value, as the parser reaches it.
pub(crate) trait Visit: Sized {
    type Out;
    fn null(self) -> Self::Out;
    fn bool(self, value: bool) -> Self::Out;
    fn number(self, value: Number) -> Self::Out;
    fn string(self, value: &str) -> Self::Out;
    /// Pull every element through `items` (until it answers `None`).
    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, Error>;
    /// Pull every member through `members` (until its key is `None`).
    fn object(self, members: &mut Members<'_, '_>) -> Result<Self::Out, Error>;
}

/// The value tree.
pub(crate) struct Tree;

impl Visit for Tree {
    type Out = Json;
    fn null(self) -> Json {
        Json::Null
    }
    fn bool(self, value: bool) -> Json {
        Json::Bool(value)
    }
    fn number(self, value: Number) -> Json {
        Json::Number(value)
    }
    fn string(self, value: &str) -> Json {
        Json::String(value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Json, Error> {
        let base = items.parser.json_scratch.len();
        while let Some(item) = items.next(Tree)? {
            items.parser.json_scratch.push(item);
        }
        Ok(Json::Array(take_tail(&mut items.parser.json_scratch, base)))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Json, Error> {
        let base = members.member_scratch_len();
        while let Some(key) = members.key_shared()? {
            let value = members.value(Tree)?;
            members.push_member(key, value);
        }
        Ok(Json::Object(members.finish_object(base)))
    }
}

// Small siblings share scratch space. Give a large outer container its
// buffer directly so finishing it never needs a second full-size allocation.
fn take_tail<T>(scratch: &mut Vec<T>, base: usize) -> Vec<T> {
    if base == 0 && scratch.len() >= 64 {
        let mut out = std::mem::take(scratch);
        out.shrink_to_fit();
        out
    } else {
        scratch.drain(base..).collect()
    }
}

#[derive(Default)]
struct KeyInterner {
    slots: Vec<Option<Arc<String>>>,
}

impl KeyInterner {
    const MASK: usize = 127;

    #[inline]
    fn intern(&mut self, key: &str, enable: bool) -> Arc<String> {
        if !enable {
            return Arc::new(key.to_owned());
        }
        if self.slots.is_empty() {
            self.slots.resize_with(Self::MASK + 1, || None);
        }
        let base = hash_key(key.as_bytes()) & Self::MASK;
        let mut empty = None;
        for step in 0..4 {
            let idx = (base + step) & Self::MASK;
            match &self.slots[idx] {
                Some(existing) if existing.as_str() == key => return Arc::clone(existing),
                Some(_) => {}
                None => {
                    empty = Some(idx);
                    break;
                }
            }
        }
        let arc = Arc::new(key.to_owned());
        let idx = empty.unwrap_or(base);
        self.slots[idx] = Some(Arc::clone(&arc));
        arc
    }
}

#[inline]
fn hash_key(bytes: &[u8]) -> usize {
    let mut h = (bytes.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
        h = (h ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
        i += 8;
    }
    for &b in &bytes[i..] {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    ((h ^ (h >> 32)) ^ (h >> 16)) as usize
}

pub(crate) struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    /// serde_json's `remaining_depth`.
    depth: u8,
    scratch: Vec<u8>,
    json_scratch: Vec<Json>,
    member_scratch: Vec<(Arc<String>, Json)>,
    value_scratch: Vec<Value>,
    keys: KeyInterner,
}

/// An array's elements, pulled one at a time.
pub(crate) struct Items<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

/// An object's members, pulled a key and then its value at a time.
pub(crate) struct Members<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Parser {
            bytes,
            at: 0,
            depth: 128,
            scratch: Vec::new(),
            json_scratch: Vec::new(),
            member_scratch: Vec::new(),
            value_scratch: Vec::new(),
            keys: KeyInterner::default(),
        }
    }

    /// serde_json's line (from 1) and column (bytes since the line began).
    fn error_at(&self, at: usize, code: Code) -> Error {
        let line_start = self.bytes[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |p| p + 1);
        let line = 1 + self.bytes[..line_start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        Error {
            code,
            line,
            column: at - line_start,
        }
    }

    /// An error caused by a byte already consumed.
    fn error(&self, code: Code) -> Error {
        self.error_at(self.at, code)
    }

    /// An error caused by the byte not yet consumed.
    fn peek_error(&self, code: Code) -> Error {
        self.error_at((self.at + 1).min(self.bytes.len()), code)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// The next byte after whitespace, not consumed.
    #[inline]
    fn whitespace(&mut self) -> Option<u8> {
        let bytes = self.bytes;
        let mut at = self.at;
        while at < bytes.len() {
            let b = bytes[at];
            if b != b' ' && b != b'\n' && b != b'\t' && b != b'\r' {
                self.at = at;
                return Some(b);
            }
            at += 1;
        }
        self.at = at;
        None
    }

    /// Only whitespace remains.
    pub(crate) fn end(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Ok(()),
        }
    }

    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        let Some(peek) = self.whitespace() else {
            return Err(self.peek_error(Code::EofWhileParsingValue));
        };
        match peek {
            b'n' => {
                self.at += 1;
                self.ident(b"ull")?;
                Ok(visit.null())
            }
            b't' => {
                self.at += 1;
                self.ident(b"rue")?;
                Ok(visit.bool(true))
            }
            b'f' => {
                self.at += 1;
                self.ident(b"alse")?;
                Ok(visit.bool(false))
            }
            b'-' => {
                let start = self.at;
                self.at += 1;
                Ok(visit.number(self.number(start, false)?))
            }
            b'0'..=b'9' => {
                let start = self.at;
                Ok(visit.number(self.number(start, true)?))
            }
            b'"' => {
                self.at += 1;
                let text = self.string()?;
                Ok(visit.string(text))
            }
            b'[' => {
                self.enter()?;
                self.at += 1;
                let out = visit.array(&mut Items {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_array()?;
                Ok(out)
            }
            b'{' => {
                self.enter()?;
                self.at += 1;
                let out = visit.object(&mut Members {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_object()?;
                Ok(out)
            }
            _ => Err(self.peek_error(Code::ExpectedSomeValue)),
        }
    }

    fn enter(&mut self) -> Result<(), Error> {
        self.depth -= 1;
        if self.depth == 0 {
            return Err(self.peek_error(Code::RecursionLimitExceeded));
        }
        Ok(())
    }

    fn end_array(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b']') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => {
                self.at += 1;
                match self.whitespace() {
                    Some(b']') => Err(self.peek_error(Code::TrailingComma)),
                    _ => Err(self.peek_error(Code::TrailingCharacters)),
                }
            }
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingList)),
        }
    }

    fn end_object(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b'}') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => Err(self.peek_error(Code::TrailingComma)),
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingObject)),
        }
    }

    #[inline]
    fn ident(&mut self, rest: &[u8]) -> Result<(), Error> {
        if self.bytes.get(self.at..self.at + rest.len()) == Some(rest) {
            self.at += rest.len();
            return Ok(());
        }
        for &expected in rest {
            match self.next() {
                None => return Err(self.error(Code::EofWhileParsingValue)),
                Some(byte) if byte != expected => return Err(self.error(Code::ExpectedSomeIdent)),
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// A number whose text began at `start` (its `-`, if negative, already
    /// consumed). An integer that fits 64 bits stays an integer; anything
    /// else is a float, read from its whole text and correctly rounded.
    fn number(&mut self, start: usize, positive: bool) -> Result<Number, Error> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut significand = 0u64;
        let mut overflowed = false;
        let mut zero = true;
        match self.next() {
            None => return Err(self.error(Code::EofWhileParsingValue)),
            Some(b'0') => {
                if self.at < len && bytes[self.at].is_ascii_digit() {
                    return Err(self.peek_error(Code::InvalidNumber));
                }
            }
            Some(first @ b'1'..=b'9') => {
                significand = u64::from(first - b'0');
                zero = false;
                let mut at = self.at;
                // Any 19 decimal digits fit in a u64, including the first.
                let safe_end = len.min(at + 18);
                while at < safe_end {
                    let d = bytes[at].wrapping_sub(b'0');
                    if d >= 10 {
                        break;
                    }
                    significand = significand * 10 + u64::from(d);
                    at += 1;
                }
                while at < len {
                    let d = bytes[at].wrapping_sub(b'0');
                    if d >= 10 {
                        break;
                    }
                    at += 1;
                    match significand
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(u64::from(d)))
                    {
                        Some(n) if !overflowed => significand = n,
                        _ => overflowed = true,
                    }
                }
                self.at = at;
            }
            Some(_) => return Err(self.error(Code::InvalidNumber)),
        }
        let mut float = overflowed;
        if self.at < len && bytes[self.at] == b'.' {
            float = true;
            let mut at = self.at + 1;
            let frac_start = at;
            while at < len {
                let b = bytes[at];
                if !b.is_ascii_digit() {
                    break;
                }
                zero &= b == b'0';
                at += 1;
            }
            self.at = at;
            if at == frac_start {
                return Err(match self.peek() {
                    Some(_) => self.peek_error(Code::InvalidNumber),
                    None => self.peek_error(Code::EofWhileParsingValue),
                });
            }
        }
        if self.at < len && matches!(bytes[self.at], b'e' | b'E') {
            float = true;
            self.at += 1;
            let positive_exponent = match self.peek() {
                Some(b'+') => {
                    self.at += 1;
                    true
                }
                Some(b'-') => {
                    self.at += 1;
                    false
                }
                _ => true,
            };
            let mut exponent = match self.next() {
                None => return Err(self.error(Code::EofWhileParsingValue)),
                Some(d @ b'0'..=b'9') => i32::from(d - b'0'),
                Some(_) => return Err(self.error(Code::InvalidNumber)),
            };
            while self.at < len && bytes[self.at].is_ascii_digit() {
                let d = i32::from(bytes[self.at] - b'0');
                self.at += 1;
                if exponent > (i32::MAX - d) / 10 {
                    // serde_json stops here: a nonzero number is out of
                    // range, the rest (a zero, or a vanishing negative
                    // exponent) is a zero of the number's sign.
                    if !zero && positive_exponent {
                        return Err(self.error(Code::NumberOutOfRange));
                    }
                    while self.at < len && bytes[self.at].is_ascii_digit() {
                        self.at += 1;
                    }
                    return Ok(Number::Float(if positive { 0.0 } else { -0.0 }));
                }
                exponent = exponent * 10 + d;
            }
        }
        if !float {
            return Ok(if positive {
                Number::PosInt(significand)
            } else if significand == 0 {
                Number::Float(-0.0)
            } else if significand <= 1 << 63 {
                Number::NegInt((significand as i64).wrapping_neg())
            } else {
                Number::Float(-(significand as f64))
            });
        }
        // The text is JSON number syntax, which is ASCII and which the
        // decimal reader accepts.
        let text = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or_default();
        match exact_num::parse_f64(text) {
            Ok(value) if value.is_finite() => Ok(Number::Float(value)),
            _ => Err(self.error(Code::NumberOutOfRange)),
        }
    }

    /// A string after its opening quote: borrowed from the input when it has
    /// no escapes. Its UTF-8 is checked; escapes must pair their surrogates.
    fn string(&mut self) -> Result<&str, Error> {
        self.scratch.clear();
        let mut start = self.at;
        loop {
            self.at = scan_plain_string(self.bytes, self.at);
            match self.peek() {
                None => return Err(self.error(Code::EofWhileParsingString)),
                Some(b'"') => {
                    let text: &[u8] = if self.scratch.is_empty() {
                        &self.bytes[start..self.at]
                    } else {
                        self.scratch.extend_from_slice(&self.bytes[start..self.at]);
                        &self.scratch
                    };
                    self.at += 1;
                    return std::str::from_utf8(text).map_err(|err| {
                        let mut error = self.error_at(self.at, Code::InvalidUnicodeCodePoint);
                        error.column = error.column.saturating_sub(text.len() - err.valid_up_to());
                        error
                    });
                }
                Some(b'\\') => {
                    self.scratch.extend_from_slice(&self.bytes[start..self.at]);
                    self.at += 1;
                    self.escape()?;
                    start = self.at;
                }
                Some(_) => {
                    self.at += 1;
                    return Err(self.error(Code::ControlCharacterWhileParsingString));
                }
            }
        }
    }

    fn escape(&mut self) -> Result<(), Error> {
        let byte = match self.next() {
            None => return Err(self.error(Code::EofWhileParsingString)),
            Some(b'"') => b'"',
            Some(b'\\') => b'\\',
            Some(b'/') => b'/',
            Some(b'b') => 0x08,
            Some(b'f') => 0x0c,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => return self.unicode_escape(),
            Some(_) => return Err(self.error(Code::InvalidEscape)),
        };
        self.scratch.push(byte);
        Ok(())
    }

    fn hex4(&mut self) -> Result<u16, Error> {
        let Some(four) = self.bytes.get(self.at..self.at + 4) else {
            self.at = self.bytes.len();
            return Err(self.error(Code::EofWhileParsingString));
        };
        self.at += 4;
        let d0 = HEX_LUT[four[0] as usize];
        let d1 = HEX_LUT[four[1] as usize];
        let d2 = HEX_LUT[four[2] as usize];
        let d3 = HEX_LUT[four[3] as usize];
        if (d0 | d1 | d2 | d3) & 0x80 != 0 {
            return Err(self.error(Code::InvalidEscape));
        }
        Ok((u16::from(d0) << 12) | (u16::from(d1) << 8) | (u16::from(d2) << 4) | u16::from(d3))
    }

    fn unicode_escape(&mut self) -> Result<(), Error> {
        let n = self.hex4()?;
        let code = match n {
            0xDC00..=0xDFFF => return Err(self.error(Code::LoneLeadingSurrogateInHexEscape)),
            0xD800..=0xDBFF => {
                for expected in *b"\\u" {
                    match self.peek() {
                        None => return Err(self.error(Code::EofWhileParsingString)),
                        Some(byte) => {
                            self.at += 1;
                            if byte != expected {
                                return Err(self.error(Code::UnexpectedEndOfHexEscape));
                            }
                        }
                    }
                }
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return Err(self.error(Code::LoneLeadingSurrogateInHexEscape));
                }
                0x1_0000 + ((u32::from(n - 0xD800) << 10) | u32::from(low - 0xDC00))
            }
            _ => u32::from(n),
        };
        // Every code here is a scalar value: surrogates were paired above.
        let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        self.scratch
            .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }
}

const HEX_LUT: [u8; 256] = {
    let mut table = [0xFFu8; 256];
    let mut i = 0u8;
    while i < 10 {
        table[(b'0' + i) as usize] = i;
        i += 1;
    }
    let mut j = 0u8;
    while j < 6 {
        table[(b'a' + j) as usize] = 10 + j;
        table[(b'A' + j) as usize] = 10 + j;
        j += 1;
    }
    table
};

/// Advance past bytes that are neither `"`, `\`, nor control chars (`< 0x20`),
/// scanning 8 ASCII bytes per iteration via SWAR.
#[inline]
fn scan_plain_string(bytes: &[u8], mut at: usize) -> usize {
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    const QUOTE: u64 = LO * (b'"' as u64);
    const SLASH: u64 = LO * (b'\\' as u64);
    const CTRL: u64 = LO * 0x20;
    let len = bytes.len();
    while at + 8 <= len {
        let w = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        if w & HI == 0 {
            let ctrl = w.wrapping_sub(CTRL) & HI;
            let q = w ^ QUOTE;
            let has_quote = q.wrapping_sub(LO) & !q & HI;
            let s = w ^ SLASH;
            let has_slash = s.wrapping_sub(LO) & !s & HI;
            let mask = ctrl | has_quote | has_slash;
            if mask == 0 {
                at += 8;
                continue;
            }
            return at + (mask.trailing_zeros() as usize >> 3);
        }
        let stop = at + 8;
        while at < stop {
            let b = bytes[at];
            if b == b'"' || b == b'\\' || b < 0x20 {
                return at;
            }
            at += 1;
        }
    }
    while at < len {
        let b = bytes[at];
        if b == b'"' || b == b'\\' || b < 0x20 {
            break;
        }
        at += 1;
    }
    at
}

impl Items<'_, '_> {
    #[inline]
    pub(crate) fn value_scratch_len(&self) -> usize {
        self.parser.value_scratch.len()
    }

    #[inline]
    pub(crate) fn push_value(&mut self, value: Value) {
        self.parser.value_scratch.push(value);
    }

    #[inline]
    pub(crate) fn truncate_values(&mut self, base: usize) {
        self.parser.value_scratch.truncate(base);
    }

    #[inline]
    pub(crate) fn finish_value_array(&mut self, base: usize) -> Vec<Value> {
        take_tail(&mut self.parser.value_scratch, base)
    }

    /// The next element, visited; `None` at the closing bracket.
    pub(crate) fn next<V: Visit>(&mut self, visit: V) -> Result<Option<V::Out>, Error> {
        if !self.separator()? {
            return Ok(None);
        }
        self.parser.value(visit).map(Some)
    }

    /// The next element's first byte, with the parser at it; `None` at the
    /// closing bracket. The caller visits it (`visit_at`) or, holding bytes
    /// a full decode accepted that it begins with, moves past them (`skip_to`).
    pub(crate) fn next_start(&mut self) -> Result<Option<usize>, Error> {
        Ok(self.separator()?.then_some(self.parser.at))
    }

    /// The input from `start` to its end.
    pub(crate) fn rest(&self, start: usize) -> &[u8] {
        &self.parser.bytes[start..]
    }

    /// The parser's place, just past what it last read.
    pub(crate) fn at(&self) -> usize {
        self.parser.at
    }

    /// Past an element the caller knows ends at `end`.
    pub(crate) fn skip_to(&mut self, end: usize) {
        self.parser.at = end;
    }

    /// Visit the element `next_start` found at `start`, from its first byte.
    pub(crate) fn visit_at<V: Visit>(&mut self, start: usize, visit: V) -> Result<V::Out, Error> {
        self.parser.at = start;
        self.parser.value(visit)
    }

    /// Past the separator before the next element: false at the closing bracket.
    fn separator(&mut self) -> Result<bool, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingList));
        };
        if peek == b']' {
            return Ok(false);
        }
        if self.first {
            self.first = false;
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b']') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => {}
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedListCommaOrEnd));
        }
        Ok(true)
    }
}

impl Members<'_, '_> {
    #[inline]
    pub(crate) fn member_scratch_len(&self) -> usize {
        self.parser.member_scratch.len()
    }

    #[inline]
    pub(crate) fn push_member(&mut self, key: Arc<String>, value: Json) {
        self.parser.member_scratch.push((key, value));
    }

    pub(crate) fn finish_object(&mut self, base: usize) -> Object {
        Object::of(take_tail(&mut self.parser.member_scratch, base))
    }

    fn key_shared(&mut self) -> Result<Option<Arc<String>>, Error> {
        // An escaped key borrows the parser's string buffer during interning.
        let enable = self.parser.bytes.len() >= 128;
        let mut keys = std::mem::take(&mut self.parser.keys);
        let key = self.key()?.map(|key| keys.intern(key, enable));
        self.parser.keys = keys;
        Ok(key)
    }

    /// The next member's key; `None` at the closing brace.
    pub(crate) fn key(&mut self) -> Result<Option<&str>, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingObject));
        };
        if peek == b'}' {
            return Ok(None);
        }
        if self.first {
            self.first = false;
            if peek != b'"' {
                return Err(parser.peek_error(Code::KeyMustBeAString));
            }
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b'"') => {}
                Some(b'}') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => return Err(parser.peek_error(Code::KeyMustBeAString)),
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedObjectCommaOrEnd));
        }
        parser.at += 1;
        parser.string().map(Some)
    }

    /// The value of the key just read, visited.
    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        let parser = &mut *self.parser;
        match parser.whitespace() {
            Some(b':') => parser.at += 1,
            Some(_) => return Err(parser.peek_error(Code::ExpectedColon)),
            None => return Err(parser.peek_error(Code::EofWhileParsingObject)),
        }
        parser.value(visit)
    }
}
