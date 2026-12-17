//! Helpers for `style_snapshot` separated to keep every source file under the 1,500-line cap.
use exact_plan::{Plan, TypeKind, Value};
use exact_plan_analysis::viewport::{Viewport, SOURCE as VIEWPORT_SOURCE};

/// Build the initial resource values and placeholder flags for a static SSR snapshot.
pub(super) fn static_resources(plan: &Plan) -> (Vec<Option<Value>>, Vec<bool>) {
    let mut values = Vec::with_capacity(plan.resources.len());
    let mut is_placeholder = Vec::with_capacity(plan.resources.len());
    let viewport = Viewport::default();
    for row in &plan.resources {
        if plan.str(row.source) == VIEWPORT_SOURCE {
            if let Some(val) = viewport_record(plan, row.ty, viewport) {
                values.push(Some(val));
                is_placeholder.push(false);
                continue;
            }
        }
        if row.initial.len != 0 {
            if let Ok(val) = Value::from_bytes(plan.bytes(row.initial)) {
                values.push(Some(val));
                is_placeholder.push(false);
                continue;
            }
        }
        let placeholder = exact_plan_analysis::resource_placeholder(plan, row, &values, false);
        is_placeholder.push(placeholder.is_some());
        values.push(placeholder);
    }
    (values, is_placeholder)
}

pub(super) fn viewport_record(
    plan: &Plan,
    ty: exact_plan::TypesId,
    viewport: Viewport,
) -> Option<Value> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record {
        return None;
    }
    let mut fields = Vec::with_capacity(row.fields.len as usize);
    for field in row.fields.iter().map(|id| plan.field(id)) {
        fields.push(match plan.str(field.name) {
            "safeAreaTop" | "safeAreaRight" | "safeAreaBottom" | "safeAreaLeft" => {
                Value::Number(0.0)
            }
            "segments" => Value::list(Vec::new()),
            "gpuTier" => Value::str("none"),
            "accessibilityTextSize" if plan.type_(field.ty).kind == TypeKind::Bool => {
                Value::Bool(false)
            }
            "accessibilityTextSize" => Value::Number(1.0),
            other => viewport.field(other)?,
        });
    }
    Some(Value::record(fields))
}

pub(crate) fn row_keys_for(core: &exact_core::CoreSession, id: exact_core::SlotId) -> Vec<String> {
    let Some(row) = core.repeated_row(id) else {
        return Vec::new();
    };
    let Some(exact_core::keyed::Scalar::Utf8(address)) = row.fields().first() else {
        return Vec::new();
    };
    parse_core_row_keys(address).unwrap_or_default()
}

fn parse_core_row_keys(address: &str) -> Option<Vec<String>> {
    let (mut rest, mut keys) = (address, Vec::new());
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    while !rest.is_empty() {
        if let Some(position) = rest.strip_prefix('/') {
            let length = digits(position);
            if length == 0 {
                return None;
            }
            rest = &position[length..];
            continue;
        }
        let (length, identity) = rest.strip_prefix(':')?.split_once(':')?;
        let length: usize = length.parse().ok()?;
        let (identity, after) = (identity.get(..length)?, identity.get(length..)?);
        rest = after;
        if digits(identity) == identity.len()
            || identity
                .strip_prefix(['u', 's'])
                .is_some_and(|u| !u.is_empty() && digits(u) == u.len())
        {
            continue;
        }
        keys.push(format_core_key(identity));
    }
    Some(keys)
}

fn format_core_key(identity: &str) -> String {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let stripped = identity
        .strip_prefix('d')
        .and_then(|n| n.split_once(':'))
        .and_then(|(num, key)| (!num.is_empty() && digits(num) == num.len()).then_some(key))
        .unwrap_or(identity);
    if let Some(text) = stripped.strip_prefix("s:") {
        serde_json::to_string(text).unwrap_or_else(|_| format!("{text:?}"))
    } else if let Some(num) = stripped.strip_prefix("n:") {
        if let Ok(n) = num.parse::<f64>() {
            format!("{}", exact_num::Shortest(if n == 0. { 0. } else { n }))
        } else {
            num.to_owned()
        }
    } else if let Some(flag) = stripped.strip_prefix("b:") {
        flag.to_owned()
    } else {
        stripped.to_owned()
    }
}
