use exact_data_seam::{DataError, DataSource, Value};

struct Letters;

impl DataSource for Letters {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match source {
            "countLetters" => count(args, 97),
            "countOtherLetters" => count(args, 98),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

fn count(args: &[Value], unit: u16) -> Result<Value, DataError> {
    let text = match args {
        [text] => text.as_str(),
        _ => None,
    }
    .ok_or_else(|| DataError::BadArguments("expected one string".into()))?;
    Ok(Value::Number(
        text.encode_utf16().filter(|&value| value == unit).count() as f64,
    ))
}

exact_logic_abi::export!(Letters, Letters, stateless);
