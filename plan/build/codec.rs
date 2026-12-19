//! Generates Format-7 `table_id`, `Plan::populated_tables_mask`, `Plan::encode`,
//! `Plan::structure`, fail-closed `Plan::decode_admitted::<ADMITTED>`, and
//! `Plan::validate*` from `tables/format.json` (`LLP 1248` D4).

use super::{icon_path, parse_codec, pascal, row_width, Codec, Schema, LENT_TABLES};
use std::fmt::Write as _;

pub(super) fn write_table_ids(w: &mut String, schema: &Schema, table_digests: &[u64]) {
    assert!(
        schema.tables.len() <= 128,
        "format: at most 128 tables fit in the Format-7 7-bit table_id and u128 admitted mask"
    );
    let mut base_mask: u128 = 0;
    let mut comp_mask: u128 = 0;
    let mut frames_mask: u128 = 0;
    let mut failure_mask: u128 = 0;
    let mut paginated_mask: u128 = 0;
    let mut core_mask: u128 = 0;
    let mut opt_mask: u128 = 0;
    let _ = writeln!(
        w,
        "/// Maximum rows a single Format-7 table directory entry can encode (24-bit count, `LLP 1248` D4)."
    );
    let _ = writeln!(w, "pub const MAX_TABLE_ROWS: u32 = 0x00ff_ffff;");
    let _ = writeln!(
        w,
        "/// `header_mask` bit 6 signaling the optional Format-7 `EXT_FEATURES` block (`0 B` when unset)."
    );
    let _ = writeln!(w, "pub const HEADER_EXT_FEATURES: u8 = 0x40;");
    let _ = writeln!(
        w,
        "/// `header_mask` bit 7 signaling an explicit non-zero `compiler_identity: u64` (`0 B` when 0)."
    );
    let _ = writeln!(w, "pub const HEADER_COMPILER_IDENTITY: u8 = 0x80;");
    let _ = writeln!(
        w,
        "/// Canonical table IDs (`0..table_id::COUNT`, strictly `< 128`), link masks, and per-table ABI digests generated from `format.json` (`P15`, `LLP 1248` D4)."
    );
    let _ = writeln!(w, "pub mod table_id {{");
    let _ = writeln!(
        w,
        "    /// Total number of declared plan tables.\n    pub const COUNT: usize = {};",
        schema.tables.len()
    );
    for (i, t) in schema.tables.iter().enumerate() {
        let upper = t.name.to_ascii_uppercase();
        let _ = writeln!(
            w,
            "    /// Table ID for `{}`.\n    pub const {upper}: u8 = {i};",
            t.name
        );
        let bit = 1u128 << i;
        if t.component_frames_extension {
            frames_mask |= bit;
        } else if t.component_extension {
            comp_mask |= bit;
        } else if t.failure_extension {
            failure_mask |= bit;
        } else if t.paginated_extension {
            paginated_mask |= bit;
        } else {
            base_mask |= bit;
        }
        if t.format_extension {
            opt_mask |= bit;
        } else {
            core_mask |= bit;
        }
    }
    let all_mask = base_mask | comp_mask | frames_mask | paginated_mask | failure_mask;
    let _ = writeln!(w, "    /// Mask admitting mutation failure handlers.\n    pub const FAILURE_MASK: u128 = {failure_mask:#034x};");
    let _ = writeln!(
        w,
        "    /// Mask admitting core tables and `list_maxima`.\n    pub const BASE_MASK: u128 = {base_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting paginated resource tables (LLP 1262).\n    pub const PAGINATED_MASK: u128 = {paginated_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting Slice-A component and typed-route optional tables.\n    pub const COMPONENT_MASK: u128 = {comp_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting Slice-B closed-interface component-frames optional tables (`LLP 1243.002`).\n    pub const FRAMES_MASK: u128 = {frames_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting every core-ABI table.\n    pub const CORE_MASK: u128 = {core_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting every optional-ABI table negotiated via `EXT_FEATURES`.\n    pub const OPTIONAL_MASK: u128 = {opt_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Mask admitting every declared plan table.\n    pub const ALL_MASK: u128 = {all_mask:#034x};"
    );
    let _ = writeln!(
        w,
        "    /// Static name of a declared table id, or `\"unknown\"`."
    );
    let _ = writeln!(w, "    pub const fn name(id: u8) -> &'static str {{");
    let _ = writeln!(w, "        match id {{");
    for (i, t) in schema.tables.iter().enumerate() {
        let _ = writeln!(w, "            {i} => \"{}\",", t.name);
    }
    let _ = writeln!(w, "            _ => \"unknown\",");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(
        w,
        "    /// Per-table schema digest for optional-table negotiation in `EXT_FEATURES` (`LLP 1248` D4)."
    );
    let _ = writeln!(w, "    pub const fn table_digest(id: u8) -> u64 {{");
    let _ = writeln!(w, "        match id {{");
    for (i, &dig) in table_digests.iter().enumerate() {
        let _ = writeln!(w, "            {i} => {dig:#018x},");
    }
    let _ = writeln!(w, "            _ => 0,");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(w, "}}");
    let _ = writeln!(w);
}

pub(super) fn write_encode_and_structure(w: &mut String, schema: &Schema) {
    let opt_headers = &schema.header[1..];
    assert!(
        opt_headers.len() <= 6,
        "format: at most 6 optional header fields fit in header_mask bits 0..=5"
    );

    let _ = writeln!(
        w,
        "    /// Bitmask of tables that carry at least one row in this plan (`1u128 << table_id::*`)."
    );
    let _ = writeln!(w, "    pub fn populated_tables_mask(&self) -> u128 {{");
    let _ = writeln!(w, "        let mut mask = 0u128;");
    for (i, t) in schema.tables.iter().enumerate() {
        let _ = writeln!(
            w,
            "        if !self.{}.is_empty() {{ mask |= 1u128 << {i}; }}",
            t.name
        );
    }
    let _ = writeln!(w, "        mask");
    let _ = writeln!(w, "    }}");
    let _ = writeln!(
        w,
        "    /// Whether this plan populates any component or typed-route optional table (`COMPONENT_MASK | FRAMES_MASK`)."
    );
    let _ = writeln!(
        w,
        "    pub fn uses_components_format(&self) -> bool {{ (self.populated_tables_mask() & (table_id::COMPONENT_MASK | table_id::FRAMES_MASK)) != 0 }}"
    );
    let _ = writeln!(
        w,
        "    /// Whether this plan populates any Slice-B component-frames optional table (`FRAMES_MASK`)."
    );
    let _ = writeln!(
        w,
        "    pub fn uses_frames_format(&self) -> bool {{ (self.populated_tables_mask() & table_id::FRAMES_MASK) != 0 }}"
    );
    let _ = writeln!(
        w,
        "    /// `(table_name, digest)` pairs for every populated optional table in ascending table-id order."
    );
    let _ = writeln!(
        w,
        "    pub fn optional_table_digests(&self) -> Vec<(&'static str, u64)> {{"
    );
    let _ = writeln!(
        w,
        "        let opt = self.populated_tables_mask() & table_id::OPTIONAL_MASK;"
    );
    let _ = writeln!(w, "        let mut out = Vec::new();");
    let _ = writeln!(w, "        for tid in 0..table_id::COUNT {{");
    let _ = writeln!(
        w,
        "            if (opt & (1u128 << tid)) != 0 {{ out.push((table_id::name(tid as u8), table_id::table_digest(tid as u8))); }}"
    );
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "        out");
    let _ = writeln!(w, "    }}");
    w.push_str(
        r#"    fn write_ext_features(w: &mut Writer, req_opt_tables: u128) {
        w.u64(req_opt_tables as u64);
        w.u64((req_opt_tables >> 64) as u64);
        w.u8(req_opt_tables.count_ones() as u8);
        for tid in 0..table_id::COUNT {
            if (req_opt_tables & (1u128 << tid)) != 0 {
                w.u8(tid as u8);
                w.u64(table_id::table_digest(tid as u8));
            }
        }
    }
