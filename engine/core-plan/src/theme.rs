//! A theme's fixed colour entries, read where a text colour names one. Selected as a link,
//! so a product whose plan has no theme links none of it.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_core::{scene_delta::Field, style_ir::StylePropId};
use exact_plan::{Plan, Value};

fn is_hex(s: &str) -> bool {
    s.strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A colour entry's fixed value: the theme row of that name, when its value is a hex
/// literal or a `light-dark(#hex, #hex)` pair, as the current engine's row setter reads
/// the name with the plan's theme bound.
pub fn colour<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    let row = p.theme.iter().find(|r| p.str(r.name) == name)?;
    fixed_colour(p, row)
}

fn fixed_colour<'p>(p: &'p Plan, row: &exact_plan::ThemeRow) -> Option<&'p str> {
    let value = p.str(row.value);
    let literal = is_hex(value)
        || value
            .strip_prefix("light-dark(")
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once(','))
            .is_some_and(|(light, dark)| is_hex(light.trim()) && is_hex(dark.trim()));
    (row.kind == 0 && literal).then_some(value)
}

/// A fixed `family` theme entry (`kind == 6`): its raw stack string when it varies by no axis
/// and resolves to a declared stack in `plan.stacks`.
pub fn family<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    let row = p.theme.iter().find(|r| p.str(r.name) == name)?;
    if row.kind != 6 || row.slices.len != 0 || !p.str(row.role).is_empty() {
        return None;
    }
    let value = p.str(row.value);
    font_family_stack(p, value).map(|_| value)
}

/// A fixed length (`kind == 1`) or number (`kind == 2`) theme entry whose value is a concrete
/// literal (`px`, `rem`, `em`, `%`, or plain number, never `calc(...)` or another token).
pub fn fixed_scalar<'p>(p: &'p Plan, name: &str) -> Option<(u8, &'p str)> {
    let row = p.theme.iter().find(|r| p.str(r.name) == name)?;
    match row.kind {
        1 | 2 => Some((row.kind, fixed_style(p, row)?)),
        _ => None,
    }
}

/// Non-colour values shared by product admission and the baked choice table.
pub(crate) fn fixed_style<'p>(p: &'p Plan, row: &exact_plan::ThemeRow) -> Option<&'p str> {
    if row.slices.len != 0 || !p.str(row.role).is_empty() {
        return None;
    }
    let value = p.str(row.value).trim();
    let number = match row.kind {
        1 => value
            .strip_suffix("px")
            .or_else(|| value.strip_suffix("rem"))
            .or_else(|| value.strip_suffix("em"))
            .or_else(|| value.strip_suffix('%'))
            .unwrap_or(value),
        2 => value,
        // The style link parses the layers and light/dark inks at build time.
        // The product needs the same choice key as the inline declaration.
        3 if !value.is_empty() => return Some(value),
        _ => return None,
    };
    number
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
        .map(|_| value)
}

/// A fixed colour, length, number or box shadow.
pub fn fixed_literal<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    let row = p.theme.iter().find(|r| p.str(r.name) == name)?;
    if row.kind == 0 {
        fixed_colour(p, row)
    } else {
        fixed_style(p, row)
    }
}

// A number token supplies a factor, while a string such as "1.5" is invalid CSS here.
pub(crate) fn line_height(p: &Plan, value: &Value) -> Option<Value> {
    match fixed_scalar(p, value.as_str()?.trim())? {
        (1, raw) => Some(Value::str(raw)),
        (2, raw) => Some(Value::Number(exact_num::parse_f64(raw).ok()?)),
        _ => None,
    }
}

/// Resolve a mounted field using the product's fixed tokens or the contextual theme.
pub fn themed<const FULL: bool>(p: &Plan, field: Field, v: Value) -> Value {
    let Some(name) = v.as_str() else { return v };
    let resolved = match field {
        // Field sizing takes a keyword. Line height matches the authored spelling
        // before its reader can distinguish a number token from numeric text.
        Field::Style(StylePropId::FIELD_SIZING | StylePropId::LINE_HEIGHT, _) => None,
        Field::Style(..) | Field::HostStyle(..) if FULL => any_token(p, name),
        Field::Style(StylePropId::COLOR, _) => colour(p, name),
        Field::Style(StylePropId::FONT_FAMILY, _) => {
            return family(p, name)
                .and_then(|raw| font_family_stack(p, raw))
                .map(|idx| Value::Number(f64::from(idx)))
                .unwrap_or(v);
        }
        Field::Style(..) | Field::HostStyle(..) => fixed_literal(p, name),
        _ => None,
    };
    resolved.map(Value::str).unwrap_or(v)
}

