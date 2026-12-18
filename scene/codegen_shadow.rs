//! Generates fail-closed `EXSH` multi-layer `box-shadow` wire codecs for Rust, Swift, and Kotlin
//! from `scene/tables/shadows.json` (`LLP 1258.003` D2, `P11`, `P15`).
use serde_json::Value;
use std::fmt::Write;

struct ShadowSpec {
    magic_bytes: [u8; 4],
    version: u8,
    max_layers: u8,
    flag_inset: u8,
    header_bytes: usize,
    layer_bytes: usize,
}

fn field_width(ty: &str) -> usize {
    match ty {
        "u8" => 1,
        "u32" | "f32" | "u8[4]" => 4,
        other => panic!("unknown shadow field type {other}"),
    }
}

fn sum_fields(section: &Value) -> usize {
    section["fields"].as_array().unwrap().iter().map(|f| field_width(f[1].as_str().unwrap())).sum()
}

fn parse_spec(table: &Value) -> ShadowSpec {
    let magic_ascii = table["magic_ascii"].as_str().unwrap();
    assert_eq!(magic_ascii.len(), 4, "shadow magic must be 4 ASCII bytes");
    let raw_bytes: Vec<u8> = table["magic_bytes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    assert_eq!(raw_bytes.as_slice(), magic_ascii.as_bytes());
    let magic_bytes: [u8; 4] = raw_bytes.try_into().unwrap();
    let version = table["version"].as_u64().unwrap() as u8;
    let max_layers = table["max_layers"].as_u64().unwrap() as u8;
    let flag_inset = table["flags"]["inset"].as_u64().unwrap() as u8;
    let header_bytes = table["header"]["bytes"].as_u64().unwrap() as usize;
    let layer_bytes = table["layer"]["bytes"].as_u64().unwrap() as usize;
    assert_eq!(sum_fields(&table["header"]), header_bytes);
    assert_eq!(sum_fields(&table["layer"]), layer_bytes);
    ShadowSpec { magic_bytes, version, max_layers, flag_inset, header_bytes, layer_bytes }
}

pub(super) fn generate(table: &Value) -> (String, String, String) {
    let spec = parse_spec(table);
    (generate_rust(&spec), generate_swift(&spec), generate_kotlin(&spec))
}

fn generate_rust(spec: &ShadowSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/shadows.json (LLP 1258.003 D2). Do not edit directly.
use alloc::{{string::String, vec::Vec}};

pub const SHADOW_MAGIC: [u8; 4] = [{m0}, {m1}, {m2}, {m3}];
pub const SHADOW_VERSION: u8 = {ver};
pub const SHADOW_MAX_LAYERS: usize = {max_layers};
pub const SHADOW_FLAG_INSET: u8 = {flag_inset};
pub const SHADOW_HEADER_BYTES: usize = {header_bytes};
pub const SHADOW_LAYER_BYTES: usize = {layer_bytes};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShadowLayer {{
    pub inset: bool,
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub light_rgba: u32,
    pub dark_rgba: u32,
}}

fn encode_base64(bytes: &[u8]) -> String {{
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {{
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {{
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }} else {{
            out.push('=');
        }}
        if chunk.len() > 2 {{
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }} else {{
            out.push('=');
        }}
    }}
    out
}}

fn decode_base64(input: &str) -> Result<Vec<u8>, &'static str> {{
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {{
        return Err("invalid base64 shadow wire length");
    }}
    let val = |b: u8| -> Option<u32> {{
        match b {{
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }}
    }};
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for (idx, chunk) in bytes.chunks_exact(4).enumerate() {{
        let last = idx + 1 == bytes.len() / 4;
        let a = val(chunk[0]).ok_or("invalid base64 char")?;
        let b = val(chunk[1]).ok_or("invalid base64 char")?;
        let c = if chunk[2] == b'=' {{
            if !last || chunk[3] != b'=' {{
                return Err("misplaced base64 padding");
            }}
            None
        }} else {{
            Some(val(chunk[2]).ok_or("invalid base64 char")?)
        }};
        let d = if chunk[3] == b'=' {{
            if !last {{
                return Err("misplaced base64 padding");
            }}
            None
        }} else {{
            Some(val(chunk[3]).ok_or("invalid base64 char")?)
        }};
        let n = (a << 18) | (b << 12) | (c.unwrap_or(0) << 6) | d.unwrap_or(0);
        out.push(((n >> 16) & 0xff) as u8);
        if c.is_some() {{
            out.push(((n >> 8) & 0xff) as u8);
        }}
        if d.is_some() {{
            out.push((n & 0xff) as u8);
        }}
    }}
    Ok(out)
}}