"#,
    );

    // Format-7 encode
    let _ = writeln!(w, "    /// Canonical Format-7 encoding: 24-byte prefix, `app_id`, `header_mask`-first conditional header + optional `EXT_FEATURES`, `pool_mask`, strictly ascending sparse `(table_id:8, row_count:24)` directory, then fixed-width rows for present tables only. Deterministic for equal plans.");
    let _ = writeln!(w, "    pub fn encode(&self) -> Vec<u8> {{");
    let _ = writeln!(w, "        let mut w = Writer::default();");
    let _ = writeln!(w, "        w.bytes(MAGIC); w.u32(FORMAT_VERSION); w.u64(FORMAT_DIGEST); w.u64(self.kernel_schema_digest);");
    let _ = writeln!(w, "        w.string(&self.app_id);");
    let _ = writeln!(
        w,
        "        let req_opt_tables = self.populated_tables_mask() & table_id::OPTIONAL_MASK;"
    );
    let _ = writeln!(
        w,
        "        let mut header_mask = if req_opt_tables != 0 {{ HEADER_EXT_FEATURES }} else {{ 0u8 }};"
    );
    for (bit, f) in opt_headers.iter().enumerate() {
        let mask = 1u8 << bit;
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        if !self.{}.is_empty() {{ header_mask |= {mask:#04x}u8; }}",
                f.name
            );
        } else {
            let _ = writeln!(
                w,
                "        if self.{}.is_some() {{ header_mask |= {mask:#04x}u8; }}",
                f.name
            );
        }
    }
    let _ = writeln!(
        w,
        "        if self.compiler_identity != 0 {{ header_mask |= HEADER_COMPILER_IDENTITY; }}"
    );
    let _ = writeln!(w, "        w.u8(header_mask);");
    for f in opt_headers {
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        if !self.{}.is_empty() {{ w.string(&self.{}); }}",
                f.name, f.name
            );
        } else {
            let _ = writeln!(
                w,
                "        if let Some(v) = self.{} {{ w.u32(v.0); }}",
                f.name
            );
        }
    }
    let _ = writeln!(
        w,
        "        if req_opt_tables != 0 {{ Self::write_ext_features(&mut w, req_opt_tables); }}"
    );
    let _ = writeln!(
        w,
        "        if self.compiler_identity != 0 {{ w.u64(self.compiler_identity); }}"
    );
    let _ = writeln!(w, "        let pool_mask = (!self.strings.is_empty() as u8) | ((!self.code.is_empty() as u8) << 1) | ((!self.data.is_empty() as u8) << 2);");
    let _ = writeln!(w, "        w.u8(pool_mask);");
    let _ = writeln!(w, "        if !self.strings.is_empty() {{ w.u32(self.strings.len() as u32); for s in &self.strings {{ w.string(s); }} }}");
    let _ = writeln!(w, "        if !self.code.is_empty() {{ w.u32(self.code_len() as u32); w.extend_with(|buf| self.code.write_all(buf)); }}");
    let _ = writeln!(w, "        if !self.data.is_empty() {{ w.u32(self.data.len() as u32); w.bytes(&self.data); }}");
    let _ = writeln!(w, "        let mut table_count = 0u8;");
    for t in &schema.tables {
        let _ = writeln!(
            w,
            "        if !self.{}.is_empty() {{ table_count += 1; }}",
            t.name
        );
    }
    let _ = writeln!(w, "        w.u8(table_count);");
    for (i, t) in schema.tables.iter().enumerate() {
        let _ = writeln!(
            w,
            "        if !self.{}.is_empty() {{ let n = self.{}.len(); assert!(n <= MAX_TABLE_ROWS as usize, \"table `{}` exceeds Format-7 24-bit row limit\"); w.u32((({i}u32) << 24) | (n as u32)); }}",
            t.name, t.name, t.name
        );
    }
    for t in &schema.tables {
        let _ = writeln!(w, "        if !self.{}.is_empty() {{", t.name);
        let _ = writeln!(w, "        for r in self.{}.iter() {{", t.name);
        for f in &t.fields {
            let stmt = match parse_codec(&f.codec) {
                Codec::U8 => format!("w.u8(r.{});", f.name),
                Codec::U16 => format!("w.u16(r.{});", f.name),
                Codec::U32 => format!("w.u32(r.{});", f.name),
                Codec::I32 => format!("w.i32(r.{});", f.name),
                Codec::F64 => format!("w.f64(r.{});", f.name),
                Codec::Bool => format!("w.u8(r.{} as u8);", f.name),
                Codec::Str => format!("w.u32(r.{}.0);", f.name),
                Codec::Enum(_) => format!("w.u8(r.{} as u8);", f.name),
                Codec::Idx(_) => format!("w.u32(r.{}.0);", f.name),
                Codec::Opt(_) => format!("w.u32(r.{}.map_or(u32::MAX, |v| v.0));", f.name),
                Codec::Range(_) => format!("w.u32(r.{f}.start); w.u32(r.{f}.len);", f = f.name),
                Codec::Code | Codec::Bytes => {
                    format!("w.u32(r.{f}.offset); w.u32(r.{f}.len);", f = f.name)
                }
            };
            let _ = writeln!(w, "            {stmt}");
        }
        let _ = writeln!(w, "        }}");
        let _ = writeln!(w, "        }}");
    }
    let _ = writeln!(w, "        w.into_vec()");
    let _ = writeln!(w, "    }}");

    // structure: the canonical Format-7 bytes without the design's values
    let _ = writeln!(
        w,
        "    /// The plan's structure (LLP 1121 stage 4): its canonical bytes without"
    );
    let _ = writeln!(
        w,
        "    /// token and role-override values; profile colours stay because hosts"
    );
    let _ = writeln!(
        w,
        "    /// take them at boot. Strings are sorted and references remapped, so"
    );
    let _ = writeln!(
        w,
        "    /// values cannot reorder strings the app pass interns after them."
    );
    let _ = writeln!(
        w,
        "    /// A dev loop compares structures to send value-only edits as batches."
    );
    let _ = writeln!(
        w,
        "    pub fn structure(&self) -> Vec<u8> {{ self.structure_parts().0 }}"
    );
    let _ = writeln!(
        w,
        "    pub(super) fn structure_parts(&self) -> (Vec<u8>, Vec<bool>) {{"
    );
    let _ = writeln!(
        w,
        "        let design = |r: &ThemeRow| !self.str(r.value).contains(\"(--\");"
    );
    let _ = writeln!(
        w,
        "        let mut values = vec![false; self.strings.len()];"
    );
    let _ = writeln!(
        w,
        "        for r in &self.theme {{ if design(r) {{ values[r.value.0 as usize] = true; }} }}"
    );
    let _ = writeln!(w, "        for r in &self.theme_slices {{ if !self.str(r.value).contains(\"(--\") {{ values[r.value.0 as usize] = true; }} }}");
    for t in &schema.tables {
        for f in &t.fields {
            if !matches!(parse_codec(&f.codec), Codec::Str)
                || (f.name == "value" && (t.name == "theme" || t.name == "theme_slices"))
            {
                continue;
            }
            let _ = writeln!(
                w,
                "        for r in self.{}.iter() {{ values[r.{}.0 as usize] = false; }}",
                t.name, f.name
            );
        }
    }
    let _ = writeln!(w, "        for r in &self.theme {{ if !design(r) {{ values[r.value.0 as usize] = false; }} }}");
    w.push_str(
        r#"        let mut code = self.code.to_vec();
        let mut r = Reader::new(&code);
        let mut whole = true;
        let mut code_strings = Vec::new();
        let mut starts = vec![false; code.len()];
        'code: while !r.is_empty() {
            starts[r.position()] = true;
            let Some(op) = r.u8().ok().and_then(Opcode::from_wire) else {
                whole = false;
                break;
            };
            for operand in op.operands() {
                let at = r.position();
                let ok = match operand {
                    Operand::U8 | Operand::Enum(_) => r.u8().is_ok(),
                    Operand::U16 => r.u16().is_ok(),
                    Operand::U32 | Operand::Idx(_) => r.u32().is_ok(),
                    Operand::F64 => r.f64().is_ok(),
                    Operand::Str => match r.u32() {
                        Ok(v) => match values.get_mut(v as usize) {
                            Some(value) => {
                                *value = false;
                                code_strings.push((at, v as usize));
                                true
                            }
                            None => false,
                        },
                        Err(_) => false,
                    },
                };
                if !ok {
                    whole = false;
                    break 'code;
                }
            }
        }
        // Table-only comparisons omit the code pool but retain body offsets.
        if !code.is_empty() {
            // A separately validated body can start inside an operand and
            // read a string that the pooled scan did not see.
            self.each_code(&mut |c| {
                if c.len != 0 && starts.get(c.offset as usize) != Some(&true) {
                    whole = false;
                }
            });
        }
