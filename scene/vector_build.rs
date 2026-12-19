//! Optional vector records and UIKit admission are declared beside the core table.
use serde_json::Value;
pub fn select(table: &Value, enabled: bool, flavor: u64) -> Value {
    let mut out = table.clone();
    if enabled {
        for row in out["roles"].as_array_mut().unwrap() {
            if row["name"] == "image" {
                row["feature"] = Value::Null;
            }
        }
        version(&mut out, table, flavor);
        for row in out["kinds"].as_array_mut().unwrap() {
            if let Some(replacement) = table["vector_kinds"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["name"] == row["name"])
            {
                *row = replacement.clone();
            }
        }
    } else {
        out["tables"]
            .as_array_mut()
            .unwrap()
            .retain(|r| r["feature"] != "vectors");
    }
    out
}
pub fn headers(table: &Value, flavor: u64) -> Value {
    let mut out = select(table, true, flavor);
    if flavor < 3 {
        super::omit(&mut out, &["tables"], "admission");
    }
    if flavor < 2 {
        super::omit(&mut out, &["tables", "records", "observations"], "native");
    }
    if flavor != 0 {
        super::add_typography(&mut out);
    }
    out
}

fn version(out: &mut Value, table: &Value, flavor: u64) {
    let key = [
        "vector_version",
        "typography_vector_version",
        "native_vector_version",
        "admission_vector_version",
    ][flavor as usize];
    let version = table[key].as_u64().unwrap();
    for key in [
        "version",
        "core_version",
        "typography_version",
        "native_version",
        "admission_version",
    ] {
        if !out[key].is_null() {
            out[key] = version.into();
        }
    }
}
