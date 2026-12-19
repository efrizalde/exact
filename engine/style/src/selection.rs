//! The compiler's choice program runs in the node's actual committed frame.
use super::*;
use exact_core_engine::DevStyleSnapshot;
use exact_plan::Code;

fn code(v: &Json) -> Result<Code, String> {
    let err = || "invalid declaration selection code".to_owned();
    let [a, b] = v.as_array().ok_or_else(err)?.as_slice() else {
        return Err(err());
    };
    let u = |x: &Json| u32::try_from(x.as_u64().ok_or_else(err)?).map_err(|_| err());
    Ok(Code {
        offset: u(a)?,
        len: u(b)?,
    })
}

pub(super) fn resolve(
    snapshot: &DevStyleSnapshot,
    node: Node,
    key: u64,
    table: &crate::SelectionTable,
) -> Result<Option<SelectedDeclaration>, String> {
    let Some(record) = table.selection(key) else {
        return Ok(None);
    };
    let program = table
        .selection_program_ref()?
        .ok_or("missing development selection program")?;
    let eval = |c: Code| snapshot.eval_at(node, program, c);
    let candidates: Vec<StyleRange> =
        serde_json::from_value(record["candidates"].clone()).map_err(|e| e.to_string())?;
    let winner = match eval(code(&record["winner"])?)? {
        exact_plan::Value::Option(None) => None,
        v => Some(
            v.as_number()
                .filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n < (candidates.len() as f64))
                .ok_or("invalid winning declaration; rebuild development sites")?
                as usize,
        ),
    };
    let guards = record["guards"]
        .as_array()
        .filter(|g| g.len() == candidates.len())
        .ok_or("missing declaration guards; rebuild development sites")?;
    for (i, guard) in guards.iter().enumerate() {
        if winner.is_none() || winner == Some(i) {
            let active = eval(code(guard)?)?
                .as_bool()
                .ok_or("declaration guard is not boolean")?;
            if active != (winner == Some(i)) {
                return Err(
                    "losing declaration claimed as winner; rebuild development sites".into(),
                );
            }
        }
    }
    let raw_inputs = record["inputs"]
        .as_array()
        .ok_or("missing selection inputs")?;
    let mut inputs = Vec::with_capacity(raw_inputs.len());
    for i in raw_inputs {
        let c = code(&i["code"])?;
        let value = eval(c)?
            .as_bool()
            .ok_or("selection condition is not boolean")?;
        let reads = crate::SelectionTable::selection_reads(program, c)?;
        inputs.push(match i["name"].as_str() {
            Some(name) => SelectionInput::State {
                name: name.into(),
                value,
                reads,
            },
            None => SelectionInput::Condition { value, reads },
        });
    }
    Ok(Some(SelectedDeclaration {
        candidates,
        winner,
        inputs,
    }))
}
