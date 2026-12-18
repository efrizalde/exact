//! Generates the fail-closed `EXGL` v1-v3 wire codecs for Rust, Swift, and Kotlin
//! from `scene/tables/exgl.json` (LLP 1236.000 D2, P11, P15).
use serde_json::Value;
use std::fmt::Write;

struct ExglSpec {
    magic_ascii: String,
    magic_bytes: [u8; 4],
    tail_magic_le: u32,
    min_version: u16,
    max_version: u16,
    flag_rtl: u16,
    deco_underline: u8,
    deco_line_through: u8,
    header_base_bytes: usize,
    line_bytes: usize,
    run_v1_bytes: usize,
    run_v3_bytes: usize,
    glyph_v1_bytes: usize,
    glyph_v2_bytes: usize,
}

fn field_width(ty: &str) -> usize {
    match ty {
        "u8" => 1,
        "u16" => 2,
        "u32" | "f32" | "u8[4]" => 4,
        "utf8" => 0,
        other => panic!("unknown exgl field type {other}"),
    }
}

fn sum_fields_for_version(section: &Value, version: u16) -> usize {
    section["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f[2].as_u64().unwrap() as u16 <= version)
        .map(|f| field_width(f[1].as_str().unwrap()))
        .sum()
}

fn parse_spec(table: &Value) -> ExglSpec {
    let magic_ascii = table["magic_ascii"].as_str().unwrap().to_owned();
    assert_eq!(magic_ascii.len(), 4, "exgl magic must be 4 ASCII bytes");
    let raw_bytes: Vec<u8> = table["magic_bytes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    assert_eq!(raw_bytes.as_slice(), magic_ascii.as_bytes());
    let magic_bytes: [u8; 4] = raw_bytes.try_into().unwrap();
    let magic_le = u32::from_le_bytes(magic_bytes);
    assert_eq!(table["magic_le"].as_u64().unwrap() as u32, magic_le);
    let tail_magic_le = table["tail_magic_le"].as_u64().unwrap() as u32;
    let versions: Vec<u16> =
        table["versions"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u16).collect();
    let min_version = table["min_version"].as_u64().unwrap() as u16;
    let max_version = table["max_version"].as_u64().unwrap() as u16;
    assert_eq!(versions, (min_version..=max_version).collect::<Vec<_>>());
    let flag_rtl = table["flags"]["rtl"].as_u64().unwrap() as u16;
    let deco_underline = table["decorations"]["underline"].as_u64().unwrap() as u8;
    let deco_line_through = table["decorations"]["line_through"].as_u64().unwrap() as u8;

    let header_base_bytes = table["header"]["base_bytes"].as_u64().unwrap() as usize;
    let line_bytes = table["line"]["bytes"].as_u64().unwrap() as usize;
    let run_v1_bytes = table["run"]["v1_bytes"].as_u64().unwrap() as usize;
    let run_v3_bytes = table["run"]["v3_bytes"].as_u64().unwrap() as usize;
    let glyph_v1_bytes = table["glyph"]["v1_bytes"].as_u64().unwrap() as usize;
    let glyph_v2_bytes = table["glyph"]["v2_bytes"].as_u64().unwrap() as usize;

    assert_eq!(sum_fields_for_version(&table["header"], 1), header_base_bytes);
    assert_eq!(sum_fields_for_version(&table["line"], 1), line_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 1), run_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 2), run_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["run"], 3), run_v3_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 1), glyph_v1_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 2), glyph_v2_bytes);
    assert_eq!(sum_fields_for_version(&table["glyph"], 3), glyph_v2_bytes);

    ExglSpec {
        magic_ascii,
        magic_bytes,
        tail_magic_le,
        min_version,
        max_version,
        flag_rtl,
        deco_underline,
        deco_line_through,
        header_base_bytes,
        line_bytes,
        run_v1_bytes,
        run_v3_bytes,
        glyph_v1_bytes,
        glyph_v2_bytes,
    }
}

pub(super) fn generate(table: &Value) -> (String, String, String) {
    let spec = parse_spec(table);
    (generate_rust(&spec), generate_swift(&spec), generate_kotlin(&spec))
}