pub fn encode_bytes(layers: &[ShadowLayer]) -> Result<Vec<u8>, &'static str> {{
    if layers.is_empty() || layers.len() > SHADOW_MAX_LAYERS {{
        return Err("shadow layer count must be in 1..=8");
    }}
    let mut out = Vec::with_capacity(SHADOW_HEADER_BYTES + layers.len() * SHADOW_LAYER_BYTES);
    out.extend_from_slice(&SHADOW_MAGIC);
    out.push(SHADOW_VERSION);
    out.push(layers.len() as u8);
    for layer in layers {{
        let flags = if layer.inset {{ SHADOW_FLAG_INSET }} else {{ 0 }};
        let x = if layer.offset_x.is_finite() {{ layer.offset_x }} else {{ 0.0 }};
        let y = if layer.offset_y.is_finite() {{ layer.offset_y }} else {{ 0.0 }};
        let blur = if layer.blur.is_finite() {{ layer.blur.max(0.0) }} else {{ 0.0 }};
        let spread = if layer.spread.is_finite() {{ layer.spread }} else {{ 0.0 }};
        out.push(flags);
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
        out.extend_from_slice(&blur.to_le_bytes());
        out.extend_from_slice(&spread.to_le_bytes());
        out.extend_from_slice(&layer.light_rgba.to_le_bytes());
        out.extend_from_slice(&layer.dark_rgba.to_le_bytes());
    }}
    Ok(out)
}}

pub fn encode_base64_wire(layers: &[ShadowLayer]) -> Result<String, &'static str> {{
    Ok(encode_base64(&encode_bytes(layers)?))
}}

pub fn decode_bytes(bytes: &[u8]) -> Result<Vec<ShadowLayer>, &'static str> {{
    if bytes.len() < SHADOW_HEADER_BYTES {{
        return Err("truncated shadow header");
    }}
    if bytes[0..4] != SHADOW_MAGIC {{
        return Err("invalid shadow magic");
    }}
    if bytes[4] != SHADOW_VERSION {{
        return Err("unsupported shadow version");
    }}
    let count = bytes[5] as usize;
    if count == 0 || count > SHADOW_MAX_LAYERS {{
        return Err("invalid shadow layer count");
    }}
    let expected = SHADOW_HEADER_BYTES + count * SHADOW_LAYER_BYTES;
    if bytes.len() != expected {{
        return Err("shadow wire length mismatch");
    }}
    let mut out = Vec::with_capacity(count);
    let mut off = SHADOW_HEADER_BYTES;
    for _ in 0..count {{
        let flags = bytes[off];
        if flags & !SHADOW_FLAG_INSET != 0 {{
            return Err("unknown shadow layer flags");
        }}
        let offset_x = f32::from_le_bytes(bytes[off + 1..off + 5].try_into().unwrap());
        let offset_y = f32::from_le_bytes(bytes[off + 5..off + 9].try_into().unwrap());
        let blur = f32::from_le_bytes(bytes[off + 9..off + 13].try_into().unwrap());
        let spread = f32::from_le_bytes(bytes[off + 13..off + 17].try_into().unwrap());
        let light_rgba = u32::from_le_bytes(bytes[off + 17..off + 21].try_into().unwrap());
        let dark_rgba = u32::from_le_bytes(bytes[off + 21..off + 25].try_into().unwrap());
        if !offset_x.is_finite() || !offset_y.is_finite() || !blur.is_finite() || !spread.is_finite() || blur < 0.0 {{
            return Err("non-finite or negative shadow geometry");
        }}
        out.push(ShadowLayer {{
            inset: (flags & SHADOW_FLAG_INSET) != 0,
            offset_x,
            offset_y,
            blur,
            spread,
            light_rgba,
            dark_rgba,
        }});
        off += SHADOW_LAYER_BYTES;
    }}
    Ok(out)
}}

pub fn decode_base64_wire(wire: &str) -> Result<Vec<ShadowLayer>, &'static str> {{
    decode_bytes(&decode_base64(wire)?)
}}"#,
        ver = spec.version,
        max_layers = spec.max_layers,
        flag_inset = spec.flag_inset,
        header_bytes = spec.header_bytes,
        layer_bytes = spec.layer_bytes,
    )
    .unwrap();
    out
}

