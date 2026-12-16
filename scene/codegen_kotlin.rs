use super::{
    camel,
    codegen_layout::{self, Layout},
    list, revision_arrays, s,
};
use serde_json::Value;
use std::fmt::Write;

fn constant(name: &str) -> String {
    let mut word = String::new();
    let mut previous = ' ';
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if ch.is_ascii_uppercase() && previous.is_ascii_lowercase() {
                word.push('_');
            }
            word.push(ch.to_ascii_uppercase());
        } else if !word.ends_with('_') {
            word.push('_');
        }
        previous = ch;
    }
    word
}

fn constants(out: &mut String, owner: &str, values: impl IntoIterator<Item = (String, i32)>) {
    w!(out, "object {owner} {{\n");
    for (name, value) in values {
        w!(out, "    const val {}: Int = {value}\n", constant(&name));
    }
    w!(out, "}}\n\n");
}

fn numbered(values: &[Value]) -> impl Iterator<Item = (String, i32)> + '_ {
    values.iter().enumerate().map(|(i, value)| (s(value).into(), i32::try_from(i).unwrap()))
}

fn android_tiers(out: &mut String, table: &Value) {
    let tiers = list(&table["tiers"]);
    assert_eq!(
        tiers,
        &["Nothing", "Layer", "View"],
        "Android requires exactly Nothing, Layer and View tiers"
    );
    let checked = |row: &str, value: &Value| {
        let tier = value
            .as_str()
            .filter(|v| tiers.iter().any(|t| t == *v))
            .unwrap_or_else(|| panic!("{row}: set the Android tier to Nothing, Layer or View"));
        format!("SceneTier.{}", constant(tier))
    };
    let mut choose = String::new();
    for kind in list(&table["kinds"]) {
        let name = s(kind);
        let tier = checked(name, &kind["tier"]["android"]);
        w!(choose, "            SceneKind.{} -> {tier}\n", constant(name));
    }
    let (mut mask, mut raises) = (0_u32, String::new());
    let mut raising = Vec::new();
    for (index, row) in
        list(&table["tables"]).iter().enumerate().filter(|(_, r)| r["raises"].is_object())
    {
        let name = s(row);
        let tier = checked(name, &row["raises"]["android"]);
        if row["raises"]["android"] != "Nothing" {
            raising.push(row);
            mask |= 1_u32
                .checked_shl(u32::try_from(index).unwrap())
                .expect("Android uses the published 32-bit table mask");
            w!(raises, "        if (tableMask and (1 shl SceneTable.{}) != 0) tier = maxOf(tier, {tier})\n", constant(name));
        }
    }
    let row = checked("list row root", &table["android_list_row_root"]);
    w!(
        out,
        r#"object SceneAndroidTier {{
    const val RAISING_TABLES_MASK: Int = {mask}
    fun tier(kind: Int, tableMask: Int, listRowRoot: Boolean): Int {{
        var tier = when (kind) {{
{choose}            else -> throw IllegalArgumentException("Unknown scene kind: $kind")
        }}
        if (listRowRoot) tier = maxOf(tier, {row})
{raises}        return tier
    }}
"#,
        mask = mask as i32
    );
    android_raising(out, &raising);
    w!(out, "}}\n");
}

fn android_raising(out: &mut String, tables: &[&Value]) {
    let (mut keys, mut args, mut rows, mut removals) = <[String; 4]>::default().into();
    for row in tables {
        let (name, range) = (s(row), kotlin_field(s(&row["rows"])));
        let key = s(&list(&row["key"])[0]);
        w!(args, "        {range}: SceneReader.Range<Scene{name}>,\n");
        w!(rows, "        for (index in 0 until {range}.size / Scene{name}.STRIDE) {{\n");
        let table = constant(name);
        if key == "node" {
            w!(removals, "                SceneTable.{table} -> add(SceneRemoval.key(removals, index).toUInt())\n");
        } else {
            let method = kotlin_field(key);
            w!(keys, "    interface Held{name} {{ val node: UInt }}\n");
            w!(args, "        held{name}: (ULong) -> Held{name}?,\n");
            w!(rows, "            val previous = held{name}(Scene{name}.{method}({range}, index))?.node\n            val node = Scene{name}.node({range}, index)\n            if (previous != null && previous != node) add(previous)\n");
            w!(removals, "                SceneTable.{table} -> held{name}(SceneRemoval.key(removals, index))?.let {{ add(it.node) }}\n");
        }
        let node =
            if key == "node" { format!("Scene{name}.node({range}, index)") } else { "node".into() };
        w!(rows, "            add({node})\n        }}\n");
    }
    w!(
        out,
        r#"{keys}
    // Use the rows held before applying the revision for its visit keys.
    fun raisingNodes(
        removals: SceneReader.Range<SceneRemoval>,
{args}    ): List<UInt> = buildList {{
{rows}        for (index in 0 until removals.size / SceneRemoval.STRIDE) {{
            when (SceneRemoval.table(removals, index).toInt()) {{
{removals}            }}
        }}
    }}
"#
    );
}