fn generate_rust(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
use alloc::{{string::String, vec::Vec}};

pub const EXGL_MAGIC: [u8; 4] = [{m0}, {m1}, {m2}, {m3}];
pub const GLYPH_TAIL_MAGIC: u32 = 0x{tail_magic:08X};
pub const FLAG_RTL: u16 = {flag_rtl};
pub const DECO_UNDERLINE: u8 = {deco_underline};
pub const DECO_LINE_THROUGH: u8 = {deco_line_through};
pub const MIN_VERSION: u16 = {min_ver};
pub const MAX_VERSION: u16 = {max_ver};
pub const HEADER_BASE_BYTES: usize = {header_base};
pub const LINE_BYTES: usize = {line_bytes};
pub const RUN_V1_BYTES: usize = {run_v1};
pub const RUN_V3_BYTES: usize = {run_v3};
pub const GLYPH_V1_BYTES: usize = {glyph_v1};
pub const GLYPH_V2_BYTES: usize = {glyph_v2};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExglGlyph {{
    pub gid: u16,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub source_start: u32,
    pub source_end: u32,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglRun {{
    pub face_index: u32,
    pub size_bits: u32,
    pub color_rgba: u32,
    pub decorations: u8,
    pub glyphs: Vec<ExglGlyph>,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglLine {{
    pub origin_x: f32,
    pub origin_y: f32,
    pub baseline: f32,
    pub used: f32,
    pub height: f32,
    pub runs: Vec<ExglRun>,
}}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExglDocument {{
    pub version: u16,
    pub rtl: bool,
    pub source_text: String,
    pub lines: Vec<ExglLine>,
}}

/// Encode a document into raw little-endian EXGL v3 bytes.
pub fn encode_v3(doc: &ExglDocument) -> Vec<u8> {{
    let text_bytes = doc.source_text.as_bytes();
    let total_runs: usize = doc.lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = doc
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    let mut out = Vec::with_capacity(
        HEADER_BASE_BYTES
            + 4
            + text_bytes.len()
            + doc.lines.len() * LINE_BYTES
            + total_runs * RUN_V3_BYTES
            + total_glyphs * GLYPH_V2_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&MAX_VERSION.to_le_bytes());
    let flags: u16 = if doc.rtl {{ FLAG_RTL }} else {{ 0 }};
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(doc.lines.len() as u32).to_le_bytes());
    out.extend_from_slice(&(text_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(text_bytes);
    for line in &doc.lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&run.color_rgba.to_le_bytes());
            out.push(run.decorations);
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
                out.extend_from_slice(&g.advance.to_le_bytes());
                out.extend_from_slice(&g.source_start.to_le_bytes());
                out.extend_from_slice(&g.source_end.to_le_bytes());
            }}
        }}
    }}
    out
}}

/// Encode a document into raw little-endian EXGL v2 bytes (rich glyphs, no color/decoration).
pub fn encode_v2(doc: &ExglDocument) -> Vec<u8> {{
    let text_bytes = doc.source_text.as_bytes();
    let total_runs: usize = doc.lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = doc
        .lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    let mut out = Vec::with_capacity(
        HEADER_BASE_BYTES
            + 4
            + text_bytes.len()
            + doc.lines.len() * LINE_BYTES
            + total_runs * RUN_V1_BYTES
            + total_glyphs * GLYPH_V2_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&2u16.to_le_bytes());
    let flags: u16 = if doc.rtl {{ FLAG_RTL }} else {{ 0 }};
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(doc.lines.len() as u32).to_le_bytes());
    out.extend_from_slice(&(text_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(text_bytes);
    for line in &doc.lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
                out.extend_from_slice(&g.advance.to_le_bytes());
                out.extend_from_slice(&g.source_start.to_le_bytes());
                out.extend_from_slice(&g.source_end.to_le_bytes());
            }}
        }}
    }}
    out
}}