fn generate_swift(spec: &ShadowSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/shadows.json (LLP 1258.003 D2). Do not edit directly.
import Foundation

struct ShadowLayer: Equatable {{
  let inset: Bool
  let offsetX: Float
  let offsetY: Float
  let blur: Float
  let spread: Float
  let lightRgba: UInt32
  let darkRgba: UInt32
}}

enum ShadowWire {{
  static let magic: [UInt8] = [{m0}, {m1}, {m2}, {m3}]
  static let version: UInt8 = {ver}
  static let maxLayers: Int = {max_layers}
  static let flagInset: UInt8 = {flag_inset}
  static let headerBytes: Int = {header_bytes}
  static let layerBytes: Int = {layer_bytes}

  static func decode(_ wire: String) -> [ShadowLayer]? {{
    guard let data = Data(base64Encoded: wire) else {{ return nil }}
    return data.withUnsafeBytes(decodeBuffer)
  }}

  static func decodeBytes(_ bytes: [UInt8]) -> [ShadowLayer]? {{
    bytes.withUnsafeBytes(decodeBuffer)
  }}

  private static func decodeBuffer(_ bytes: UnsafeRawBufferPointer) -> [ShadowLayer]? {{
    guard bytes.count >= headerBytes else {{ return nil }}
    guard bytes[0] == magic[0], bytes[1] == magic[1], bytes[2] == magic[2], bytes[3] == magic[3] else {{ return nil }}
    guard bytes[4] == version else {{ return nil }}
    let count = Int(bytes[5])
    guard count >= 1 && count <= maxLayers else {{ return nil }}
    guard bytes.count == headerBytes + count * layerBytes else {{ return nil }}

    func readU32(_ off: Int) -> UInt32 {{
      UInt32(littleEndian: bytes.loadUnaligned(fromByteOffset: off, as: UInt32.self))
    }}

    var out: [ShadowLayer] = []
    out.reserveCapacity(count)
    var off = headerBytes
    for _ in 0..<count {{
      let flags = bytes[off]
      if (flags & ~flagInset) != 0 {{ return nil }}
      let offsetX = Float(bitPattern: readU32(off + 1))
      let offsetY = Float(bitPattern: readU32(off + 5))
      let blur = Float(bitPattern: readU32(off + 9))
      let spread = Float(bitPattern: readU32(off + 13))
      let lightRgba = readU32(off + 17)
      let darkRgba = readU32(off + 21)
      if !offsetX.isFinite || !offsetY.isFinite || !blur.isFinite || !spread.isFinite || blur < 0 {{
        return nil
      }}
      out.append(ShadowLayer(
        inset: (flags & flagInset) != 0,
        offsetX: offsetX,
        offsetY: offsetY,
        blur: blur,
        spread: spread,
        lightRgba: lightRgba,
        darkRgba: darkRgba
      ))
      off += layerBytes
    }}
    return out
  }}
}}"#,
        ver = spec.version,
        max_layers = spec.max_layers,
        flag_inset = spec.flag_inset,
        header_bytes = spec.header_bytes,
        layer_bytes = spec.layer_bytes,
    )
    .unwrap();
    out
}

fn generate_kotlin(spec: &ShadowSpec) -> String {
    let [m0, m1, m2, m3] = spec.magic_bytes;
    let mut out = String::new();
    writeln!(
        out,
        r#"// Generated from scene/tables/shadows.json (LLP 1258.003 D2). Do not edit directly.
package org.exact.scene

import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Base64

data class ShadowLayer(
    val inset: Boolean,
    val offsetX: Float,
    val offsetY: Float,
    val blur: Float,
    val spread: Float,
    val lightRgba: Int,
    val darkRgba: Int,
)

object ShadowWire {{
    private val MAGIC = byteArrayOf({m0}.toByte(), {m1}.toByte(), {m2}.toByte(), {m3}.toByte())
    private const val VERSION: Int = {ver}
    private const val MAX_LAYERS: Int = {max_layers}
    private const val FLAG_INSET: Int = {flag_inset}
    private const val HEADER_BYTES: Int = {header_bytes}
    private const val LAYER_BYTES: Int = {layer_bytes}

    fun decode(wire: String): List<ShadowLayer>? {{
        val bytes = try {{
            Base64.getDecoder().decode(wire)
        }} catch (_: IllegalArgumentException) {{
            return null
        }}
        return decodeBytes(bytes)
    }}

    fun decodeBytes(bytes: ByteArray): List<ShadowLayer>? {{
        if (bytes.size < HEADER_BYTES) return null
        if (bytes[0] != MAGIC[0] || bytes[1] != MAGIC[1] || bytes[2] != MAGIC[2] || bytes[3] != MAGIC[3]) return null
        if ((bytes[4].toInt() and 0xff) != VERSION) return null
        val count = bytes[5].toInt() and 0xff
        if (count !in 1..MAX_LAYERS) return null
        if (bytes.size != HEADER_BYTES + count * LAYER_BYTES) return null
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val out = ArrayList<ShadowLayer>(count)
        var off = HEADER_BYTES
        repeat(count) {{
            val flags = bytes[off].toInt() and 0xff
            if ((flags and FLAG_INSET.inv()) != 0) return null
            val offsetX = buf.getFloat(off + 1)
            val offsetY = buf.getFloat(off + 5)
            val blur = buf.getFloat(off + 9)
            val spread = buf.getFloat(off + 13)
            val lightRgba = buf.getInt(off + 17)
            val darkRgba = buf.getInt(off + 21)
            if (!offsetX.isFinite() || !offsetY.isFinite() || !blur.isFinite() || !spread.isFinite() || blur < 0f) {{
                return null
            }}
            out.add(ShadowLayer(
                inset = (flags and FLAG_INSET) != 0,
                offsetX = offsetX,
                offsetY = offsetY,
                blur = blur,
                spread = spread,
                lightRgba = lightRgba,
                darkRgba = darkRgba,
            ))
            off += LAYER_BYTES
        }}
        return out
    }}
}}"#,
        ver = spec.version,
        max_layers = spec.max_layers,
        flag_inset = spec.flag_inset,
        header_bytes = spec.header_bytes,
        layer_bytes = spec.layer_bytes,
    )
    .unwrap();
    out
}
