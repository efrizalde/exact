//! The carried columns' link (LLP 1190 C4): every property of the kernel schema without
//! a row of its own in the admission table is carried as a column of the schema's kind.
//! A product names [`COLUMNS`] only when its plan sets such a property, so the table of
//! kinds, the store, the value rules and admission's part are in no other product.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{catalog, panels, support, support::Lower, Admission};
use exact_core::scene_delta::columns::{link, Kind, Link, Value};
use exact_plan::{BindingKind, BindingsRow, Plan};

#[derive(Clone, Copy)]
pub struct ColumnLink {
    /// The store and each kind's value rule.
    pub store: &'static Link,
    /// The kind a property of this ordinal is carried as, where it is.
    pub kind: fn(u16) -> Option<Kind>,
    /// What a host reads of a node's columns beside its authored state: the node's
    /// flags with a carried `focusable` and `disabled` applied, given the flags it has
    /// and the two bits, as the current engine's walk reads the properties.
    pub flags: fn(&exact_core::scene_delta::Properties, u32, [u32; 2]) -> u32,
    /// The accessibility state bits a node's columns author, by the scene's table of
    /// states, and a range's value in millionths of its range: what a host is given of
    /// them in the node's authored row.
    pub state: fn(&exact_core::scene_delta::Properties) -> (u32, u32),
    /// Admission's part: a carried property is not missing, and a shape the carried
    /// properties select that the core does not mount is.
    pub admit: fn(&Plan, &mut Admission),
    /// Write one node's column from a binding's value through the store given; `false`
    /// where the value was of another kind and the column is unset.
    pub publish: Publish,
}
pub type Publish = fn(
    &'static Link,
    &mut exact_core::Turn<'_>,
    exact_core::SlotId,
    u16,
    Kind,
    Option<&exact_plan::Value>,
) -> Result<bool, exact_core::CoreFault>;
pub const COLUMNS: ColumnLink = ColumnLink {
    store: &Link {
        line: unset_line,
        ..link(exact_num::push_js)
    },
    kind: if support::WAKE_ROWS || support::ORIENTATION_ROWS {
        support::held_kind
    } else {
        support::carried
    },
    flags,
    state,
    admit,
    publish,
};

/// A binding's value as the operand a column's rule reads: a boolean, a number, a
/// string, or a value that is none of them and so of no column's kind.
fn publish(
    store: &'static Link,
    turn: &mut exact_core::Turn<'_>,
    id: exact_core::SlotId,
    column: u16,
    kind: Kind,
    value: Option<&exact_plan::Value>,
) -> Result<bool, exact_core::CoreFault> {
    use exact_core::scene_delta::Operand;
    use exact_plan::Value;
    let value = match value {
        Some(Value::Option(Some(inner))) => Some(inner.as_ref()),
        Some(Value::Option(None)) => None,
        other => other,
    };
    // Fork slice (koko-windows-host): a `TextDecorations` record
    // crosses as its column's named JSON (LLP 1114.007): the
    // value it was computed for and its spans. A record of
    // another shape is of no column's kind and unsets.
    let decorations = (column == crate::vocab::PropId::Decorations as u16)
        .then(|| value.and_then(decorations_json))
        .flatten();
    let operand = match &decorations {
        Some(json) => Some(Operand::Text(json)),
        None => value.map(|value| match value {
            Value::Bool(on) => Operand::Bool(*on),
            Value::Number(n) => Operand::Number(*n),
            other => other.as_str().map_or(Operand::Other, Operand::Text),
        }),
    };
    // A computed screen request outside its grammar is unset and journaled.
    // The compiler refuses such a literal (LLP 1172.008.001).
    let operand = match operand {
        Some(Operand::Text(word))
            if support::WAKE_ROWS
                && column == crate::vocab::PropId::Wakelock as u16
                && !matches!(word, "screen" | "none") =>
        {
            Some(Operand::Other)
        }
        Some(Operand::Text(word))
            if support::ORIENTATION_ROWS
                && column == crate::vocab::PropId::Orientationlock as u16
                && !exact_plan::orientation::WORDS.contains(&word) =>
        {
            Some(Operand::Other)
        }
        operand => operand,
    };
    let ok = turn.set_column(store, id, column, kind, operand)?;
    #[cfg(exact_button_metrics)]
    if column == crate::vocab::PropId::ButtonStyle as u16 {
        use exact_core::style_ir::{StyleOperand, StylePropId, StyleValue};
        let ordinal = value
            .and_then(Value::as_str)
            .and_then(|word| exact_schema::BUTTON_STYLES.iter().position(|&s| s == word));
        turn.set_style_value(
            id,
            StylePropId::BUTTON_STYLE,
            ordinal.map(|i| StyleOperand::Value(StyleValue::Keyword(i as u16 + 1))),
        )?;
    }
    if column == crate::vocab::PropId::Markup as u16 {
        let markdown = ok
            && value
                .and_then(Value::as_str)
                .is_some_and(|s| s.eq_ignore_ascii_case("markdown"));
        turn.set_markdown(id, markdown)?;
    }
    if column == crate::vocab::PropId::ViewBox as u16 {
        let size = if ok {
            value.and_then(Value::as_str).and_then(parse_view_box)
        } else {
            None
        };
        turn.set_svg_view_box(id, size)?;
    }
    if column == crate::vocab::PropId::Rows as u16 {
        let rows = if ok {
            value.and_then(|v| match v {
                Value::Number(n)
                    if n.is_finite() && crate::vocab::f64_fract_is_zero(*n) && *n >= 1.0 =>
                {
                    Some((*n as i64).clamp(1, 1024) as u32)
                }
                _ => None,
            })
        } else {
            None
        };
        turn.set_textarea_rows(id, rows)?;
    }
    if column == crate::vocab::PropId::ColSpan as u16
        || column == crate::vocab::PropId::RowSpan as u16
    {
        let is_row = column == crate::vocab::PropId::RowSpan as u16;
        let span = if ok {
            value.and_then(|v| match v {
                Value::Number(n) if n.is_finite() => {
                    let n = *n as i64;
                    Some(if n < 0 {
                        1
                    } else if is_row {
                        n.clamp(0, 65534) as u32
                    } else {
                        n.clamp(1, 1000) as u32
                    })
                }
                _ => None,
            })
        } else {
            None
        };
        turn.set_table_span(id, is_row, span)?;
    }
    Ok(ok)
}