"#,
    );
    let _ = writeln!(
        w,
        "        if !whole {{ values.iter_mut().for_each(|v| *v = false); }}"
    );
    let _ = writeln!(w, "        let mut w = Writer::default();");
    let _ = writeln!(w, "        w.bytes(MAGIC); w.u32(FORMAT_VERSION); w.u64(FORMAT_DIGEST); w.u64(self.kernel_schema_digest);");
    let _ = writeln!(w, "        w.string(&self.app_id);");
    let _ = writeln!(
        w,
        "        let req_opt_tables = self.populated_tables_mask() & table_id::OPTIONAL_MASK;"
    );
    let _ = writeln!(
        w,
        "        let mut header_mask = if req_opt_tables != 0 {{ HEADER_EXT_FEATURES }} else {{ 0u8 }};"
    );
    for (bit, f) in opt_headers.iter().enumerate() {
        let mask = 1u8 << bit;
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        if !self.{}.is_empty() {{ header_mask |= {mask:#04x}u8; }}",
                f.name
            );
        } else {
            let _ = writeln!(
                w,
                "        if self.{}.is_some() {{ header_mask |= {mask:#04x}u8; }}",
                f.name
            );
        }
    }
    let _ = writeln!(
        w,
        "        if self.compiler_identity != 0 {{ header_mask |= HEADER_COMPILER_IDENTITY; }}"
    );
    let _ = writeln!(w, "        w.u8(header_mask);");
    for f in opt_headers {
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        if !self.{}.is_empty() {{ w.string(&self.{}); }}",
                f.name, f.name
            );
        } else {
            let _ = writeln!(
                w,
                "        if let Some(v) = self.{} {{ w.u32(v.0); }}",
                f.name
            );
        }
    }
    let _ = writeln!(
        w,
        "        if req_opt_tables != 0 {{ Self::write_ext_features(&mut w, req_opt_tables); }}"
    );
    let _ = writeln!(
        w,
        "        if self.compiler_identity != 0 {{ w.u64(self.compiler_identity); }}"
    );
    let _ = writeln!(w, "        let mut ids = vec![0u32; self.strings.len()];");
    w.push_str(
        r#"        let mut strings: Vec<_> = self.strings.iter().enumerate()
            .filter(|(i, _)| !values[*i]).collect();
        if whole {
            strings.sort_unstable_by(|(_, a), (_, b)| a.cmp(b));
        }
        let pool_mask = (!strings.is_empty() as u8) | ((!code.is_empty() as u8) << 1) | ((!self.data.is_empty() as u8) << 2);
        w.u8(pool_mask);
        if !strings.is_empty() {
            w.u32(strings.len() as u32);
            for (rank, (id, text)) in strings.into_iter().enumerate() {
                ids[id] = rank as u32;
                w.string(text);
            }
        }
        if !code.is_empty() {
            if whole {
                for (at, id) in code_strings {
                    code[at..at + 4].copy_from_slice(&ids[id].to_le_bytes());
                }
            }
            w.u32(code.len() as u32);
            w.bytes(&code);
        }
        if !self.data.is_empty() {
            w.u32(self.data.len() as u32);
            w.bytes(&self.data);
        }
"#,
    );
    let _ = writeln!(w, "        let mut table_count = 0u8;");
    for t in &schema.tables {
        let _ = writeln!(
            w,
            "        if !self.{}.is_empty() {{ table_count += 1; }}",
            t.name
        );
    }
    let _ = writeln!(w, "        w.u8(table_count);");
    for (i, t) in schema.tables.iter().enumerate() {
        let _ = writeln!(
            w,
            "        if !self.{}.is_empty() {{ w.u32((({i}u32) << 24) | (self.{}.len() as u32)); }}",
            t.name, t.name
        );
    }
    for t in &schema.tables {
        let _ = writeln!(w, "        if !self.{}.is_empty() {{", t.name);
        let _ = writeln!(w, "        for r in self.{}.iter() {{", t.name);
        for f in &t.fields {
            if f.name == "value" && (t.name == "theme" || t.name == "theme_slices") {
                let _ = writeln!(
                    w,
                    "            if self.str(r.value).contains(\"(--\") {{ w.string(self.str(r.value)); }}"
                );
                continue;
            }
            let stmt = match parse_codec(&f.codec) {
                Codec::U8 => format!("w.u8(r.{});", f.name),
                Codec::U16 => format!("w.u16(r.{});", f.name),
                Codec::U32 => format!("w.u32(r.{});", f.name),
                Codec::I32 => format!("w.i32(r.{});", f.name),
                Codec::F64 => format!("w.f64(r.{});", f.name),
                Codec::Bool => format!("w.u8(r.{} as u8);", f.name),
                Codec::Str => format!("w.u32(ids[r.{}.0 as usize]);", f.name),
                Codec::Enum(_) => format!("w.u8(r.{} as u8);", f.name),
                Codec::Idx(_) => format!("w.u32(r.{}.0);", f.name),
                Codec::Opt(_) => format!("w.u32(r.{}.map_or(u32::MAX, |v| v.0));", f.name),
                Codec::Range(_) => format!("w.u32(r.{f}.start); w.u32(r.{f}.len);", f = f.name),
                Codec::Code | Codec::Bytes => {
                    format!("w.u32(r.{f}.offset); w.u32(r.{f}.len);", f = f.name)
                }
            };
            let _ = writeln!(w, "            {stmt}");
        }
        let _ = writeln!(w, "        }}");
        let _ = writeln!(w, "        }}");
    }
    let _ = writeln!(w, "        (w.into_vec(), values)");
    let _ = writeln!(w, "    }}");
}

