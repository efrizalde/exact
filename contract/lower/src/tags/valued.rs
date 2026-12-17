use super::{attr, AttrTarget};
use exact_kernel_style::StyleId;

pub(super) fn insets(name: &str) -> Option<exact_kernel_style::PropId> {
    use exact_kernel_style::PropId::*;
    Some(match name {
        "-exact-respects-system-minimum-layout-margins" => RespectsSystemMinimumLayoutMargins,
        "-exact-layout-margins" => LayoutMargins,
        "-exact-directional-layout-margins" => DirectionalLayoutMargins,
        "-exact-preserves-superview-layout-margins" => PreservesSuperviewLayoutMargins,
        "-exact-insets-layout-margins-from-safe-area" => InsetsLayoutMarginsFromSafeArea,
        "-exact-scroll-inset-adjustment" => ScrollInsetAdjustment,
        "-exact-scroll-indicator-adjustment" => ScrollIndicatorAdjustment,
        "-exact-scroll-content-inset" => ScrollContentInset,
        "-exact-scroll-vertical-indicator-insets" => ScrollVerticalIndicatorInsets,
        "-exact-scroll-horizontal-indicator-insets" => ScrollHorizontalIndicatorInsets,
        _ => return None,
    })
}

enum ValueAdmission {
    Outline,
    Resize,
    ListMarker,
    ListStyle,
}

fn value_admission(name: &str) -> Option<ValueAdmission> {
    match name {
        "outline" => Some(ValueAdmission::Outline),
        "resize" => Some(ValueAdmission::Resize),
        "list-style" | "list-style-type" => Some(ValueAdmission::ListMarker),
        "listStyle" => Some(ValueAdmission::ListStyle),
        _ => None,
    }
}

pub(crate) fn requires_authored_value(name: &str) -> bool {
    value_admission(name).is_some()
}

/// Look up an attribute as written, routing names whose admission depends on the value.
pub fn attr_valued(name: &str, value: &contract_syntax::Expr) -> Option<AttrTarget> {
    use contract_syntax::Expr;
    match (value_admission(name), value) {
        // A reset-only outline keeps the single style row used by existing native plans.
        (Some(ValueAdmission::Outline), _)
            if crate::shorthands::literals(value).is_some_and(|leaves| {
                leaves
                    .iter()
                    .any(|(word, _)| !word.trim().eq_ignore_ascii_case("none"))
            }) =>
        {
            Some(AttrTarget::Shorthand)
        }
        (Some(ValueAdmission::Resize), Expr::Ident(..) | Expr::Call(..)) => {
            Some(AttrTarget::Handler("resize"))
        }
        // Lists suppress markers by default. This reset has no style rows to write.
        (Some(ValueAdmission::ListMarker), Expr::Str(v, _))
            if v.trim().eq_ignore_ascii_case("none") =>
        {
            Some(AttrTarget::Styles(&[]))
        }
        // A list of rows of its author's own drawing (`grouped::style`, `cells::rows`) takes
        // none of the platform's list look: CSS's `appearance: none` on its box.
        (Some(ValueAdmission::ListStyle), Expr::Str(v, _)) if v == "none" => {
            Some(AttrTarget::Styles(&[StyleId::Appearance]))
        }
        _ => attr(name),
    }
}

/// The style rows an attribute writes: its own, a shorthand's longhands,
/// none for a prop or a handler.
pub fn rows(a: &contract_syntax::Attr) -> Vec<StyleId> {
    match attr_valued(&a.name, &a.value) {
        Some(AttrTarget::Styles(ids)) => ids.to_vec(),
        Some(AttrTarget::Shorthand) => crate::shorthands::rows(&a.name).to_vec(),
        Some(AttrTarget::Flex) => vec![StyleId::FlexGrow, StyleId::FlexShrink, StyleId::FlexBasis],
        _ => Vec::new(),
    }
}