/// A `TextDecorations(value, spans)` record as named JSON, or
/// `None` for a value of another shape. Span offsets are UTF-16
/// units, as authored.
fn decorations_json(value: &exact_plan::Value) -> Option<String> {
    use exact_plan::Value;
    let Value::Record(fields) = value else {
        return None;
    };
    let [text, Value::List(spans)] = fields.as_slice() else {
        return None;
    };
    let mut out = String::from("{\"value\":");
    json_string(&mut out, text.as_str()?);
    out.push_str(",\"spans\":[");
    for (i, span) in spans.iter().enumerate() {
        let Value::Record(span) = span else {
            return None;
        };
        let [name, Value::Number(start), Value::Number(end)] = span.as_slice() else {
            return None;
        };
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        json_string(&mut out, name.as_str()?);
        out.push_str(&format!(",\"start\":{start},\"end\":{end}}}"));
    }
    out.push_str("]}");
    Some(out)
}

fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out.push('"');
}

fn parse_view_box(text: &str) -> Option<(f32, f32)> {
    let mut parts = [0.0f32; 4];
    let mut count = 0usize;
    for chunk in text.split(|c: char| c.is_ascii_whitespace() || c == ',') {
        if chunk.is_empty() {
            continue;
        }
        if count >= 4 {
            return None;
        }
        let n = chunk.parse::<f32>().ok()?;
        if !n.is_finite() {
            return None;
        }
        parts[count] = n;
        count += 1;
    }
    (count == 4 && parts[2] > 0.0 && parts[3] > 0.0).then_some((parts[2], parts[3]))
}

/// The journal line for a column given a value of another kind: the column is unset and
/// the rest of its turn stands.
fn unset_line(column: u16) -> String {
    let name = catalog::name(catalog::PROPS, column).unwrap_or("property");
    format!("invalid {name} value; unset")
}

fn flags(
    properties: &exact_core::scene_delta::Properties,
    flags: u32,
    [focusable, disabled]: [u32; 2],
) -> u32 {
    let Some(set) = properties.carried() else {
        return flags;
    };
    let [focus, off] = catalog::FLAGS.map(|prop| set.get(prop));
    // A negative tabindex still allows explicit focus. An authored
    // focusable setting wins over the implication from tabindex.
    let has_index = || {
        matches!(
            set.get(exact_schema::PropId::TabIndex as u16),
            Some(Value::Int(_))
        )
    };
    let flags = match focus {
        Some(Value::Bool(true)) => flags | focusable,
        Some(Value::Bool(false)) => flags & !focusable,
        None if has_index() => flags | focusable,
        _ => flags,
    };
    match off {
        Some(Value::Bool(true)) => flags | disabled,
        _ => flags,
    }
}

