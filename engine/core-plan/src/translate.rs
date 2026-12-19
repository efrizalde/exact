#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{
    binding_name, catalog,
    code::{self, Value},
    inspect,
    support::{Field, Lower},
};
use exact_core::style_ir::literal as styles;
use exact_core::{
    layout_seam::{Constraints, LayoutKind},
    style_ir::{StyleOperand, StylePropId, StyleRule, StyleValue},
    vm::LayoutProgram,
};
use exact_plan::{NodesId, Plan, StrId};

#[derive(PartialEq)]
pub(super) enum Binding {
    Text(StrId),
    NoLayout,
    Paint(crate::paint::PaintField, bool),
    Style(StylePropId, StyleValue),
    Linked(StylePropId, StyleValue),
    Clear(StylePropId),
}

pub(super) fn href(s: &str) -> bool {
    s.is_empty()
        || (!cfg!(exact_native) && s.starts_with('#'))
        || (s.starts_with('/') && !s.starts_with("//"))
        || s.split_once(':').is_some_and(|(scheme, _)| {
            !scheme.is_empty()
                && scheme.chars().enumerate().all(|(i, c)| {
                    c.is_ascii_alphabetic() || (i > 0 && (c.is_ascii_digit() || "+-.".contains(c)))
                })
        })
}

/// A named value that cannot produce the first revision in this catalogue.
#[inline(never)]
pub(super) fn first_word(rule: Lower, word: &str) -> bool {
    use exact_core::scene_delta::StringProperty;
    match rule {
        Lower::Property(Field::Role) => {
            word.trim().is_empty()
                || word.split_ascii_whitespace().any(|token| {
                    catalog::ROLES
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case(token))
                })
        }
        Lower::Property(Field::String(StringProperty::NavigationBar)) if cfg!(exact_native) => {
            exact_core::scene_delta::Properties::navigation_mode(word).is_ok()
        }
        _ => true,
    }
}

pub(super) fn binding<const SELECT: u32>(
    plan: &Plan,
    binding: &exact_plan::BindingsRow,
    rule: Lower,
    v: Value,
    links: crate::Links,
) -> Option<Binding> {
    let names = links.styles.and_then(|s| s.named);
    binding_in::<SELECT>(plan, binding, rule, v, links, names)
}

