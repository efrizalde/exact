#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{catalog::ROLES, support::Field};
use exact_core::{CoreFault, SlotId, Turn};
use exact_plan::Value;

/// Publish a bound field's value on a node. A value of another kind refuses its own write
/// and nothing else: the property is unset, as the current engine unsets it, and the
/// journal given has its line. A carried column is written by the columns' link, which
/// only a product whose plan sets one gives, and its line is read from the turn's writes.
#[inline(never)]
pub(super) fn publish<const SELECT: u32>(
    plan: &exact_plan::Plan,
    columns: Option<&'static crate::ColumnLink>,
    field: Field,
    turn: &mut Turn<'_>,
    names: &mut exact_core::scene_names::Names,
    id: SlotId,
    value: Option<&Value>,
    journal: Option<&mut Vec<String>>,
) -> Result<(), CoreFault> {
    use exact_core::scene_delta::Operand;
    if let Field::Column(column, kind) = field {
        if SELECT & crate::CARRIED == 0 {
            return Err(CoreFault::InvalidPlan);
        }
        let link = columns.ok_or(CoreFault::InvalidPlan)?;
        return (link.publish)(link.store, turn, id, column, kind, value).map(drop);
    }
    // A value that is no string, boolean or number is of no kind a property with a
    // string field of its own takes. A number, which the current engine shows as its
    // text, still refuses its turn below: the formatter of numbers is code only a
    // product with the columns' link holds.
    let string = matches!(field, Field::String(_) | Field::Role);
    let scalar = |v: &Value| matches!(v, Value::Number(_)) || v.as_str().is_some();
    let value = match value {
        Some(Value::Number(n)) if matches!(field, Field::Heading) && valid_level(*n) => {
            Some(Operand::Level(*n as u32))
        }
        Some(v) if string && !scalar(v) => {
            if let Some(journal) = journal {
                let name = crate::support::named(field).unwrap_or("property");
                journal.push(format!("invalid {name} value; unset"));
            }
            None
        }
        // A level that is no whole number the property's 64 bits hold is of another
        // kind. A whole level outside the scene's range is refused with its turn below:
        // the current engine holds it and its publisher refuses the scene, so no host
        // is given it.
        Some(v) if matches!(field, Field::Heading) && !whole(v) => {
            if let Some(journal) = journal {
                journal.push("invalid accessibilityHeadingLevel value; unset".into());
            }
            None
        }
        Some(Value::Option(None)) if matches!(field, Field::Style(..) | Field::Border { .. }) => {
            None
        }
        Some(Value::Bool(b)) => Some(Operand::Bool(*b)),
        Some(Value::Number(n))
            if matches!(
                field,
                Field::String(exact_core::scene_delta::StringProperty::Value)
            ) =>
        {
            let formatted = format_number(*n);
            let result = if SELECT & crate::STYLED != 0 {
                field.publish(turn, names, id, Some(Operand::Text(&formatted)), ROLES)
            } else {
                field.publish_selected::<false>(
                    turn,
                    names,
                    id,
                    Some(Operand::Text(&formatted)),
                    ROLES,
                )
            };
            return result;
        }
        Some(Value::Number(n)) => Some(Operand::Number(*n)),
        Some(v) => Some(Operand::Text(v.as_str().ok_or(CoreFault::TypeMismatch)?)),
        None => None,
    };
    // A literal arrives resolved. A computed token still names a plan row.
    let symbol = match (field, value) {
        (
            Field::String(exact_core::scene_delta::StringProperty::ImageSource),
            Some(Operand::Text(src)),
        ) if cfg!(exact_host_appkit) && (crate::IMAGE_NODES || SELECT & crate::IMAGES != 0) => src
            .strip_prefix("symbol:")
            .filter(|name| name.starts_with("icon."))
            .and_then(|name| plan.icons.iter().find(|row| plan.str(row.name) == name))
            .map(|row| plan.str(row.sf))
            .filter(|sf| !sf.is_empty())
            .map(|sf| format!("symbol:sf/{sf}")),
        _ => None,
    };
    let value = symbol.as_deref().map(Operand::Text).or(value);
    let result = if SELECT & crate::STYLED != 0 {
        field.publish(turn, names, id, value, ROLES)
    } else {
        field.publish_selected::<false>(turn, names, id, value, ROLES)
    };
    result?;
    #[cfg(exact_native)]
    if matches!(
        field,
        Field::String(exact_core::scene_delta::StringProperty::SemanticTag)
    ) {
        turn.dialog_block(id, matches!(value, Some(Operand::Text("dialog"))))?;
    }
    Ok(())
}

/// Whether a value is an integer by the current engine's rule for an integer property:
/// a finite whole number its 64 bits hold.
fn format_number(n: f64) -> alloc::string::String {
    if n == 0.0 {
        return alloc::string::String::from("0");
    }
    alloc::format!("{n}")
}

fn whole(value: &Value) -> bool {
    let in_bits = |n: f64| n >= i64::MIN as f64 && n < -(i64::MIN as f64);
    matches!(value, Value::Number(n) if n.is_finite() && crate::vocab::f64_fract_is_zero(*n) && in_bits(*n))
}

/// Whether a literal level is one the scene's row holds.
pub(super) fn valid_level(n: f64) -> bool {
    let [min, max] = crate::catalog::HEADING_LEVEL;
    crate::vocab::f64_fract_is_zero(n) && (f64::from(min)..=f64::from(max)).contains(&n)
}

/// Each row uses the same selected publisher and the same column store as its parent.
pub(super) fn repeated<'a, const SELECT: u32>(
    plan: &'a exact_plan::Plan,
    columns: Option<&'static crate::ColumnLink>,
    styles: Option<&'a dyn crate::baked::Operands>,
    descriptions: Option<&'static crate::regions::DescriptionMargins>,
) -> impl Fn(Field, &mut Turn<'_>, SlotId, Option<&Value>) -> Result<(), CoreFault> + Copy + 'a {
    let paint = styles.and_then(|s| s.paint());
    let sheet_headers = crate::baked::sheet_headers::<SELECT>(styles);
    let descriptions = descriptions.filter(|_| SELECT & crate::PROPERTY_WORDS != 0);
    move |field, turn, node, value| {
        if let Field::String(exact_core::scene_delta::StringProperty::SemanticTag) = field {
            if let Some(link) = descriptions {
                (link.mount)(plan, turn, node, value)?;
            }
            if let Some(headers) = sheet_headers {
                let id = turn.declaration(node).ok_or(CoreFault::InvalidPlan)?;
                if let Some(style) = headers(id) {
                    turn.set_layout_style(node, style)?;
                }
            }
        }
        if let Field::HostStyle(style_id) = field {
            let none = Value::Option(None);
            let val = value.unwrap_or(&none);
            let decl = turn.declaration(node).ok_or(CoreFault::InvalidPlan)?;
            return paint
                .ok_or(CoreFault::InvalidPlan)?
                .publish_host_style(plan, decl, style_id, val, turn, node);
        }
        publish::<SELECT>(
            plan,
            columns,
            field,
            turn,
            &mut Default::default(),
            node,
            value,
            None,
        )
    }
}