/// Append raw little-endian EXGL v1 bytes (fast glyph-only path) into `out`.
pub fn encode_v1(lines: &[ExglLine], out: &mut Vec<u8>) {{
    let total_runs: usize = lines.iter().map(|l| l.runs.len()).sum();
    let total_glyphs: usize = lines
        .iter()
        .flat_map(|l| l.runs.iter())
        .map(|r| r.glyphs.len())
        .sum();
    out.reserve(
        HEADER_BASE_BYTES
            + lines.len() * LINE_BYTES
            + total_runs * RUN_V1_BYTES
            + total_glyphs * GLYPH_V1_BYTES,
    );
    out.extend_from_slice(&EXGL_MAGIC);
    out.extend_from_slice(&MIN_VERSION.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(lines.len() as u32).to_le_bytes());
    for line in lines {{
        out.extend_from_slice(&line.origin_x.to_le_bytes());
        out.extend_from_slice(&line.origin_y.to_le_bytes());
        out.extend_from_slice(&line.baseline.to_le_bytes());
        out.extend_from_slice(&line.used.to_le_bytes());
        out.extend_from_slice(&line.height.to_le_bytes());
        out.extend_from_slice(&(line.runs.len() as u32).to_le_bytes());
        for run in &line.runs {{
            out.extend_from_slice(&run.face_index.to_le_bytes());
            out.extend_from_slice(&run.size_bits.to_le_bytes());
            out.extend_from_slice(&(run.glyphs.len() as u32).to_le_bytes());
            for g in &run.glyphs {{
                out.extend_from_slice(&g.gid.to_le_bytes());
                out.extend_from_slice(&g.x.to_le_bytes());
                out.extend_from_slice(&g.y.to_le_bytes());
            }}
        }}
    }}
}}

/// Encode arbitrary bytes as standard RFC 4648 base64 without line breaks.
pub fn encode_base64(input: &[u8]) -> String {{
    const TABLE: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let mut chunks = input.chunks_exact(3);
    for chunk in &mut chunks {{
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 63) as usize]);
        out.push(TABLE[((n >> 12) & 63) as usize]);
        out.push(TABLE[((n >> 6) & 63) as usize]);
        out.push(TABLE[(n & 63) as usize]);
    }}
    match chunks.remainder() {{
        [a] => {{
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize]);
            out.push(TABLE[((n >> 12) & 63) as usize]);
            out.push(b'=');
            out.push(b'=');
        }}
        [a, b] => {{
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize]);
            out.push(TABLE[((n >> 12) & 63) as usize]);
            out.push(TABLE[((n >> 6) & 63) as usize]);
            out.push(b'=');
        }}
        _ => {{}}
    }}
    String::from_utf8(out).expect("ASCII base64 is valid UTF-8")
}}

fn decode_base64_bytes(input: &str) -> Result<Vec<u8>, &'static str> {{
    let bytes = input.as_bytes();
    if bytes.is_empty() || bytes.len() % 4 != 0 {{
        return Err("invalid base64 length");
    }}
    let val = |b: u8| -> Option<u8> {{
        match b {{
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }}
    }};
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let last_chunk = bytes.len() - 4;
    for (idx, chunk) in bytes.chunks_exact(4).enumerate() {{
        let at_end = idx * 4 == last_chunk;
        let a = val(chunk[0]).ok_or("invalid base64 digit")?;
        let b = val(chunk[1]).ok_or("invalid base64 digit")?;
        if chunk[2] == b'=' {{
            if !at_end || chunk[3] != b'=' || (b & 0x0F) != 0 {{
                return Err("invalid base64 padding");
            }}
            out.push((a << 2) | (b >> 4));
        }} else {{
            let c = val(chunk[2]).ok_or("invalid base64 digit")?;
            if chunk[3] == b'=' {{
                if !at_end || (c & 0x03) != 0 {{
                    return Err("invalid base64 padding");
                }}
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
            }} else {{
                let d = val(chunk[3]).ok_or("invalid base64 digit")?;
                out.push((a << 2) | (b >> 4));
                out.push((b << 4) | (c >> 2));
                out.push((c << 6) | d);
            }}
        }}
    }}
    Ok(out)
}}