pub(super) fn write_decode_and_validate(w: &mut String, schema: &Schema) {
    let opt_headers = &schema.header[1..];
    let opt_header_mask: u8 = (1u8 << opt_headers.len()) - 1;
    assert!(
        (opt_header_mask & 0x40) == 0 && (opt_header_mask & 0x80) == 0,
        "format: optional header bits must not overlap HEADER_EXT_FEATURES (bit 6) or HEADER_COMPILER_IDENTITY (bit 7)"
    );
    let allowed_header_mask: u8 = opt_header_mask | 0x40u8 | 0x80u8;

    let _ = writeln!(w, "    /// Decode only the named snapshot entry (LLP 1126 D2); running app plans are refused.");
    let _ = writeln!(w, "    pub fn decode_snapshot(bytes: &[u8], kind: &str) -> Result<Plan, PlanError> {{ if kind.is_empty() {{ return Err(PlanError::WrongEntry); }} Self::decode_from_admitted::<{{ table_id::ALL_MASK }}, false>(bytes, None, Some(kind), false) }}");
    let _ = writeln!(w, "    /// Decode a terminal entry's plan (LLP 1101.003 D9): a plan for another surface is refused by name before its tables are read.");
    let _ = writeln!(w, "    pub fn decode_terminal(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from_admitted::<{{ table_id::ALL_MASK }}, false>(bytes, None, None, true) }}");
    let _ = writeln!(w, "    /// Decode and validate whole, admitting every declared table. Every index, range, code, and data reference is checked before the plan is returned; a failure names the row.");
    let _ = writeln!(
        w,
        "    pub fn decode(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from_admitted::<{{ table_id::ALL_MASK }}, false>(bytes, None, None, false) }}"
    );
    let _ = writeln!(w, "    /// [`Plan::decode`] of bytes that live as long as the program (a plan linked into it): the data pool, a baked app's largest part, stays in those bytes instead of a copy.");
    let _ = writeln!(
        w,
        "    pub fn decode_static(bytes: &'static [u8]) -> Result<Plan, PlanError> {{ Self::decode_admitted_static::<{{ table_id::ALL_MASK }}>(bytes) }}"
    );
    let _ = writeln!(
        w,
        "    /// Fail-closed Format-7 decoder admitting ONLY the tables set in `ADMITTED` (`LLP 1248` D4)."
    );
    let _ = writeln!(
        w,
        "    pub fn decode_admitted<const ADMITTED: u128>(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_product::<ADMITTED, true>(bytes) }}
    /// Decode with the owned bytecode storage selected by the product links.
    pub fn decode_product<const ADMITTED: u128, const PAGED: bool>(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from_admitted::<ADMITTED, PAGED>(bytes, None, None, false) }}"
    );
    let _ = writeln!(
        w,
        "    /// Static-borrowing variant of [`Plan::decode_admitted`] (`LLP 1248` D4)."
    );
    let _ = writeln!(
        w,
        "    pub fn decode_admitted_static<const ADMITTED: u128>(bytes: &'static [u8]) -> Result<Plan, PlanError> {{ Self::decode_from_admitted::<ADMITTED, false>(bytes, Some(crate::input::Lending::All(bytes)), None, false) }}"
    );
    let _ = writeln!(
        w,
        "    /// Terminal-surface variant of [`Plan::decode_admitted`] (LLP 1101.003 D9, `LLP 1248` D4)."
    );
    let _ = writeln!(
        w,
        "    pub fn decode_terminal_admitted<const ADMITTED: u128>(bytes: &[u8]) -> Result<Plan, PlanError> {{ Self::decode_from_admitted::<ADMITTED, true>(bytes, None, None, true) }}"
    );

    w.push_str(
        r#"    /// Borrow the pools and node bytes from a permanent mapping. Bindings
    /// keep the same dictionary and validation order as in an owned plan.
    pub(crate) fn decode_admitted_mapped<const ADMITTED: u128>(bytes: &'static [u8]) -> Result<Plan, PlanError> {
        Self::decode_from_admitted::<ADMITTED, false>(bytes, Some(crate::input::Lending::Pools(bytes)), None, false)
    }

    const SCHEMA_TABLES: u128 = (1 << table_id::TYPES) | (1 << table_id::FIELDS)
        | (1 << table_id::SOURCES) | (1 << table_id::SOURCE_PARAMS);

    /// Read a GUI plan's strings, type graph and source signatures for a store codec.
    /// Checks the format and optional table digests, framing, references and type cycles.
    /// Use [`Plan::decode`] for admission. Other rows and bytecode are skipped.
    pub fn decode_schema(bytes: &[u8]) -> Result<crate::TypeSchema, PlanError> {
        let (plan, _) = Self::read_tables::<{ table_id::ALL_MASK }, true>(bytes, None, None, false, false)?;
        plan.validate_header_refs::<{ Self::SCHEMA_TABLES }>()?;
        plan.validate_rows_in::<{ Self::SCHEMA_TABLES }>(&mut plan.code.reader())?;
        plan.validate_acyclic_types()?;
        Ok(crate::TypeSchema {
            strings: plan.strings,
            types: plan.types,
            fields: plan.fields,
            sources: plan.sources,
            source_params: plan.source_params,
        })
    }

    fn decode_from_admitted<const ADMITTED: u128, const PAGED: bool>(bytes: &[u8], lent: Option<crate::input::Lending>, snapshot: Option<&str>, terminal: bool) -> Result<Plan, PlanError> {
        let (mut plan, deferred_code) = Self::read_tables::<ADMITTED, false>(bytes, lent, snapshot, terminal, PAGED)?;
        if let Some(raw) = deferred_code.filter(|_| PAGED) {
            plan.validate_admitted_in::<ADMITTED>(&mut crate::code_pool::CodeReader::Flat(raw))?;
            plan.code = crate::code_pool::CodePool::compact(raw);
        } else {
            plan.validate_admitted::<ADMITTED>()?;
        }
        Ok(plan)
    }

    fn read_tables<'a, const ADMITTED: u128, const SCHEMA_ONLY: bool>(bytes: &'a [u8], lent: Option<crate::input::Lending>, snapshot: Option<&str>, terminal: bool, compact_code: bool) -> Result<(Plan, Option<&'a [u8]>), PlanError> {
        use crate::input::Lending;
        let (pools, lent) = match lent {
            Some(Lending::All(bytes)) => (Some(bytes), Some(bytes)),
            Some(Lending::Pools(bytes)) => (Some(bytes), None),
            None => (None, None),
        };
"#,
    );
    let _ = writeln!(w, "        let mut r = Reader::new(bytes);");
    let _ = writeln!(
        w,
        "        if r.bytes(4)? != MAGIC {{ return Err(PlanError::BadMagic); }}"
    );
    let _ = writeln!(w, "        let version = r.u32()?; if version != FORMAT_VERSION {{ return Err(PlanError::UnsupportedVersion(version)); }}");
    let _ = writeln!(w, "        let digest = r.u64()?; if digest != FORMAT_DIGEST {{ return Err(PlanError::FormatDigestMismatch {{ expected: FORMAT_DIGEST, actual: digest }}); }}");
    let _ = writeln!(w, "        let kernel_schema_digest = r.u64()?;");
    let _ = writeln!(w, "        let app_id = r.str()?;");
    let _ = writeln!(w, "        let header_mask = r.u8()?;");
    if allowed_header_mask != 0xff {
        let _ = writeln!(
            w,
            "        if (header_mask & !{allowed_header_mask:#04x}u8) != 0 {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"header_mask\" }}); }}"
        );
    }
    for (bit, f) in opt_headers.iter().enumerate() {
        let mask = 1u8 << bit;
        if f.codec == "string" {
            let _ = writeln!(
                w,
                "        let {} = if (header_mask & {mask:#04x}u8) != 0 {{ let s = r.str()?; if s.is_empty() {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"{}\" }}); }} s }} else {{ \"\" }};",
                f.name, f.name
            );
        } else {
            let Codec::Opt(t) = parse_codec(&f.codec) else {
                unreachable!()
            };
            let p = pascal(&t);
            let _ = writeln!(
                w,
                "        let {} = if (header_mask & {mask:#04x}u8) != 0 {{ let v = r.u32()?; if v == u32::MAX {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"{}\" }}); }} Some({p}Id(v)) }} else {{ None }};",
                f.name, f.name
            );
        }
    }
    w.push_str(
        r#"        let mut ext_opt_tables_declared = 0u128;
        if (header_mask & HEADER_EXT_FEATURES) != 0 {
            let lo = r.u64()? as u128;
            let hi = r.u64()? as u128;
            let req_tables = lo | (hi << 64);
            let missing_tables = req_tables & !ADMITTED;
            if missing_tables != 0 {
                let id = missing_tables.trailing_zeros() as u8;
                return Err(PlanError::UnadmittedTable { id, table: table_id::name(id) });
            }
            let opt_count = r.u8()? as usize;
            if opt_count == 0 || opt_count > 128 {
                return Err(PlanError::BadCount(opt_count as u32));
            }
            let mut prev_opt: Option<u8> = None;
            for _ in 0..opt_count {
                let tid = r.u8()?;
                let dig = r.u64()?;
                if prev_opt.is_some_and(|p| tid <= p) || tid >= 128 {
                    return Err(PlanError::BadReference { table: "header", row: tid as u32, field: "ext_features" });
                }
                prev_opt = Some(tid);
                if (tid as usize) >= table_id::COUNT {
                    return Err(PlanError::UnadmittedTable { id: tid, table: "unknown" });
                }
                let bit = 1u128 << tid;
                if (table_id::OPTIONAL_MASK & bit) == 0 || (req_tables & bit) == 0 {
                    return Err(PlanError::BadReference { table: "header", row: tid as u32, field: "ext_features" });
                }
                if (ADMITTED & bit) == 0 {
                    return Err(PlanError::UnadmittedTable { id: tid, table: table_id::name(tid) });
                }
                let expected = table_id::table_digest(tid);
                if dig != expected {
                    return Err(PlanError::TableDigestMismatch { table: table_id::name(tid), expected, actual: dig });
                }
                ext_opt_tables_declared |= bit;
            }
            if req_tables != ext_opt_tables_declared {
                return Err(PlanError::BadReference { table: "header", row: 0, field: "ext_features" });
            }
        }
        let compiler_identity = if (header_mask & HEADER_COMPILER_IDENTITY) != 0 {
            let v = r.u64()?;
            if v == 0 {
                return Err(PlanError::BadReference { table: "header", row: 0, field: "compiler_identity" });
            }
            v
        } else {
            0
        };
"#,
    );
    let _ = writeln!(w, "        if snapshot_entry != snapshot.unwrap_or(\"\") {{ return Err(PlanError::WrongEntry); }}");
    let _ = writeln!(w, "        if (surface == \"terminal\") != terminal {{ return Err(PlanError::WrongSurface {{ plan: if surface.is_empty() {{ \"gui\".into() }} else {{ surface.into() }}, host: if terminal {{ \"terminal\" }} else {{ \"gui\" }} }}); }}");

    // Typed pool_mask (bit 0 = strings, bit 1 = code, bit 2 = data; bits 3..=7 reserved 0).
    let _ = writeln!(w, "        let pool_mask = r.u8()?;");
    let _ = writeln!(
        w,
        "        if (pool_mask & !0x07u8) != 0 {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"pool_mask\" }}); }}"
    );
    let _ = writeln!(
        w,
        "        let strings = if (pool_mask & 1) != 0 {{ crate::pool::Strings::decode_nonempty(&mut r, bytes, pools)? }} else {{ crate::pool::Strings::default() }};"
    );
    w.push_str(
        r#"        let mut deferred_code = None;
        let mut pool = |bit| -> Result<alloc::borrow::Cow<'static, [u8]>, PlanError> {
            if pool_mask & bit == 0 { return Ok(alloc::borrow::Cow::Borrowed(&[])); }
            let n = r.count()?;
            if n == 0 { return Err(PlanError::BadCount(0)); }
            let at = r.position();
            let bytes = r.bytes(n)?;
            Ok(match pools {
                _ if SCHEMA_ONLY => alloc::borrow::Cow::Borrowed(&[]),
                Some(lent) => alloc::borrow::Cow::Borrowed(&lent[at..at + n]),
                None if bit == 2 && compact_code && n >= crate::code_pool::PAGED_CODE_THRESHOLD => {
                    deferred_code = Some(bytes);
                    alloc::borrow::Cow::Borrowed(&[])
                }
                None => alloc::borrow::Cow::Owned(bytes.to_vec()),
            })
        };
        let code = pool(2u8)?.into();
        let data = pool(4u8)?;