fn kotlin_field(name: &str) -> String {
    let upper = camel(name);
    let mut chars = upper.chars();
    chars.next().unwrap().to_ascii_lowercase().to_string() + chars.as_str()
}

fn leaves(
    layouts: &[Layout<'_>],
    layout: &Layout<'_>,
    prefix: &str,
    prior: &str,
    visit: &mut impl FnMut(&str, &str, &str, &str),
) {
    for field in &layout.fields {
        let path = format!("{prefix}{}", field.name);
        let offset = format!("{prior}Scene{}.OFFSET_{}", layout.name, constant(&field.name));
        if let Some(nested) = layouts.iter().find(|r| r.name == field.ty) {
            if field.count == 1 {
                leaves(layouts, nested, &format!("{path}."), &format!("{offset} + "), visit);
            } else {
                for i in 0..field.count {
                    leaves(
                        layouts,
                        nested,
                        &format!("{path}_{i}."),
                        &format!("{offset} + {} + ", i * nested.size),
                        visit,
                    );
                }
            }
        } else {
            assert_eq!(field.count, 1, "repeat requires a nested record");
            let method = kotlin_field(&path.replace('.', "_"));
            visit(&path, &method, field.ty, &offset);
        }
    }
}

fn reader(out: &mut String, layouts: &[Layout<'_>], layout: &Layout<'_>) {
    let Layout { name, size, align, fields, padding, extent } = layout;
    w!(out, "object Scene{name} {{\n    const val STRIDE: Int = {size}\n    const val ALIGNMENT: Int = {align}\n");
    if *name == "Header" {
        w!(out, "    const val LENT_EXTENT: Int = {extent}\n");
    }
    w!(out, "    fun range(reader: SceneReader, bytes: ByteBuffer): SceneReader.Range<Scene{name}> = reader.table(bytes, STRIDE)\n");
    for field in fields {
        w!(out, "    const val OFFSET_{}: Int = {}\n", constant(&field.name), field.offset);
    }
    for (name, offset, len) in padding {
        let name = constant(name);
        w!(out, "    const val PADDING_{name}_OFFSET: Int = {offset}\n    const val PADDING_{name}_SIZE: Int = {len}\n");
    }
    leaves(layouts, layout, "", "", &mut |_, method, ty, offset| {
        let (kotlin, read, convert) = match ty {
            "u32" | "ColourRole" => ("UInt", "Int", ".toUInt()"),
            "f32" => ("Float", "Float", ""),
            "u64" => ("ULong", "Long", ".toULong()"),
            "i64" => ("Long", "Long", ""),
            _ => panic!("{name}.{method}: {ty} has no Kotlin reader"),
        };
        w!(out, "    fun {method}(range: SceneReader.Range<Scene{name}>, index: Int): {kotlin} =\n        range.bytes.get{read}(rowOffset(index, STRIDE, {offset})){convert}\n");
    });
    w!(out, "}}\n\n");
}

const READER: &str = r#"/** Read while the JNI loan is live. The caller gives each range its own buffer view. */
class SceneReader private constructor(header: ByteBuffer) {
    @JvmInline value class Range<T> internal constructor(internal val bytes: ByteBuffer) {
        internal val size: Int get() = bytes.limit()
    }

    class Catalogue private constructor() {
        fun revision(header: ByteBuffer): SceneReader = SceneReader(header)

        companion object {
            fun connect(): Catalogue {
                val actual = SceneCatalogueJni.fingerprint().toULong()
                require(actual == SCENE_CATALOGUE_FINGERPRINT) {
                    "Scene catalogue fingerprint mismatch: expected ${SCENE_CATALOGUE_FINGERPRINT.toString(16).padStart(16, '0')}, found ${actual.toString(16).padStart(16, '0')}"
                }
                return Catalogue()
            }
        }
    }

    init {
        require(header.limit() >= SceneHeader.OFFSET_SCHEMA + Int.SIZE_BYTES) {
            "Scene schema version is missing from the revision header"
        }
        val raw = header.getInt(SceneHeader.OFFSET_SCHEMA)
        val schema = if (header.order() == ByteOrder.LITTLE_ENDIAN) raw else Integer.reverseBytes(raw)
        require(schema == SCENE_SCHEMA_VERSION) {
            "Scene schema version mismatch: expected $SCENE_SCHEMA_VERSION, found $schema"
        }
        require(header.limit() == SceneHeader.LENT_EXTENT) {
            "Scene revision header length must be ${SceneHeader.LENT_EXTENT} bytes"
        }
    }

    val header: Range<SceneHeader> = Range(header.order(ByteOrder.LITTLE_ENDIAN))

    internal fun <T> table(bytes: ByteBuffer, stride: Int): Range<T> {
        require(bytes.limit() % stride == 0) {
            "Scene table length ${bytes.limit()} is not a whole number of $stride-byte records"
        }
        return Range(bytes.order(ByteOrder.LITTLE_ENDIAN))
    }
}

private object SceneCatalogueJni {
    external fun fingerprint(): Long
}

private fun rowOffset(index: Int, stride: Int, field: Int): Int =
    Math.addExact(Math.multiplyExact(index, stride), field)

"#;

// FNV-1a over length-prefixed strings and little-endian 64-bit integers. The
// catalogue order and offsets are fixed before hashing, including sparse IDs.
fn fingerprint(table: &Value, layouts: &[Layout<'_>], codes: &str) -> u64 {
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    let mut hash = |num: usize, name: &str| {
        let number = (num as u64).to_le_bytes();
        let length = (name.len() as u64).to_le_bytes();
        for byte in number.into_iter().chain(length).chain(name.bytes()) {
            state = (state ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    };
    let arrays = revision_arrays(table);
    hash(arrays.len(), "arrays");
    for array in arrays {
        hash(array.id, array.field);
        hash(0, array.rust);
    }
    hash(layouts.len(), "records");
    for layout in layouts {
        hash(layout.size, layout.name);
        hash(layout.fields.len(), "fields");
        for field in &layout.fields {
            hash(field.offset, &field.name);
            hash(field.width, field.ty);
        }
    }
    hash(0, codes);
    state
}

pub(super) fn generate(table: &Value, kernel: &Value) -> (String, String) {
    let rows = list(&table["records"]).iter().chain(list(&table["tables"]));
    let native = list(&table["tables"]).iter().any(|r| r["feature"] == "native");
    let focus = list(&table["focus_extension"]["records"]);
    let layouts = codegen_layout::records(rows.chain(focus), native);
    for layout in layouts.iter().rev().take(focus.len()) {
        super::focus_wire(layout);
    }
    let mut codes = String::new();
    for (name, key) in [
        ("Tier", "tiers"),
        ("Host", "hosts"),
        ("Kind", "kinds"),
        ("Role", "roles"),
        ("Table", "tables"),
        ("Presentation", "presentations"),
        ("Phase", "phases"),
        ("Observed", "observations"),
    ] {
        constants(&mut codes, &format!("Scene{name}"), numbered(list(&table[key])));
    }
    constants(
        &mut codes,
        "SceneArray",
        revision_arrays(table).into_iter().map(|a| (a.field.into(), a.id as i32)),
    );
    for (name, key) in [("Flag", "flags"), ("State", "states")] {
        let bits = numbered(list(&table[key]))
            .map(|(name, bit)| (name, 1_i32.checked_shl(bit as u32).unwrap()));
        constants(&mut codes, &format!("Scene{name}"), bits);
    }
    let colours = std::iter::once(("none".into(), 0)).chain(
        list(&kernel["colors"])
            .iter()
            .enumerate()
            .map(|(i, row)| (s(&row[0]).into(), (i + 1) as i32)),
    );
    constants(&mut codes, "SceneColourRole", colours);
    for name in
        ["TextAlign", "FontStyle", "Direction", "WhiteSpace", "TextOverflow", "FontVariantNumeric"]
    {
        constants(
            &mut codes,
            &format!("SceneKernel{name}"),
            numbered(list(&kernel["enums"][name]["values"])),
        );
    }
    let fingerprint = fingerprint(table, &layouts, &codes);
    let rust = format!("/// Identity of the selected Android scene catalogue.\npub const ANDROID_CATALOGUE_FINGERPRINT: u64 = 0x{fingerprint:016x};\n");
    let mut out = format!(
        "// Generated from the scene and kernel tables.\npackage dev.exact.core\n\nimport java.nio.ByteBuffer\nimport java.nio.ByteOrder\n\nconst val SCENE_SCHEMA_VERSION: Int = {}\nconst val SCENE_CATALOGUE_FINGERPRINT: ULong = 0x{fingerprint:016x}uL\n\n{READER}{codes}",
        table["version"],
    );
    android_tiers(&mut out, table);

    for layout in &layouts {
        reader(&mut out, &layouts, layout);
    }
    (out, rust)
}