/// Strictly fail-closed EXGL v1-v3 binary decoder.
pub fn decode_raw(raw: &[u8]) -> Result<ExglDocument, &'static str> {{
    if raw.len() < HEADER_BASE_BYTES {{
        return Err("truncated exgl header");
    }}
    if raw[0..4] != EXGL_MAGIC {{
        return Err("bad exgl magic");
    }}
    let mut at = 4usize;
    let read_u8 = |at: &mut usize| -> Result<u8, &'static str> {{
        let b = *raw.get(*at).ok_or("truncated u8")?;
        *at += 1;
        Ok(b)
    }};
    let read_u16 = |at: &mut usize| -> Result<u16, &'static str> {{
        let end = at.checked_add(2).ok_or("offset overflow")?;
        let slice = raw.get(*at..end).ok_or("truncated u16")?;
        *at = end;
        Ok(u16::from_le_bytes([slice[0], slice[1]]))
    }};
    let read_u32 = |at: &mut usize| -> Result<u32, &'static str> {{
        let end = at.checked_add(4).ok_or("offset overflow")?;
        let slice = raw.get(*at..end).ok_or("truncated u32")?;
        *at = end;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }};
    let read_f32 = |at: &mut usize| -> Result<f32, &'static str> {{
        let bits = read_u32(at)?;
        let value = f32::from_bits(bits);
        if !value.is_finite() {{
            return Err("non-finite exgl float");
        }}
        Ok(value)
    }};

    let version = read_u16(&mut at)?;
    if !(MIN_VERSION..=MAX_VERSION).contains(&version) {{
        return Err("unsupported exgl version");
    }}
    let flags = read_u16(&mut at)?;
    let rtl = (flags & FLAG_RTL) != 0;
    let line_count = usize::try_from(read_u32(&mut at)?).map_err(|_| "line_count overflow")?;
    let has_rich = version >= 2;
    let has_v3 = version >= 3;
    let source_text = if has_rich {{
        let text_len = usize::try_from(read_u32(&mut at)?).map_err(|_| "text_len overflow")?;
        let end = at.checked_add(text_len).ok_or("text_len overflow")?;
        let bytes = raw.get(at..end).ok_or("truncated source_text")?;
        at = end;
        let text = core::str::from_utf8(bytes).map_err(|_| "invalid utf-8 source_text")?;
        String::from(text)
    }} else {{
        String::new()
    }};
    let text_len_u32 = u32::try_from(source_text.len()).map_err(|_| "text_len overflow")?;

    let min_lines_bytes = line_count.checked_mul(LINE_BYTES).ok_or("line_count overflow")?;
    if raw.len().saturating_sub(at) < min_lines_bytes {{
        return Err("truncated exgl lines");
    }}
    let mut lines = Vec::with_capacity(line_count);
    let run_header_bytes = if has_v3 {{ RUN_V3_BYTES }} else {{ RUN_V1_BYTES }};
    let glyph_bytes = if has_rich {{ GLYPH_V2_BYTES }} else {{ GLYPH_V1_BYTES }};
    for _ in 0..line_count {{
        let origin_x = read_f32(&mut at)?;
        let origin_y = read_f32(&mut at)?;
        let baseline = read_f32(&mut at)?;
        let used = read_f32(&mut at)?;
        let height = read_f32(&mut at)?;
        let run_count = usize::try_from(read_u32(&mut at)?).map_err(|_| "run_count overflow")?;
        let min_runs_bytes = run_count
            .checked_mul(run_header_bytes)
            .ok_or("run_count overflow")?;
        if raw.len().saturating_sub(at) < min_runs_bytes {{
            return Err("truncated exgl runs");
        }}
        let mut runs = Vec::with_capacity(run_count);
        for _ in 0..run_count {{
            let face_index = read_u32(&mut at)?;
            let size_bits = read_u32(&mut at)?;
            let size_val = f32::from_bits(size_bits);
            if !size_val.is_finite() {{
                return Err("non-finite exgl font size");
            }}
            let (color_rgba, decorations) = if has_v3 {{
                (read_u32(&mut at)?, read_u8(&mut at)?)
            }} else {{
                (0, 0)
            }};
            let glyph_count =
                usize::try_from(read_u32(&mut at)?).map_err(|_| "glyph_count overflow")?;
            let needed = glyph_count
                .checked_mul(glyph_bytes)
                .ok_or("glyph_count overflow")?;
            if raw.len().saturating_sub(at) < needed {{
                return Err("truncated exgl glyphs");
            }}
            let mut glyphs = Vec::with_capacity(glyph_count);
            for _ in 0..glyph_count {{
                let gid = read_u16(&mut at)?;
                let x = read_f32(&mut at)?;
                let y = read_f32(&mut at)?;
                let (advance, source_start, source_end) = if has_rich {{
                    let adv = read_f32(&mut at)?;
                    let s0 = read_u32(&mut at)?;
                    let s1 = read_u32(&mut at)?;
                    if s0 > s1 || s1 > text_len_u32 {{
                        return Err("invalid exgl glyph source range");
                    }}
                    (adv, s0, s1)
                }} else {{
                    (0.0, 0, 0)
                }};
                glyphs.push(ExglGlyph {{
                    gid,
                    x,
                    y,
                    advance,
                    source_start,
                    source_end,
                }});
            }}
            runs.push(ExglRun {{
                face_index,
                size_bits,
                color_rgba,
                decorations,
                glyphs,
            }});
        }}
        lines.push(ExglLine {{
            origin_x,
            origin_y,
            baseline,
            used,
            height,
            runs,
        }});
    }}
    if at != raw.len() {{
        return Err("trailing exgl bytes");
    }}
    Ok(ExglDocument {{
        version,
        rtl,
        source_text,
        lines,
    }})
}}