fn state(properties: &exact_core::scene_delta::Properties) -> (u32, u32) {
    let Some(set) = properties.carried() else {
        return (0, 0);
    };
    let held = |&&(prop, _, word): &&(u16, u32, &str)| match set.get(prop) {
        Some(Value::Bool(on)) => (*on && word.is_empty()) || (!*on && word == "false"),
        Some(Value::Str(text)) => !word.is_empty() && *text == word,
        _ => false,
    };
    let bits = (catalog::STATES.iter().filter(held)).fold(0, |bits, row| bits | row.1);
    // A range's `aria-valuenow` within `aria-valuemin` (0) and `aria-valuemax` (100), as
    // the current engine's reader of accessibility reads them: a string that is no
    // finite number is the default, and a range that is empty has no value.
    let number = |prop: u16| match set.get(prop) {
        Some(Value::Str(text)) => {
            let text = text.try_string().ok();
            Some(text.and_then(|t| t.trim().parse::<f32>().ok().filter(|v| v.is_finite())))
        }
        _ => None,
    };
    let [now, min, max] = catalog::RANGE;
    let Some(now) = number(now) else {
        return (bits, 0);
    };
    let min = number(min).flatten().unwrap_or(0.);
    let max = number(max).flatten().unwrap_or(100.);
    let fraction = if max - min > 0. {
        (now.unwrap_or(min).clamp(min, max) - min) / (max - min)
    } else {
        0.
    };
    (
        bits | catalog::VALUED,
        crate::vocab::f64_round(f64::from(fraction * 1e6)) as u32,
    )
}

/// The column kind for a property, including selected screen requests.
pub fn carried_kind(prop: u16) -> Option<Kind> {
    (COLUMNS.kind)(prop)
}

/// A range publishes a form-control row even when all its bounds are implicit.
pub fn needs_columns(p: &Plan) -> bool {
    crate::lists::uses_window(p)
        || authored_columns(p)
        || (crate::sites::BUTTON_METRICS && crate::needs_button_metrics(p))
        || p.nodes.iter().any(|n| {
            crate::sites::form_control(p, &n) == Some(exact_core::layout_seam::LayoutKind::Range)
        })
}

fn authored_columns(p: &Plan) -> bool {
    p.bindings.iter().any(|b| {
        rule_of(&b, Some(&COLUMNS))
            .is_some_and(|r| r.column() || crate::theme::dynamic_text_input_type(p, &b))
    })
}

/// The column the link carries a binding's property as.
#[inline(always)]
pub(crate) fn column(b: &BindingsRow, columns: Option<&'static ColumnLink>) -> Option<Lower> {
    match (b.kind, columns) {
        (BindingKind::Prop, Some(c)) => (c.kind)(b.id).map(|kind| Lower::Column(b.id, kind)),
        _ => None,
    }
}

/// A binding's lowering: its row in the admission table, else its column.
#[inline(always)]
pub(crate) fn rule_of(b: &BindingsRow, columns: Option<&'static ColumnLink>) -> Option<Lower> {
    if crate::implicit_control_size(b) {
        return Some(Lower::Metadata);
    }
    support::binding(b.kind, b.id).or_else(|| match b.kind {
        BindingKind::Style => crate::terminal_style(&crate::binding_name(b)),
        BindingKind::Prop => column(b, columns),
    })
}

fn admit(p: &Plan, a: &mut Admission) {
    let carried = |key: &String| {
        let name = key.strip_prefix("prop.")?;
        let row = catalog::PROPS.iter().find(|row| row.1 == name)?;
        support::carried(row.0)
    };
    let held: Vec<String> = (a.missing.keys())
        .filter(|key| carried(key).is_some())
        .cloned()
        .collect();
    for key in held {
        a.missing.remove(&key);
    }
    // A panel is refused only beside a carried property: a plan that sets none is
    // admitted as it was before the columns, whichever links admission is run with.
    let panels = if authored_columns(p) {
        panels::deferred(p)
    } else {
        0
    };
    a.count("navigation.tab-panel".into(), panels, false);
}

/// The column link for a plan with a navigation tab's panel, which the panel link
/// ([`crate::TAB_REGIONS`]) makes at its tab's first selection: the panel is admitted.
pub const TAB_COLUMNS: ColumnLink = ColumnLink {
    admit: admit_tabbed,
    ..COLUMNS
};

/// As [`COLUMNS`] admits, with the panels admitted whose contents are the one arm the
/// expansion makes of a literal role's; any other panel is refused, whatever the plan
/// carries, since the panel link is what would run it.
#[inline]
fn admit_tabbed(p: &Plan, a: &mut Admission) {
    (COLUMNS.admit)(p, a);
    a.missing.remove("navigation.tab-panel");
    let unwrapped = crate::tabs::unwrapped_panels(p);
    a.count("navigation.tab-panel-role".into(), unwrapped, false);
}

#[cfg(test)]
#[path = "columns_tests.rs"]
mod tests;