/// A literal's binding where the literal parser holds `names`: a product's own named
/// styles' link, or every link where a plan is read to generate one.
fn binding_in<const SELECT: u32>(
    plan: &Plan,
    binding: &exact_plan::BindingsRow,
    rule: Lower,
    v: Value,
    links: crate::Links,
    names: Option<exact_core::style_ir::named::NamedStyles>,
) -> Option<Binding> {
    let styles = links.styles.map(|s| s.parse);
    match (rule, v) {
        (Lower::Property(Field::Heading), Value::Number(n)) if crate::field::valid_level(n) => {
            Some(Binding::NoLayout)
        }
        (
            Lower::Property(Field::String(exact_core::scene_delta::StringProperty::Href)),
            Value::Str(s),
        ) => href(plan.str(s)).then_some(Binding::NoLayout),
        (_, Value::Str(s))
            if SELECT & crate::PROPERTY_WORDS != 0 && !first_word(rule, plan.str(s)) =>
        {
            None
        }
        (Lower::ControlType, Value::Str(_)) => Some(Binding::NoLayout),
        (Lower::Property(Field::Role | Field::String(_)), Value::Str(_)) => Some(Binding::NoLayout),
        (Lower::Metadata, _) if SELECT & crate::LISTS != 0 => Some(Binding::NoLayout),
        // A style row another host honours: its literal is held by the plan and read by
        // nothing here.
        (Lower::Metadata, _) if binding.kind == exact_plan::BindingKind::Style => {
            Some(Binding::NoLayout)
        }
        (Lower::Property(Field::Text), Value::Str(s)) => Some(Binding::Text(s)),
        // A literal of the column's kind, as the current engine's rule for a property
        // value takes it: a number is also a string, and an integer has no fraction.
        (Lower::Column(_, kind), v) if SELECT & crate::CARRIED != 0 => {
            use exact_core::scene_delta::columns::Kind;
            match (kind, v) {
                (Kind::Str, Value::Str(_) | Value::Number(_))
                | (Kind::Bool, Value::Bool(_))
                | (Kind::Float, Value::Number(_)) => Some(Binding::NoLayout),
                (Kind::Int, Value::Number(n))
                    if crate::vocab::f64_fract_is_zero(n)
                        && n >= i64::MIN as f64
                        && n < -(i64::MIN as f64) =>
                {
                    Some(Binding::NoLayout)
                }
                _ => None,
            }
        }
        (Lower::PlaceholderColour, Value::Str(s)) if SELECT & crate::STYLED != 0 => {
            let decl = styles?(plan, binding, &exact_plan::Value::str(plan.str(s)))?;
            matches!(decl, crate::Declaration::PlaceholderColour(_)).then_some(Binding::NoLayout)
        }
        (Lower::Paint(_), _) if SELECT & crate::STYLED != 0 => {
            let value = crate::literal_value(plan, binding)?;
            let value = resolve_theme_literal(plan, links.theme, value);
            let decl = links
                .styles
                .and_then(|s| s.metric?(plan, binding, &value, links.style_column?))
                .or_else(|| styles?(plan, binding, &value))?;
            match decl {
                crate::Declaration::Palette(_) => Some(Binding::Paint(
                    crate::paint::PaintField::SymbolPalette,
                    false,
                )),
                crate::Declaration::Gradient(_) => {
                    Some(Binding::Paint(crate::paint::PaintField::Gradient, false))
                }
                crate::Declaration::Shadows(_) => {
                    Some(Binding::Paint(crate::paint::PaintField::Shadows, false))
                }
                crate::Declaration::KeyframeAnims(ref list) => Some(Binding::Paint(
                    if list.is_exit() {
                        crate::paint::PaintField::ExitAnimation
                    } else {
                        crate::paint::PaintField::Animation
                    },
                    false,
                )),
                #[cfg(not(exact_core_no_std))]
                crate::Declaration::Transition(_) => Some(Binding::NoLayout),
                crate::Declaration::EmptyShadow
                | crate::Declaration::EmptyAnim(_)
                | crate::Declaration::Clear => Some(Binding::NoLayout),
                crate::Declaration::Paint(op) => Some(Binding::Paint(
                    op.field,
                    matches!(op.value, crate::paint::PaintValue::Current),
                )),
                _ => None,
            }
        }
        (Lower::Style(id), _)
            if id == StylePropId::GRID_COLUMNS && links.styles?.grid.is_none() =>
        {
            None
        }
        (Lower::Style(id), v) if SELECT & crate::STYLED != 0 => {
            // A line-height token can name a number. The linked parser needs its type.
            let theme = links.theme.filter(|_| id != StylePropId::LINE_HEIGHT);
            let value = match v {
                Value::Bool(b) => styles::Literal::Bool(b),
                Value::Number(n) => styles::Literal::Number(n),
                Value::Str(s) => {
                    let raw = plan.str(s);
                    let named = theme.and_then(|t| {
                        if id == StylePropId::FIELD_SIZING {
                            None
                        } else if t.contextual || id == StylePropId::COLOR {
                            (t.colour)(plan, raw)
                        } else {
                            crate::theme::fixed_scalar(plan, raw).map(|(_, text)| text)
                        }
                    });
                    styles::Literal::Str(named.unwrap_or(raw))
                }
            };
            if let Some(v) = styles::value_in(id, value, names) {
                return Some(Binding::Style(id, v));
            }
            if id == StylePropId::FONT_FAMILY {
                match value {
                    styles::Literal::Number(n)
                        if n.is_finite()
                            && crate::vocab::f64_fract_is_zero(n)
                            && n >= 0.0
                            && (n as usize) < plan.stacks.len() =>
                    {
                        return Some(Binding::Linked(id, StyleValue::Keyword(n as u16)));
                    }
                    styles::Literal::Str(s) => {
                        let resolved = links
                            .theme
                            .and_then(|t| {
                                if t.contextual {
                                    (t.colour)(plan, s)
                                } else {
                                    crate::theme::family(plan, s)
                                }
                            })
                            .unwrap_or(s);
                        if let Some(idx) = crate::theme::font_family_stack(plan, resolved) {
                            return Some(Binding::Linked(id, StyleValue::Keyword(idx)));
                        }
                    }
                    _ => {}
                }
            }
            let original = resolve_theme_literal(plan, theme, crate::literal_value(plan, binding)?);
            // The controller supplies outer margins separately. Inside a card
            // the cell and its separator share the platform's text inset.
            let column = if !binding.written
                && links.style_column == Some(crate::StyleColumn::Web)
                && links.admission_host() == crate::AdmissionHost::UIKit
                && (id == StylePropId::FONT_SIZE
                    || original.as_str().is_some_and(|s| {
                        s.starts_with("-exact-grouped-row-inset")
                            || matches!(
                                s,
                                "-exact-grouped-row-padding-end" | "-exact-grouped-label-inset"
                            )
                    })) {
                Some(crate::StyleColumn::Ios)
            } else {
                links.style_column
            };
            let decl = links
                .styles
                .and_then(|s| s.metric?(plan, binding, &original, column?))
                .or_else(|| styles?(plan, binding, &original))?;
            match decl {
                crate::Declaration::Set(v)
                    if links.styles?.missing_environment(id, v).is_some() =>
                {
                    None
                }
                crate::Declaration::Set(v) => Some(Binding::Linked(id, v)),
                crate::Declaration::Clear => Some(Binding::Clear(id)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A literal beyond the scalar parser is compiled into the node's style program,
/// including on an otherwise stateful mount. Settlement has no parser to run for it.
pub fn linked_literal(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    links: crate::Links,
) -> Option<StyleValue> {
    match linked_declaration(p, b, links)? {
        crate::Declaration::Set(value) => Some(value),
        _ => None,
    }
}

/// The generator needs a parse arm for a clear even when the row reads it directly.
pub fn linked_declaration(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    links: crate::Links,
) -> Option<crate::Declaration> {
    if b.kind != exact_plan::BindingKind::Style {
        return None;
    }
    let rule @ Lower::Style(_) = crate::rule_of(b, None)? else {
        return None;
    };
    let v = code::Scan::scalar(&p.code_at(b.expr))?;
    match binding::<{ crate::STYLED }>(p, b, rule, v, links)? {
        Binding::Linked(_, v) => Some(crate::Declaration::Set(v)),
        Binding::Clear(_) => Some(crate::Declaration::Clear),
        _ => None,
    }
}

/// Whether a style declaration can name a text style: a literal that is one, as a mount
/// reads it, or a closed alternative of a computed one. A product whose plan has such a
/// declaration links the named styles' reader, and no other product does.
pub fn names_text_style(p: &Plan, b: &exact_plan::BindingsRow, links: crate::Links) -> bool {
    if b.kind != exact_plan::BindingKind::Style || b.id != crate::vocab::StyleId::FontSize as u16 {
        return false;
    }
    let rule = Lower::Style(StylePropId::FONT_SIZE);
    match code::Scan::default().literal(&p.code_at(b.expr)) {
        Ok(v) => {
            // Every link is held here: this decides whether the product links the names.
            let names = Some(exact_core::style_ir::named::NAMED_STYLES);
            match binding_in::<{ crate::STYLED }>(p, b, rule, v, links, names) {
                Some(Binding::Style(_, v) | Binding::Linked(_, v)) => v.named_font().is_some(),
                _ => false,
            }
        }
        Err(_) => links
            .styles
            .is_some_and(|s| crate::computed::names_style(p, b, s.parse)),
    }
}

/// Whether a declaration changes how text measures: spacing, clamping, wrapping or
/// overflow, which only a session's typography rows carry.
fn measures_text(b: &exact_plan::BindingsRow) -> bool {
    use StylePropId as P;
    b.kind == exact_plan::BindingKind::Style
        && matches!(
            crate::support::binding(b.kind, b.id).and_then(|rule| rule.style()),
            Some(
                P::LETTER_SPACING
                    | P::LINE_CLAMP
                    | P::WHITE_SPACE
                    | P::TEXT_OVERFLOW
                    | P::OVERFLOW_WRAP
                    | P::HYPHENS
                    | P::TEXT_WRAP_STYLE
                    | P::TEXT_BOX_TRIM
                    | P::TEXT_BOX_EDGE
                    | P::TEXT_TRANSFORM
            )
        )
}

pub(super) fn with_support(
    p: &Plan,
    space: Constraints,
    lookup: impl Fn(&str) -> Option<Lower>,
    scan: &mut code::Scan,
    links: crate::Links,
) -> Result<Vec<u8>, String> {
    let report = inspect(p, &lookup, scan, links)?;
    crate::require_supported::<{ u32::MAX }>(&report)?;
    if crate::visibility::selected(&report.used) {
        return Err("Use CoreEngine for hidden text because it requires scene projection".into());
    }
    if links
        .styles
        .and_then(|s| (s.paint?.prepare)(p, s.parse, s.metric, links.style_column))
        .is_some_and(|rows| rows.has_any_row(p))
    {
        return Err("host style rows require a Contract session; use boot".into());
    }
    // Translation without a session is the dynamic reader's, and the evaluator's own
    // names say whether a plan needs one, whatever a caller's links claim.
    if crate::needs_session(p, &report.used, exact_core_eval::supports) {
        return Err("stateful format-6 plan requires a Contract session; use boot".into());
    }
    for b in p.bindings.iter() {
        let resource = match linked_literal(p, &b, links) {
            Some(StyleValue::GridColumns(_)) => "a grid template",
            Some(StyleValue::Inset(_)) => "a safe-area inset",
            Some(StyleValue::Math(_)) => "a calculated length",
            // The program below measures text with no typography rows.
            _ if measures_text(&b) => "measurement typography",
            _ => continue,
        };
        return Err(format!("{resource} requires a Contract session; use boot"));
    }
    scene::<{ u32::MAX }>(
        p,
        space,
        lookup,
        scan,
        links,
        false,
        &mount_order(p, links.regions),
    )
}

pub(super) fn scene<const SELECT: u32>(
    p: &Plan,
    space: Constraints,
    lookup: impl Fn(&str) -> Option<Lower>,
    scan: &mut code::Scan,
    links: crate::Links,
    defer_properties: bool,
    nodes: &[NodesId],
) -> Result<Vec<u8>, String> {
    let mut indices = vec![0; p.nodes.len()];
    let mut program = LayoutProgram::new(space);
    for (index, &id) in nodes.iter().enumerate() {
        let n = p.node(id);
        let key = super::ordinal("node", catalog::NODES, n.node_type.into());
        let kind = match lookup(&key) {
            Some(Lower::Node(kind)) => kind,
            _ if links.property_mask & crate::CONTROLS != 0 => LayoutKind::Container,
            _ => return Err(key),
        };
        indices[id.0 as usize] = index as u32;
        let parent = n.parent.map(|p| indices[p.0 as usize]);
        let mut text = None;
        let mut rules = vec![StyleRule::initial_content_box()];
        if SELECT & crate::PROPERTY_WORDS != 0 {
            crate::tags::defaults::<false>(p, &n, &mut rules);
        }
        for binding_id in n.bindings.iter() {
            let b = p.binding(binding_id);
            if defer_properties || SELECT & crate::LISTS != 0 && crate::implicit_control_size(&b) {
                continue;
            }
            let key = binding_name(&b);
            let v = scan.literal(&p.code_at(b.expr)).map_err(|e| match e {
                code::ExpressionError::Opcode(op) => format!("translation lacks opcode.{op:?}"),
                code::ExpressionError::Shape => format!("invalid literal expression for {key}"),
            })?;
            match lookup(&key)
                .and_then(|rule| binding::<SELECT>(p, &b, rule, v, links))
                .or_else(|| {
                    (links.property_mask & crate::CONTROLS != 0).then_some(Binding::NoLayout)
                })
                .ok_or(key)?
            {
                Binding::NoLayout | Binding::Paint(..) => {}
                Binding::Clear(property) => rules.retain(|r| r.property != property),
                Binding::Text(s) => text = Some(s),
                Binding::Style(property, value) | Binding::Linked(property, value) => {
                    rules.push(StyleRule {
                        selector: Default::default(),
                        specificity: 0,
                        order: rules.len() as u32,
                        property,
                        operand: StyleOperand::binding(value, b.written),
                    })
                }
            }
        }
        if SELECT & crate::LISTS != 0 && links.property_mask & crate::LISTS != 0 {
            crate::lists::cells::rules(p, id, &links, &mut rules);
        }
        let kind = if let Some(progress) = crate::sites::progress(p, &n) {
            progress
        } else if let Some(control) = crate::sites::form_control(p, &n) {
            control
        } else if let Some(view) = crate::sites::view_kind(p, &n) {
            view
        } else {
            match kind {
                LayoutKind::Text
                    if links.property_mask & crate::CONTROLS != 0
                        && nodes.iter().any(|&other| p.node(other).parent == Some(id))
                        && !crate::sites::literal_prop(
                            p,
                            &n,
                            crate::vocab::PropId::SemanticTag,
                        )
                        .is_some_and(|tag| p.str(tag) == "time") =>
                {
                    LayoutKind::Container
                }
                LayoutKind::Text if text.is_none() => LayoutKind::AbsentText,
                _ if crate::sites::button(p, &n) => LayoutKind::Button,
                _ if crate::sites::button_box(p, &n) => LayoutKind::ButtonBox,
                _ => kind,
            }
        };
        program
            .push(kind, parent, text.map_or("", |id| p.str(id)), &rules)
            .map_err(|e| format!("style: {e:?}"))?;
    }
    program
        .compile()
        .map_err(|e| format!("core descriptor: {e:?}"))
}

fn resolve_theme_literal(
    plan: &Plan,
    theme: Option<crate::ThemeLink>,
    value: exact_plan::Value,
) -> exact_plan::Value {
    if let Some(theme) = theme {
        if let Some(resolved) = value.as_str().and_then(|name| {
            if theme.contextual {
                (theme.colour)(plan, name)
            } else {
                crate::theme::fixed_literal(plan, name)
            }
        }) {
            return exact_plan::Value::str(resolved);
        }
    }
    value
}

/// Parents precede children, with siblings in declared order on the validated plan.
pub fn mount_order(p: &Plan, regions: Option<crate::RegionLinks>) -> Vec<NodesId> {
    schedule(p, regions).0
}
/// The marker follows the first `cut` static mounts, before any trailing sibling.
/// Only the region link computes an interval; admission has refused a plan with a
/// region and none.
pub(super) fn schedule(
    p: &Plan,
    regions: Option<crate::RegionLinks>,
) -> (Vec<NodesId>, Option<(NodesId, usize)>) {
    let span = regions.and_then(|r| (r.interval)(p));
    let nodes = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm.is_none())
        .map(|(i, n)| (NodesId(i as u32), n.parent, n.order));
    exact_core::keyed::schedule::schedule(nodes, span)
}