/// Strictly fail-closed Base64 + EXGL v1-v3 decoder.
pub fn decode_base64(wire: &str) -> Result<ExglDocument, &'static str> {{
    let raw = decode_base64_bytes(wire)?;
    decode_raw(&raw)
}}
"#,
        tail_magic = spec.tail_magic_le,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}

fn generate_swift(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let tail_hi = (spec.tail_magic_le >> 16) & 0xFFFF;
    let tail_lo = spec.tail_magic_le & 0xFFFF;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
import CoreGraphics
import Foundation

enum ExglWire {{
  static let magicASCII = "{magic_ascii}"
  static let tailMagic: UInt32 = 0x{tail_hi:04X}_{tail_lo:04X}
  static let flagRTL: UInt16 = {flag_rtl}
  static let decoUnderline: UInt8 = {deco_underline}
  static let decoLineThrough: UInt8 = {deco_line_through}
  static let minVersion: UInt16 = {min_ver}
  static let maxVersion: UInt16 = {max_ver}

  struct GlyphRun {{
    let faceIndex: UInt32
    let sizeBits: UInt32
    let colorRgba: UInt32
    let decorations: UInt8
    let glyphs: [CGGlyph]
    let positions: [CGPoint]
    let advances: [CGFloat]
    let sourceStarts: [Int]
    let sourceEnds: [Int]
  }}

  struct DecodedLine {{
    let originX: CGFloat
    let originY: CGFloat
    let baseline: CGFloat
    let used: CGFloat
    let height: CGFloat
    let runs: [GlyphRun]
  }}

  struct DecodedDocument {{
    let version: UInt16
    let lines: [DecodedLine]
    let sourceText: String
    let isRTL: Bool
  }}

  static func decodeRaw(
    _ buf: UnsafeRawBufferPointer,
    start: Int,
    length: Int
  ) -> DecodedDocument? {{
    guard start >= 0, length >= {header_base} else {{ return nil }}
    let (endLimit, overflow) = start.addingReportingOverflow(length)
    guard !overflow, endLimit <= buf.count else {{ return nil }}
    guard
      buf[start] == {m0},
      buf[start + 1] == {m1},
      buf[start + 2] == {m2},
      buf[start + 3] == {m3}
    else {{
      return nil
    }}
    var at = start + 4

    func readU8() -> UInt8? {{
      guard at < endLimit else {{ return nil }}
      let v = buf[at]
      at += 1
      return v
    }}

    func readU16() -> UInt16? {{
      guard endLimit - at >= 2 else {{ return nil }}
      let v = UInt16(littleEndian: buf.loadUnaligned(fromByteOffset: at, as: UInt16.self))
      at += 2
      return v
    }}

    func readU32() -> UInt32? {{
      guard endLimit - at >= 4 else {{ return nil }}
      let v = UInt32(littleEndian: buf.loadUnaligned(fromByteOffset: at, as: UInt32.self))
      at += 4
      return v
    }}

    func readFiniteF32() -> CGFloat? {{
      guard let bits = readU32() else {{ return nil }}
      let value = Float(bitPattern: bits)
      guard value.isFinite else {{ return nil }}
      return CGFloat(value)
    }}

    guard
      let version = readU16(),
      version >= minVersion && version <= maxVersion,
      let flags = readU16(),
      let lineCountU32 = readU32()
    else {{
      return nil
    }}
    let isRTL = (flags & flagRTL) != 0
    let hasRichGlyphs = version >= 2
    let hasV3 = version >= 3
    var sourceText = ""
    var textByteLen = 0
    if hasRichGlyphs {{
      guard let textLenU32 = readU32() else {{ return nil }}
      let n = Int(textLenU32)
      guard n >= 0, endLimit - at >= n else {{ return nil }}
      if n > 0 {{
        let data = Data(
          bytesNoCopy: UnsafeMutableRawPointer(mutating: buf.baseAddress!.advanced(by: at)),
          count: n, deallocator: .none)
        guard let decoded = String(data: data, encoding: .utf8) else {{ return nil }}
        sourceText = decoded
      }}
      textByteLen = n
      at += n
    }}

    let lineCount = Int(lineCountU32)
    let (minLineBytes, lineMulOverflow) = lineCount.multipliedReportingOverflow(by: {line_bytes})
    guard !lineMulOverflow, endLimit - at >= minLineBytes else {{ return nil }}

    let runHeaderBytes = hasV3 ? {run_v3} : {run_v1}
    let glyphBytes = hasRichGlyphs ? {glyph_v2} : {glyph_v1}
    var lines: [DecodedLine] = []
    lines.reserveCapacity(lineCount)
    for _ in 0..<lineCount {{
      guard
        let originX = readFiniteF32(),
        let originY = readFiniteF32(),
        let baseline = readFiniteF32(),
        let used = readFiniteF32(),
        let height = readFiniteF32(),
        let runCountU32 = readU32()
      else {{
        return nil
      }}
      let runCount = Int(runCountU32)
      let (minRunBytes, runMulOverflow) = runCount.multipliedReportingOverflow(by: runHeaderBytes)
      guard !runMulOverflow, endLimit - at >= minRunBytes else {{ return nil }}

      var runs: [GlyphRun] = []
      runs.reserveCapacity(runCount)
      for _ in 0..<runCount {{
        guard
          let faceIndex = readU32(),
          let sizeBits = readU32(),
          Float(bitPattern: sizeBits).isFinite
        else {{
          return nil
        }}
        let colorRgba: UInt32
        let decorations: UInt8
        if hasV3 {{
          guard let c = readU32(), let d = readU8() else {{ return nil }}
          colorRgba = c
          decorations = d
        }} else {{
          colorRgba = 0
          decorations = 0
        }}
        guard let glyphCountU32 = readU32() else {{ return nil }}
        let count = Int(glyphCountU32)
        let (neededGlyphBytes, glyphMulOverflow) = count.multipliedReportingOverflow(by: glyphBytes)
        guard !glyphMulOverflow, endLimit - at >= neededGlyphBytes else {{ return nil }}

        var glyphs: [CGGlyph] = []
        var positions: [CGPoint] = []
        var advances: [CGFloat] = []
        var sourceStarts: [Int] = []
        var sourceEnds: [Int] = []
        glyphs.reserveCapacity(count)
        positions.reserveCapacity(count)
        if hasRichGlyphs {{
          advances.reserveCapacity(count)
          sourceStarts.reserveCapacity(count)
          sourceEnds.reserveCapacity(count)
        }}
        for _ in 0..<count {{
          guard let gid = readU16(), let x = readFiniteF32(), let y = readFiniteF32() else {{
            return nil
          }}
          glyphs.append(CGGlyph(gid))
          positions.append(CGPoint(x: x, y: y))
          if hasRichGlyphs {{
            guard
              let adv = readFiniteF32(),
              let s0U32 = readU32(),
              let s1U32 = readU32()
            else {{
              return nil
            }}
            let s0 = Int(s0U32)
            let s1 = Int(s1U32)
            guard s0 >= 0, s0 <= s1, s1 <= textByteLen else {{ return nil }}
            advances.append(adv)
            sourceStarts.append(s0)
            sourceEnds.append(s1)
          }}
        }}
        runs.append(
          GlyphRun(
            faceIndex: faceIndex,
            sizeBits: sizeBits,
            colorRgba: colorRgba,
            decorations: decorations,
            glyphs: glyphs,
            positions: positions,
            advances: advances,
            sourceStarts: sourceStarts,
            sourceEnds: sourceEnds
          ))
      }}
      lines.append(
        DecodedLine(
          originX: originX,
          originY: originY,
          baseline: baseline,
          used: used,
          height: height,
          runs: runs
        ))
    }}
    guard at == endLimit else {{ return nil }}
    return DecodedDocument(version: version, lines: lines, sourceText: sourceText, isRTL: isRTL)
  }}

  static func decodeWire(_ wire: String) -> DecodedDocument? {{
    guard !wire.isEmpty, let data = Data(base64Encoded: wire) else {{ return nil }}
    return data.withUnsafeBytes {{ decodeRaw($0, start: 0, length: $0.count) }}
  }}
}}"#,
        magic_ascii = spec.magic_ascii,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}

