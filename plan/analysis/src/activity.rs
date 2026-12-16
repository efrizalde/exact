//! Live activity envelope limits shared by the compiler and presenters (LLP 1126.001).
use serde_json::{json, Value};

// serde_json and Foundation use the same shortest digits, with different
// fixed/scientific cutoffs and exponent padding. SwiftDtoa uses scientific
// notation below 1e-4 and above 2^53. JSONEncoder removes a final `.0`.
fn number_size_bound(number: &serde_json::Number) -> usize {
    let value = number.as_f64().unwrap();
    let serde = serde_json::to_string(&value).unwrap();
    let unsigned = serde.trim_start_matches('-');
    let (mantissa, exponent) = unsigned.split_once('e').unwrap_or((unsigned, "0"));
    let decimal = mantissa.find('.').unwrap_or(mantissa.len()) as i32;
    let digits = mantissa.replace('.', "");
    let leading = digits.len() - digits.trim_start_matches('0').len();
    let significant = digits.trim_matches('0').len();
    let point = decimal + exponent.parse::<i32>().unwrap() - leading as i32;
    let swift = if significant == 0 {
        1
    } else if point >= -3 && value.abs() <= 9_007_199_254_740_992.0 {
        if point <= 0 {
            2 + (-point) as usize + significant
        } else {
            (point as usize).max(significant) + usize::from(significant > point as usize)
        }
    } else {
        significant + usize::from(significant > 1) + 2 + (point - 1).abs().to_string().len().max(2)
    } + usize::from(serde.starts_with('-'));
    // A JSON preview can retain an i64/u64 spelling before its Double decode.
    serde.len().max(swift).max(number.to_string().len()).min(24)
}

// Both encoders use short escapes for these five controls. Foundation may also
// escape slashes and line separators. Reserve those spellings on both sides.
fn encoded_size_bound(value: &Value) -> usize {
    fn string(s: &str) -> usize {
        2 + s
            .chars()
            .map(|c| match c {
                '\u{8}' | '\t' | '\n' | '\u{c}' | '\r' => 2,
                '\u{0}'..='\u{1f}' | '\u{2028}' | '\u{2029}' => 6,
                '"' | '\\' | '/' => 2,
                _ => c.len_utf8(),
            })
            .sum::<usize>()
    }
    match value {
        Value::Null => 4,
        Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => number_size_bound(number),
        Value::String(s) => string(s),
        Value::Array(items) => {
            2 + items.len().saturating_sub(1) + items.iter().map(encoded_size_bound).sum::<usize>()
        }
        Value::Object(fields) => {
            2 + fields.len().saturating_sub(1)
                + fields
                    .iter()
                    .map(|(key, value)| string(key) + 1 + encoded_size_bound(value))
                    .sum::<usize>()
        }
    }
}

/// A shared conservative UTF-8 JSON size bound for attributes plus content state.
/// See `ActivityEnvelope.swift` and the shared activity-envelope.json fixture.
pub fn payload_bytes(
    kind: &str,
    generation: &str,
    shape: &str,
    state: &Value,
) -> Result<usize, String> {
    let attributes = json!({"kind":kind, "generation":generation, "shape":shape});
    let content = json!({"shape":shape, "state":state});
    let bytes = encoded_size_bound(&attributes) + encoded_size_bound(&content);
    if bytes > 4096 {
        Err(format!("attributes and state budget {bytes} bytes (conservative JSON bound); the limit is 4096 bytes; shorten the state"))
    } else {
        Ok(bytes)
    }
}