pub fn rows<const FULL: bool>(p: &Plan, rows: &mut [exact_core::keyed::tree::Node<Value>]) {
    for row in rows {
        for (field, value) in &mut row.fields {
            *value = value.take().map(|v| themed::<FULL>(p, *field, v));
        }
        self::rows::<FULL>(p, &mut row.children);
    }
}

/// Any theme entry's default value by name (colours, lengths, numbers, font families).
pub fn any_token<'p>(p: &'p Plan, name: &str) -> Option<&'p str> {
    p.theme
        .iter()
        .find(|r| p.str(r.name) == name)
        .map(|r| p.str(r.value))
}

/// Full theme link admitting all token kinds and axes for development/origin hosts.
pub const FULL_THEME: crate::ThemeLink = crate::ThemeLink {
    batch: None,
    colour: any_token,
    rows: rows::<true>,
    themed: themed::<true>,
    contextual: true,
};

/// Generated products already have the parser's answers and skip this hook.
pub(crate) fn in_batch<R>(links: &crate::Links, plan: &Plan, parse: impl FnOnce() -> R) -> R {
    let Some(batch) = links
        .theme
        .and_then(|theme| theme.batch)
        .filter(|_| !plan.theme.is_empty())
    else {
        return parse();
    };
    let mut parse = Some(parse);
    let mut result = None;
    batch(plan, &mut || result = parse.take().map(|f| f()));
    result.expect("a theme batch must run its parser exactly once")
}

/// Whether `links` carries the full contextual theme (origin / development hosts).
#[inline(always)]
pub(crate) fn contextual(links: crate::Links) -> bool {
    links.theme.is_some_and(|t| t.contextual)
}

/// Origin/image node and property entries selected when `IMAGES` or contextual theme is active.
pub(crate) fn image_lookup(
    key: &str,
    paint_order: bool,
    contextual: bool,
) -> Option<crate::support::Lower> {
    use crate::support::{Field, Lower};
    match key {
        "node.Image" => Some(Lower::Node(exact_core::layout_seam::LayoutKind::Image)),
        "node.Head" if contextual => {
            Some(Lower::Node(exact_core::layout_seam::LayoutKind::Metadata))
        }
        "prop.imageSource" => Some(Lower::Property(Field::String(
            exact_core::scene_delta::StringProperty::ImageSource,
        ))),
        "layout.image-paint-order" if paint_order => Some(Lower::Metadata),
        "style.mode" | "style.widows" | "style.orphans" if contextual => Some(Lower::Metadata),
        _ => None,
    }
}

/// Combined image and contextual-host lookup helper.
pub(crate) fn lookup_extra<const SELECT: u32>(
    links: crate::Links,
    key: &str,
) -> Option<crate::support::Lower> {
    let images = crate::catalog::IMAGE_NODES
        || (SELECT & crate::IMAGES != 0 && links.property_mask & crate::IMAGES != 0);
    let contextual = contextual(links);
    (images || contextual).then(|| {
        image_lookup(
            key,
            images
                && SELECT & crate::PAINT_ORDER != 0
                && links.property_mask & crate::PAINT_ORDER != 0,
            contextual,
        )
    })?
}