fn generate_kotlin(spec: &ExglSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/exgl.json (LLP 1236.000 D2). Do not edit directly.
package exact.android

import android.util.Base64
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

object ExglWire {{
    const val MAGIC_ASCII: String = "{magic_ascii}"
    const val TAIL_MAGIC: Int = 0x{tail_magic:08X}
    const val FLAG_RTL: Int = {flag_rtl}
    const val DECO_UNDERLINE: Int = {deco_underline}
    const val DECO_LINE_THROUGH: Int = {deco_line_through}
    const val MIN_VERSION: Int = {min_ver}
    const val MAX_VERSION: Int = {max_ver}

    class GlyphRun(
        val faceIndex: Int,
        val sizeBits: Int,
        val colorRgba: Int,
        val decorations: Int,
        val glyphIds: IntArray,
        val positions: FloatArray,
        val advances: FloatArray,
        val sourceStarts: IntArray,
        val sourceEnds: IntArray,
    )

    class DecodedLine(
        val originX: Float,
        val originY: Float,
        val baseline: Float,
        val used: Float,
        val height: Float,
        val runs: List<GlyphRun>,
    )

    class DecodedDocument(
        val version: Int,
        val lines: List<DecodedLine>,
        val sourceText: String,
        val isRtl: Boolean,
    )

    fun decodeWire(b64: String): DecodedDocument? {{
        if (b64.isEmpty()) return null
        val raw = try {{
            Base64.decode(b64, Base64.DEFAULT)
        }} catch (_: Throwable) {{
            return null
        }}
        return decodeRaw(raw)
    }}

    fun decodeRaw(raw: ByteArray): DecodedDocument? {{
        if (raw.size < {header_base}) return null
        if (raw[0] != {m0}.toByte() || raw[1] != {m1}.toByte() ||
            raw[2] != {m2}.toByte() || raw[3] != {m3}.toByte()
        ) {{
            return null
        }}
        val buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN)
        buf.position(4)
        val version = buf.short.toInt() and 0xFFFF
        if (version !in MIN_VERSION..MAX_VERSION) return null
        val flags = buf.short.toInt() and 0xFFFF
        val isRtl = (flags and FLAG_RTL) != 0
        val lineCount = buf.int
        if (lineCount < 0) return null
        val hasRichGlyphs = version >= 2
        val hasV3 = version >= 3
        var sourceText = ""
        var textByteLen = 0
        if (hasRichGlyphs) {{
            if (buf.remaining() < 4) return null
            val textLen = buf.int
            if (textLen < 0 || textLen > buf.remaining()) return null
            if (textLen > 0) {{
                val slice = buf.slice()
                slice.limit(textLen)
                sourceText = try {{
                    Charsets.UTF_8
                        .newDecoder()
                        .onMalformedInput(CodingErrorAction.REPORT)
                        .onUnmappableCharacter(CodingErrorAction.REPORT)
                        .decode(slice)
                        .toString()
                }} catch (_: CharacterCodingException) {{
                    return null
                }}
                buf.position(buf.position() + textLen)
            }}
            textByteLen = textLen
        }}
        val minLineBytes = lineCount.toLong() * {line_bytes}L
        if (minLineBytes > buf.remaining().toLong()) return null

        val runHeaderBytes = if (hasV3) {run_v3} else {run_v1}
        val glyphBytes = if (hasRichGlyphs) {glyph_v2} else {glyph_v1}
        val lines = ArrayList<DecodedLine>(lineCount)
        for (li in 0 until lineCount) {{
            if (buf.remaining() < {line_bytes}) return null
            val originX = buf.float
            val originY = buf.float
            val baseline = buf.float
            val used = buf.float
            val height = buf.float
            if (!originX.isFinite() || !originY.isFinite() || !baseline.isFinite() ||
                !used.isFinite() || !height.isFinite()
            ) {{
                return null
            }}
            val runCount = buf.int
            if (runCount < 0) return null
            val minRunBytes = runCount.toLong() * runHeaderBytes.toLong()
            if (minRunBytes > buf.remaining().toLong()) return null
            val runs = ArrayList<GlyphRun>(runCount)
            for (ri in 0 until runCount) {{
                if (buf.remaining() < runHeaderBytes) return null
                val faceIndex = buf.int
                val sizeBits = buf.int
                if (!Float.fromBits(sizeBits).isFinite()) return null
                val colorRgba = if (hasV3) buf.int else 0
                val decorations = if (hasV3) (buf.get().toInt() and 0xFF) else 0
                val glyphCount = buf.int
                if (glyphCount < 0) return null
                val neededGlyphBytes = glyphCount.toLong() * glyphBytes.toLong()
                if (neededGlyphBytes > buf.remaining().toLong()) return null
                val gIds = IntArray(glyphCount)
                val pos = FloatArray(glyphCount * 2)
                val adv = if (hasRichGlyphs) FloatArray(glyphCount) else FloatArray(0)
                val s0 = if (hasRichGlyphs) IntArray(glyphCount) else IntArray(0)
                val s1 = if (hasRichGlyphs) IntArray(glyphCount) else IntArray(0)
                for (gi in 0 until glyphCount) {{
                    gIds[gi] = buf.short.toInt() and 0xFFFF
                    val gx = buf.float
                    val gy = buf.float
                    if (!gx.isFinite() || !gy.isFinite()) return null
                    pos[gi * 2] = gx
                    pos[gi * 2 + 1] = gy
                    if (hasRichGlyphs) {{
                        val ga = buf.float
                        if (!ga.isFinite()) return null
                        val startByte = buf.int
                        val endByte = buf.int
                        if (startByte < 0 || startByte > endByte || endByte > textByteLen) {{
                            return null
                        }}
                        adv[gi] = ga
                        s0[gi] = startByte
                        s1[gi] = endByte
                    }}
                }}
                runs.add(GlyphRun(faceIndex, sizeBits, colorRgba, decorations, gIds, pos, adv, s0, s1))
            }}
            lines.add(DecodedLine(originX, originY, baseline, used, height, runs))
        }}
        if (buf.remaining() != 0) return null
        return DecodedDocument(version, lines, sourceText, isRtl)
    }}
}}"#,
        magic_ascii = spec.magic_ascii,
        tail_magic = spec.tail_magic_le,
        flag_rtl = spec.flag_rtl,
        deco_underline = spec.deco_underline,
        deco_line_through = spec.deco_line_through,
        min_ver = spec.min_version,
        max_ver = spec.max_version,
        header_base = spec.header_base_bytes,
        line_bytes = spec.line_bytes,
        run_v1 = spec.run_v1_bytes,
        run_v3 = spec.run_v3_bytes,
        glyph_v1 = spec.glyph_v1_bytes,
        glyph_v2 = spec.glyph_v2_bytes,
    )
    .unwrap();
    out
}