"#,
    );

    // Pass 1: sparse strictly ascending packed (table_id:8, row_count:24) directory.
    let _ = writeln!(w, "        let table_count = r.u8()? as usize;");
    let _ = writeln!(
        w,
        "        if table_count > 128 {{ return Err(PlanError::BadCount(table_count as u32)); }}"
    );
    let _ = writeln!(w, "        let mut dir = [(0u8, 0u32); 128];");
    let _ = writeln!(w, "        let mut prev_id: Option<u8> = None;");
    let _ = writeln!(w, "        let mut dir_opt_tables = 0u128;");
    let _ = writeln!(w, "        for slot in &mut dir[..table_count] {{");
    let _ = writeln!(w, "            let entry = r.u32()?;");
    let _ = writeln!(w, "            let id = (entry >> 24) as u8;");
    let _ = writeln!(w, "            let count = entry & MAX_TABLE_ROWS;");
    let _ = writeln!(w, "            if id >= 128 || (id as usize) >= table_id::COUNT {{ return Err(PlanError::UnadmittedTable {{ id, table: \"unknown\" }}); }}");
    let _ = writeln!(
        w,
        "            if count == 0 {{ return Err(PlanError::BadCount(0)); }}"
    );
    let _ = writeln!(w, "            if let Some(prev) = prev_id {{ if id <= prev {{ return Err(PlanError::BadReference {{ table: \"directory\", row: id as u32, field: \"table_id\" }}); }} }}");
    let _ = writeln!(w, "            prev_id = Some(id);");
    let _ = writeln!(w, "            let bit = 1u128 << id;");
    let _ = writeln!(
        w,
        "            if (table_id::OPTIONAL_MASK & bit) != 0 {{ dir_opt_tables |= bit; }}"
    );
    let _ = writeln!(w, "            if (ADMITTED & bit) == 0 {{ return Err(PlanError::UnadmittedTable {{ id, table: table_id::name(id) }}); }}");
    let _ = writeln!(w, "            *slot = (id, count);");
    let _ = writeln!(w, "        }}");
    let _ = writeln!(w, "        if dir_opt_tables != ext_opt_tables_declared {{ return Err(PlanError::BadReference {{ table: \"header\", row: 0, field: \"ext_features\" }}); }}");

    // Empty tables use the same storage as populated ones.
    for t in &schema.tables {
        let init = if t.name == "nodes" {
            "if pools.is_some() { Rows::lent(&[]) } else { Rows::default() }"
        } else if LENT_TABLES.contains(&t.name.as_str()) {
            "if lent.is_some() { Rows::lent(&[]) } else { Rows::default() }"
        } else {
            "Vec::new()"
        };
        let _ = writeln!(w, "        let mut {} = {init};", t.name);
    }

    // Pass 2: fixed-width row payloads in exact directory order.
    let _ = writeln!(w, "        let mut s = crate::bytes::Sticky::new(r);");
    let _ = writeln!(w, "        for &(id, count) in &dir[..table_count] {{");
    let _ = writeln!(w, "            if s.failed() {{ break; }}");
    let _ = writeln!(w, "            let n = count as usize;");
    let _ = writeln!(w, "            match id {{");
    for (i, t) in schema.tables.iter().enumerate() {
        let p = pascal(&t.name);
        let row = row_width(t);
        let lent = LENT_TABLES.contains(&t.name.as_str());
        let _ = writeln!(
            w,
            "                {i} if (ADMITTED & (1u128 << {i})) != 0 => {{"
        );
        let _ = writeln!(
            w,
            "                    if n.checked_mul({row}).is_none() {{ s.fail(PlanError::BadCount(count), ()); continue; }}"
        );
        // Read a partial final row normally to report the exact field shortfall.
        let _ = writeln!(w, "                    if SCHEMA_ONLY && Self::SCHEMA_TABLES & (1 << {i}) == 0 && s.skip_rows(n, {row}) {{ continue; }}");
        if lent {
            let _ = writeln!(w, "                    let at = s.position();");
        }
        if t.name == "bindings" {
            let _ = writeln!(w, "                    let mut decoded = rows::Bindings::new(if lent.is_none() {{ s.reserve(n, {row}) }} else {{ 0 }});");
        } else if lent {
            // Only rows with no invalid scalar encodings can skip field decoding.
            // References and ranges are checked by validate_rows in either storage.
            assert!(t.fields.iter().all(|f| !matches!(
                parse_codec(&f.codec),
                Codec::Bool | Codec::Enum(_) | Codec::F64
            )));
            let _ = writeln!(w, "                    if s.skip_rows(n, {row}) {{");
            let _ = writeln!(w, "                        let range = at..s.position();");
            let _ = writeln!(w, "                        {} = match pools {{ Some(data) => Rows::lent(&data[range]), None => Rows::copied(&bytes[range]) }};", t.name);
            let _ = writeln!(w, "                        continue;");
            let _ = writeln!(w, "                    }}");
        } else {
            let _ = writeln!(
                w,
                "                    {}.reserve_exact(s.reserve(n, {row}));",
                t.name
            );
        }
        const FAST_TABLES: &[&str] = &[
            "regions", "arms", "handlers", "args", "actions", "derives", "slots",
        ];
        let fast = t.name == "bindings" || FAST_TABLES.contains(&t.name.as_str());
        // Check discriminants up front on complete wire rows, avoiding per-field Sticky overhead.
        if fast {
            let mut checks = Vec::new();
            let mut offset = 0;
            for f in &t.fields {
                let codec = parse_codec(&f.codec);
                let invalid = match &codec {
                    Codec::Bool => Some(format!("bytes[{offset}] > 1")),
                    Codec::Enum(e) => Some(format!("{e}::from_wire(bytes[{offset}]).is_none()")),
                    _ => None,
                };
                if let Some(test) = invalid {
                    checks.push((f.name.as_str(), offset, test));
                }
                offset += super::codec_width(&codec);
            }
            let _ = writeln!(
                w,
                "                    if let Some(table) = s.table(n, {row}) {{"
            );
            if lent {
                let _ = writeln!(w, "                        if lent.is_none() {{");
                let _ = writeln!(
                    w,
                    "                            for bytes in table.chunks_exact({row}) {{"
                );
                for (fname, off, test) in &checks {
                    let _ = writeln!(w, "                                if {test} {{ return Err(PlanError::UnknownEnum {{ table: \"{}\", field: \"{fname}\", value: bytes[{off}] }}); }}", t.name);
                }
                let _ = writeln!(
                    w,
                    "                                decoded.push(<{p}Row as rows::Row>::read(bytes));"
                );
                let _ = writeln!(w, "                            }}");
                if !checks.is_empty() {
                    let _ = writeln!(w, "                        }} else {{");
                    let _ = writeln!(
                        w,
                        "                            for bytes in table.chunks_exact({row}) {{"
                    );
                    for (fname, off, test) in &checks {
                        let _ = writeln!(w, "                                if {test} {{ return Err(PlanError::UnknownEnum {{ table: \"{}\", field: \"{fname}\", value: bytes[{off}] }}); }}", t.name);
                    }
                    let _ = writeln!(w, "                            }}");
                }
                let _ = writeln!(w, "                        }}");
            } else {
                let _ = writeln!(
                    w,
                    "                        for bytes in table.chunks_exact({row}) {{"
                );
                for (fname, off, test) in &checks {
                    let _ = writeln!(w, "                            if {test} {{ return Err(PlanError::UnknownEnum {{ table: \"{}\", field: \"{fname}\", value: bytes[{off}] }}); }}", t.name);
                }
                let _ = writeln!(w, "                            {}.push({p}Row {{", t.name);
                let mut offset = 0;
                for f in &t.fields {
                    let codec = parse_codec(&f.codec);
                    let read = match icon_path(&t.name, &f.name) {
                        true => super::read_at(&codec, offset).replacen("StrId(", "IconPathId(", 1),
                        false => super::read_at(&codec, offset),
                    };
                    let _ = writeln!(w, "                                {}: {read},", f.name);
                    offset += super::codec_width(&codec);
                }
                let _ = writeln!(w, "                            }});");
                let _ = writeln!(w, "                        }}");
            }
            let _ = writeln!(w, "                    }} else {{");
        }
        let _ = writeln!(w, "                    for _ in 0..n {{");
        let _ = writeln!(w, "                        let row = {p}Row {{");
        for f in &t.fields {
            let expr = match parse_codec(&f.codec) {
                Codec::U8 => "s.u8()".to_string(),
                Codec::U16 => "s.u16()".to_string(),
                Codec::U32 => "s.u32()".to_string(),
                Codec::I32 => "s.i32()".to_string(),
                Codec::F64 => "s.f64()".to_string(),
                Codec::Bool => format!("{{ let v = s.u8(); match v {{ 0 => false, 1 => true, _ => s.fail(PlanError::UnknownEnum {{ table: \"{}\", field: \"{}\", value: v }}, false) }} }}", t.name, f.name),
                Codec::Str if icon_path(&t.name, &f.name) => "IconPathId(s.u32())".to_string(),
                Codec::Str => "StrId(s.u32())".to_string(),
                Codec::Enum(e) => format!("{{ let v = s.u8(); match {e}::from_wire(v) {{ Some(e) => e, None => s.fail(PlanError::UnknownEnum {{ table: \"{}\", field: \"{}\", value: v }}, {e}::ALL[0]) }} }}", t.name, f.name),
                Codec::Idx(tt) => format!("{}Id(s.u32())", pascal(&tt)),
                Codec::Opt(tt) => format!("{{ let v = s.u32(); if v == u32::MAX {{ None }} else {{ Some({}Id(v)) }} }}", pascal(&tt)),
                Codec::Range(tt) => format!("{}Range {{ start: s.u32(), len: s.u32() }}", pascal(&tt)),
                Codec::Code => "Code { offset: s.u32(), len: s.u32() }".to_string(),
                Codec::Bytes => "Bytes { offset: s.u32(), len: s.u32() }".to_string(),
            };
            let _ = writeln!(w, "                            {}: {expr},", f.name);
        }
        let _ = writeln!(w, "                        }};");
        let _ = writeln!(w, "                        if s.failed() {{ break; }}");
        if t.name == "bindings" {
            let _ = writeln!(
                w,
                "                        if lent.is_none() {{ decoded.push(row); }}"
            );
        } else if lent {
            // A truncated final row reaches here only to report its first short field.
            let _ = writeln!(w, "                        let _ = row;");
        } else {
            let _ = writeln!(w, "                        {}.push(row);", t.name);
        }
        let _ = writeln!(w, "                    }}");
        if fast {
            let _ = writeln!(w, "                    }}");
        }
        if t.name == "bindings" {
            let _ = writeln!(
                w,
                "                    if lent.is_none() {{ bindings = decoded.finish(); }}"
            );
            let _ = writeln!(w, "                    if let Some(bytes) = lent {{ if !s.failed() {{ {} = Rows::lent(&bytes[at..s.position()]); }} }}", t.name);
        }
        let _ = writeln!(w, "                }}");
    }
    let _ = writeln!(w, "                _ => unreachable!(),");
    let _ = writeln!(w, "            }}");
    let _ = writeln!(w, "        }}");

    let _ = writeln!(w, "        let r = s.finish()?; if !r.is_empty() {{ return Err(PlanError::TrailingBytes(r.remaining())); }}");
    let _ = write!(
        w,
        "        let plan = Plan {{ kernel_schema_digest, compiler_identity, strings, code, data"
    );
    for f in &schema.header {
        if f.codec == "string" {
            let _ = write!(
                w,
                ", {0}: if SCHEMA_ONLY {{ String::new() }} else {{ {0}.into() }}",
                f.name
            );
        } else {
            let _ = write!(w, ", {}", f.name);
        }
    }
    for t in &schema.tables {
        let _ = write!(w, ", {}", t.name);
    }
    let _ = writeln!(w, " }};");
    let _ = writeln!(w, "        Ok((plan, deferred_code)) }}");

    // validate & validate_admitted
    let _ = writeln!(w, "    /// Check every cross-reference. A compiler-built plan must pass this before it is encoded; a decoded plan has passed it.");
    let _ = writeln!(w, "    pub fn validate(&self) -> Result<(), PlanError> {{ self.validate_admitted::<{{ table_id::ALL_MASK }}>() }}");
    let _ = writeln!(w, "    /// Validate admitting ONLY the tables set in `ADMITTED` (`LLP 1248` D4): any non-empty unadmitted table fails with [`PlanError::UnadmittedTable`].");
    let _ = writeln!(
        w,
        "    pub fn validate_admitted<const ADMITTED: u128>(&self) -> Result<(), PlanError> {{ self.validate_admitted_in::<ADMITTED>(&mut self.code.reader()) }}"
    );
    let _ = writeln!(
        w,
        "    #[inline(never)]\n    fn validate_admitted_in<const ADMITTED: u128>(&self, code: &mut crate::code_pool::CodeReader<'_>) -> Result<(), PlanError> {{"
    );
    let _ = writeln!(
        w,
        "        self.validate_header_refs::<{{ table_id::ALL_MASK }}>()?;"
    );
    let _ = writeln!(w, "        self.validate_rows_in::<ADMITTED>(code)?;");
    let _ = writeln!(w, "        self.validate_base_semantics_in(code)?;");
    let _ = writeln!(w, "        if (ADMITTED & table_id::FAILURE_MASK) != 0 {{ self.validate_mutation_failures()?; }}");
    let _ = writeln!(
        w,
        "        if (ADMITTED & table_id::PAGINATED_MASK) != 0 {{ self.validate_resource_pages_in(code)?; }}"
    );
    let _ = writeln!(
        w,
        "        if (ADMITTED & (table_id::COMPONENT_MASK | table_id::FRAMES_MASK)) != 0 {{ self.validate_components()?; }}"
    );
    let _ = writeln!(w, "        Ok(()) }}");
    let _ = writeln!(
        w,
        "    fn validate_header_refs<const TABLES: u128>(&self) -> Result<(), PlanError> {{"
    );
    for f in &schema.header {
        if f.codec != "string" {
            let Codec::Opt(t) = parse_codec(&f.codec) else {
                unreachable!()
            };
            let _ = writeln!(
                w,
                r#"        if TABLES & (1 << table_id::{id}) != 0 && self.{f}.is_some_and(|v| v.0 as usize >= self.{t}.len()) {{
            return Err(PlanError::BadReference {{ table: "header", row: 0, field: "{f}" }});
        }}"#,
                id = t.to_ascii_uppercase(),
                f = f.name
            );
        }
    }
    let _ = writeln!(w, "        Ok(()) }}");
    let _ = writeln!(
        w,
        "    fn validate_rows_in<const ADMITTED: u128>(&self, code: &mut crate::code_pool::CodeReader<'_>) -> Result<(), PlanError> {{"
    );
    let _ = writeln!(w, "        let mut scratch = JumpChecks::default();");
    let _ = writeln!(w, "        let strings = self.strings.len() as u64; let code_len = code.len() as u64; let data_len = self.data.len() as u64;");
    let _ = writeln!(w, "        let _ = (strings, code_len, data_len);");
    for (i, t) in schema.tables.iter().enumerate() {
        let _ = writeln!(w, "        if (ADMITTED & (1u128 << {i})) != 0 {{");
        let rows = if t.name == "bindings" {
            "validation_rows()"
        } else {
            "iter().enumerate()"
        };
        let _ = writeln!(w, "            for (i, r) in self.{}.{rows} {{", t.name);
        let _ = writeln!(w, "                let at = |field: &'static str| PlanError::BadReference {{ table: \"{}\", row: i as u32, field }};", t.name);
        for f in &t.fields {
            let check = match parse_codec(&f.codec) {
                Codec::Str => format!("if r.{f}.0 as u64 >= strings {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Idx(tt) => format!("if r.{f}.0 as usize >= self.{tt}.len() {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Opt(tt) => format!("if let Some(v) = r.{f} {{ if v.0 as usize >= self.{tt}.len() {{ return Err(at(\"{f}\")); }} }}", f = f.name),
                Codec::Range(tt) => format!("if r.{f}.start as u64 + r.{f}.len as u64 > self.{tt}.len() as u64 {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::Code => format!("if r.{f}.offset as u64 + r.{f}.len as u64 > code_len {{ return Err(at(\"{f}\")); }} self.check_code_admitted_in::<ADMITTED>(code, r.{f}, &mut scratch).map_err(|e| e.at(\"{}\", i as u32, \"{f}\"))?;", t.name, f = f.name),
                Codec::Bytes => format!("if r.{f}.offset as u64 + r.{f}.len as u64 > data_len {{ return Err(at(\"{f}\")); }}", f = f.name),
                Codec::F64 => format!("if !r.{f}.is_finite() {{ return Err(at(\"{f}\")); }}", f = f.name),
                _ => String::new(),
            };
            if !check.is_empty() {
                let _ = writeln!(w, "                {check}");
            }
        }
        let _ = writeln!(w, "                let _ = (&at, r);");
        let _ = writeln!(w, "            }}");
        let _ = writeln!(
            w,
            "        }} else if !self.{}.is_empty() {{ return Err(PlanError::UnadmittedTable {{ id: {i}, table: \"{}\" }}); }}",
            t.name, t.name
        );
    }
    let _ = writeln!(w, "        Ok(()) }}");
}