/// Resolve a font-family theme value (stack index, generic keyword, or declared stack list)
/// to a stack index in `plan.stacks`, preferring exact full-stack matches before single-member
/// fallback so `"CustomHeavy", sans-serif` selects the composite custom stack instead of bare `sans-serif`.
pub(crate) fn font_family_stack(plan: &Plan, text: &str) -> Option<u16> {
    use exact_plan::StackMemberKind as K;
    let trimmed = text.trim();
    if let Ok(index) = trimmed.strip_prefix('#').unwrap_or(trimmed).parse::<u16>() {
        return (usize::from(index) < plan.stacks.len()).then_some(index);
    }
    let parse_generic = |s: &str| -> Option<K> {
        match s.to_ascii_lowercase().as_str() {
            "system-ui" | "-apple-system" => Some(K::SystemUi),
            "ui-sans-serif" => Some(K::UiSansSerif),
            "sans-serif" => Some(K::SansSerif),
            "ui-serif" => Some(K::UiSerif),
            "serif" => Some(K::Serif),
            "ui-monospace" => Some(K::UiMonospace),
            "monospace" => Some(K::Monospace),
            "ui-rounded" => Some(K::UiRounded),
            _ => None,
        }
    };
    let parse_part = |raw: &str| -> Option<(bool, String)> {
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let (quoted, inner) = if raw.len() >= 2
            && ((raw.starts_with('"') && raw.ends_with('"'))
                || (raw.starts_with('\'') && raw.ends_with('\'')))
        {
            (true, raw[1..raw.len() - 1].trim())
        } else {
            (false, raw)
        };
        (!inner.is_empty()).then(|| (quoted, inner.to_owned()))
    };
    let mut parsed: Vec<(bool, String)> = Vec::new();
    let mut start = 0usize;
    let mut quote: Option<char> = None;
    for (i, ch) in trimmed.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (None, q @ ('"' | '\'')) => quote = Some(q),
            (None, ',') => {
                if let Some(item) = parse_part(&trimmed[start..i]) {
                    parsed.push(item);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if let Some(item) = parse_part(&trimmed[start..]) {
        parsed.push(item);
    }
    if parsed.is_empty() {
        return None;
    }
    // 1. Exact ordered stack match in `plan.stacks` (handles `"CustomHeavy", sans-serif`).
    if let Some(exact_idx) = plan.stacks.iter().enumerate().find_map(|(i, stack)| {
        if stack.members.len as usize != parsed.len() {
            return None;
        }
        let matches_all = stack
            .members
            .iter()
            .zip(parsed.iter())
            .all(|(m_id, (quoted, name))| {
                let member = plan.stack_member(m_id);
                if !*quoted {
                    if let Some(gk) = parse_generic(name) {
                        return member.kind == gk && member.family.is_none();
                    }
                }
                member.kind == K::Family
                    && member.family.is_some_and(|fid| {
                        plan.str(plan.familie(fid).name).eq_ignore_ascii_case(name)
                    })
            });
        matches_all.then_some(i as u16)
    }) {
        return Some(exact_idx);
    }
    // 2. Fallback: first member matching a declared family or built-in generic.
    for (quoted, name) in &parsed {
        if !*quoted {
            let generic = match name.to_ascii_lowercase().as_str() {
                "system-ui" | "-apple-system" => Some(0u16),
                "ui-sans-serif" => Some(1),
                "sans-serif" => Some(2),
                "ui-serif" => Some(3),
                "serif" => Some(4),
                "ui-monospace" => Some(5),
                "monospace" => Some(6),
                "ui-rounded" => Some(7),
                _ => None,
            };
            if let Some(index) = generic {
                return (usize::from(index) < plan.stacks.len()).then_some(index);
            }
        }
        if let Some(family_idx) = plan
            .families
            .iter()
            .position(|f| plan.str(f.name).eq_ignore_ascii_case(name))
        {
            let target = Some(exact_plan::FamiliesId(family_idx as u32));
            let first_match = plan.stacks.iter().enumerate().find_map(|(i, stack)| {
                stack
                    .members
                    .iter()
                    .next()
                    .is_some_and(|m| plan.stack_member(m).family == target)
                    .then_some(i as u16)
            });
            let any_match = first_match.or_else(|| {
                plan.stacks.iter().enumerate().find_map(|(i, stack)| {
                    stack
                        .members
                        .iter()
                        .any(|m| plan.stack_member(m).family == target)
                        .then_some(i as u16)
                })
            });
            if let Some(stack_idx) = any_match {
                return Some(stack_idx);
            }
        }
    }
    None
}

/// Carried string column for dynamic `prop.type` on text inputs.
pub(crate) fn dynamic_control_field(
    p: &Plan,
    b: &exact_plan::BindingsRow,
) -> Option<exact_core::scene_delta::Field> {
    crate::code::Scan::default()
        .literal(p.code(b.expr))
        .is_err()
        .then_some(exact_core::scene_delta::Field::Column(
            crate::vocab::PropId::Type as u16,
            exact_core::scene_delta::columns::Kind::Str,
        ))
}

/// Whether `b` is a non-literal `prop.type` binding attached to a `NodeType::TextInput`
/// (excluding `textarea`) whose values stay inside text-field keyboard/password kinds (`LLP 1246.000` D1).
pub(crate) fn dynamic_text_input_type(p: &Plan, b: &exact_plan::BindingsRow) -> bool {
    b.kind == exact_plan::BindingKind::Prop
        && b.id == crate::vocab::PropId::Type as u16
        && crate::code::Scan::default()
            .literal(p.code(b.expr))
            .is_err()
        && p.nodes.iter().any(|n| {
            n.node_type == crate::vocab::NodeType::TextInput as u8
                && n.bindings.iter().any(|id| {
                    let row = p.binding(id);
                    row.kind == b.kind && row.id == b.id && row.expr == b.expr
                })
        })
}

pub(crate) fn skips_table(links: crate::Links, key: &str) -> bool {
    contextual(links)
        && matches!(
            key,
            "table.faces"
                | "table.families"
                | "table.axes"
                | "table.theme_slices"
                | "table.sequences"
                | "table.surfaces"
                | "table.surface_args"
        )
}
