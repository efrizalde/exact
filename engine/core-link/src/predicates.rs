//! Plan-level capability predicates shared across build tools and `exact-core-link` (`P9`).

use exact_plan::{BindingsRow, Plan, Value};

/// Whether `p` declares any `Image` node (`LLP 1224.000` D2).
pub fn plan_uses_images(p: &Plan) -> bool {
    p.nodes
        .iter()
        .any(|n| n.node_type == exact_kernel_style::generated::NodeType::Image as u8)
}

/// Whether `p` declares >= 2 `tab` routes and may mount a native root `role="tablist"`
/// without `appearance="none"` whose `role="tab"` children carry symbols or bundled PNGs
/// (`LLP 1059` / `LLP 1212` native `UITabBarController` projection).
///
/// Conservative for dynamic roles/sources and repeated `for`-generated tab templates so a
/// build never omits `TabBarHost.swift` when the engine projects `Table::TabBar`.
pub fn plan_uses_native_tab_bar(p: &Plan) -> bool {
    use exact_kernel_style::generated::{NodeType, PropId, StyleId};
    use exact_plan::BindingKind;
    if p.routes.iter().filter(|r| r.tab).nth(1).is_none() {
        return false;
    }
    let may_have_role = |n: &exact_plan::NodesRow, expected: &str| {
        n.bindings.iter().any(|id| {
            let b = p.binding(id);
            b.kind == BindingKind::Prop
                && b.id == PropId::AccessibilityRole as u16
                && match exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str) {
                    Some(s) => p.str(exact_plan::StrId(s)) == expected,
                    None => true,
                }
        })
    };
    let is_literal_appearance_none = |n: &exact_plan::NodesRow| {
        n.bindings.iter().any(|id| {
            let b = p.binding(id);
            b.kind == BindingKind::Style
                && b.id == StyleId::Appearance as u16
                && exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str)
                    .is_some_and(|s| p.str(exact_plan::StrId(s)) == "none")
        })
    };
    // A for inside an if has no direct node parent until the enclosing arm.
    let parent = |node: &exact_plan::NodesRow| {
        let mut arm = node.arm;
        let mut parent = node.parent;
        while parent.is_none() {
            let region = p.region(p.arm(arm?).region);
            parent = region.parent;
            arm = region.arm;
        }
        parent.map(|id| id.0 as usize)
    };
    let may_have_tab_image = |tab_idx: usize| {
        p.nodes.iter().any(|child| {
            parent(&child) == Some(tab_idx)
                && child.node_type == NodeType::Image as u8
                && child.bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == BindingKind::Prop
                        && b.id == PropId::ImageSource as u16
                        && match exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str) {
                            Some(s) => {
                                let src = p.str(exact_plan::StrId(s));
                                src.starts_with("symbol:")
                                    || exact_core_plan::native_tables::bundled_tab_icon(src)
                            }
                            None => true,
                        }
                })
        })
    };
    p.nodes.iter().enumerate().any(|(bar_idx, n)| {
        if !may_have_role(&n, "tablist") || is_literal_appearance_none(&n) {
            return false;
        }
        let mut sym_tabs = 0usize;
        let mut has_repeated_tab = false;
        for (idx, child) in p.nodes.iter().enumerate() {
            if parent(&child) == Some(bar_idx)
                && may_have_role(&child, "tab")
                && may_have_tab_image(idx)
            {
                sym_tabs += 1;
                if child.parent.is_none() && child.arm.is_some() {
                    has_repeated_tab = true;
                }
            }
        }
        sym_tabs >= 2 || (has_repeated_tab && sym_tabs >= 1)
    })
}

/// Whether `p` declares any active `backgroundMaterial`, `glassGroup`, `glassInteractive`,
/// `-exact-glass-tint`, or `buttonStyle` binding (`LLP 1053.000`, `LLP 1069.011`).
pub fn plan_uses_material(p: &Plan) -> bool {
    use exact_kernel_style::generated::{PropId, StyleId};
    use exact_plan::BindingKind;
    let is_active_material = |name: &str| exact_kernel_style::generated::material(name).is_some();
    let is_active_button_style =
        |name: &str| exact_kernel_style::generated::button_style(name).is_some();
    let is_active_glass_tint = |text: &str| {
        let t = text.trim();
        !t.is_empty()
            && !t.eq_ignore_ascii_case("none")
            && !t.eq_ignore_ascii_case("unset")
            && !t.eq_ignore_ascii_case("initial")
    };
    let is_literal_none = |b: &exact_plan::BindingsRow| {
        p.code(b.expr)
            == [
                exact_plan::Opcode::None as u8,
                exact_plan::Opcode::Return as u8,
            ]
    };
    let word_binding_active = |b: &exact_plan::BindingsRow, pred: fn(&str) -> bool| -> bool {
        if is_literal_none(b) {
            return false;
        }
        if let Some(val) = exact_core_plan::literal_value(p, b) {
            return val.as_str().is_some_and(pred);
        }
        let mut active = false;
        let closed = exact_core_plan::closed_words(p, b, |w| active |= pred(w));
        !closed || active
    };
    p.bindings.iter().any(|b| match b.kind {
        BindingKind::Prop => match PropId::from_wire(b.id) {
            Some(PropId::BackgroundMaterial) => word_binding_active(&b, is_active_material),
            Some(PropId::GlassGroup) => {
                if is_literal_none(&b) {
                    false
                } else {
                    match exact_core_plan::literal_value(p, &b) {
                        Some(Value::Number(n)) => n.is_finite(),
                        Some(_) => false,
                        None => true,
                    }
                }
            }
            Some(PropId::GlassInteractive) => {
                if is_literal_none(&b) {
                    false
                } else {
                    match exact_core_plan::literal_value(p, &b) {
                        Some(Value::Bool(v)) => v,
                        Some(_) => false,
                        None => true,
                    }
                }
            }
            Some(PropId::ButtonStyle) => word_binding_active(&b, is_active_button_style),
            _ => false,
        },
        BindingKind::Style => {
            b.id == StyleId::ControlSize as u16
                || b.id == StyleId::GlassTint as u16
                    && word_binding_active(&b, is_active_glass_tint)
        }
    })
}

/// A list seek also needs the native scroll view to reveal the mounted row.
pub fn plan_uses_element_scroll(p: &Plan) -> bool {
    exact_core_plan::any_command(p, |name, n| {
        matches!((name, n), ("scrollIntoView", 4 | 7) | ("scrollBy", 3))
    })
}

/// UIKit can install field commands independently of app appearance.
pub fn plan_uses_field_commands(p: &Plan) -> bool {
    exact_core_plan::any_command(p, |name, _| matches!(name, "focus" | "blur"))
}

fn window_command(name: &str, argc: u64) -> bool {
    exact_core_plan::appkit_command(name) || (name == "focus" && argc == 0)
}

/// Only a bare focus() brings a window forward. Named focus targets a field.
pub fn plan_uses_window_commands(p: &Plan) -> bool {
    exact_core_plan::any_command(p, window_command)
}

/// Host commands share one ordered drain (LLP 1258.001 D3).
pub fn plan_uses_host_commands(p: &Plan) -> bool {
    exact_core_plan::any_command(p, |name, argc| {
        matches!(name, "setScheme" | "focus" | "blur" | "selectText") || window_command(name, argc)
    })
}

/// Whether `p` invokes `setScheme(...)`.
pub fn plan_uses_set_scheme(p: &Plan) -> bool {
    exact_core_plan::any_command(p, |name, _| name == "setScheme")
}

/// Whether `p` invokes `openWindow(...)`.
pub fn plan_uses_open_window(p: &Plan) -> bool {
    exact_core_plan::any_command(p, |name, _| name == "openWindow")
}

/// Whether `p` declares any `color-scheme` binding (`Table::ColourScope` scheme override).
pub fn plan_uses_color_scheme(p: &Plan) -> bool {
    let color_scheme = exact_kernel_style::StyleId::ColorScheme as u16;
    p.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Style && b.id == color_scheme)
}

/// Whether `p` declares any `accent-color` binding (`Table::ColourScope` accent override).
pub fn plan_uses_accent_color(p: &Plan) -> bool {
    let accent_color = exact_kernel_style::StyleId::AccentColor as u16;
    p.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Style && b.id == accent_color)
}

/// Whether a literal-colour link can paint a background or border in a role the platform
/// draws in the accent (`PaintValue::Accent`), which UIKit follows with the tint of the
/// view. A value read after the link counts.
pub fn plan_paints_accent(p: &Plan) -> bool {
    use exact_core_plan::paint::{field, PaintField, PaintValue};
    use exact_core_plan::Declaration;
    let plain = |b: &BindingsRow, v: &Value| {
        !matches!(
            crate::style::parse_with_roles(p, b, v, false),
            Some(Declaration::Paint(op)) if matches!(op.value, PaintValue::Accent(_))
        )
    };
    p.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && exact_kernel_style::StyleId::from_bit(b.id.into())
                .and_then(|id| field(id.name()))
                .is_some_and(|f| matches!(f, PaintField::Background | PaintField::Border(_)))
            && !all_closed(p, &b, &plain)
    })
}

fn each_expanded(p: &Plan, b: &BindingsRow, value: &Value, check: impl Fn(&Value) -> bool) -> bool {
    use exact_kernel_style::style::metrics;
    if !b.written && value.as_str().and_then(metrics::named).is_some() {
        return crate::METRIC_COLUMNS.iter().all(|&column| {
            crate::style::in_column(p, b, value, column)
                .as_ref()
                .is_some_and(&check)
        });
    }
    check(value)
}

fn all_closed(p: &Plan, b: &BindingsRow, check: &dyn Fn(&BindingsRow, &Value) -> bool) -> bool {
    exact_core_plan::binding_closed_values(p, b, |v| {
        each_expanded(p, b, &v, |ev| check(b, ev)).then_some(())
    })
    .is_some()
}

/// An unresolved border style can draw a pattern after the initial paint.
pub fn plan_uses_border_patterns(p: &Plan) -> bool {
    use exact_core::style_ir::StyleValue;
    use exact_core_plan::Declaration;
    use exact_kernel_style::StyleId::*;
    use exact_scene::KernelBorderStyle as Style;

    let plain = |b: &BindingsRow, v: &Value| {
        if matches!(v, Value::Option(None)) {
            return true;
        }
        match crate::style::parse(p, b, v) {
            Some(Declaration::Clear) => true,
            Some(Declaration::Set(StyleValue::Keyword(k))) => matches!(
                Style::of(k.into()),
                Some(Style::None | Style::Hidden | Style::Solid | Style::Inset)
            ),
            _ => false,
        }
    };
    p.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && matches!(
                exact_kernel_style::StyleId::from_bit(b.id.into()),
                Some(BorderStyleTop | BorderStyleRight | BorderStyleBottom | BorderStyleLeft)
            )
            && !all_closed(p, &b, &plain)
    })
}

/// Whether `p` can emit `Table::ColourRoles` or `ColourScope.accent` at runtime (`P9`, `P13`).
///
/// Delegates declaration parsing to [`crate::style::parse_with_roles`] (`P11`) and enumerates
/// closed binding outcomes through [`exact_core_plan::binding_closed_values`]. Returns `false`
/// for `apps/hello` and apps using only fixed/literal colours so they carry zero dynamic-colour
/// host bytes, failing closed (`true`) on open/non-literal colour expressions, metric roles,
/// sliced or role-bound theme tokens, and drawn border sides without a provably literal colour.
pub fn plan_uses_colour_roles(p: &Plan) -> bool {
    use crate::style::{parse_with_roles, parse_with_roles_and_themes};
    use exact_core::style_ir::StyleValue;
    use exact_core_plan::paint::{PaintField, PaintValue};
    use exact_core_plan::Declaration;
    use exact_kernel_style::StyleId;
    use exact_plan::BindingKind;

    if plan_uses_accent_color(p) {
        return true;
    }
    let theme_needs_role = |raw: &str| -> bool {
        let trimmed = raw.trim();
        p.theme.iter().any(|row| {
            let role = p.str(row.role);
            let matches_row = p.str(row.name).eq_ignore_ascii_case(trimmed)
                || (!role.is_empty() && role.eq_ignore_ascii_case(trimmed));
            matches_row
                && (row.slices.len != 0
                    || !role.is_empty()
                    || exact_core_plan::theme_fixed_literal(p, trimmed).is_none())
        })
    };
    let parse_checked = |b: &exact_plan::BindingsRow, v: &Value| -> Option<Declaration> {
        if v.as_str().is_some_and(theme_needs_role) {
            return None;
        }
        let (decl, read) = parse_with_roles_and_themes(p, b, v, true)?;
        if read.iter().any(|name| theme_needs_role(name)) {
            return None;
        }
        Some(decl)
    };
    let non_border_value_role_free = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return true;
        }
        match parse_checked(b, v) {
            Some(Declaration::Clear) => true,
            Some(Declaration::Set(StyleValue::Color(_) | StyleValue::ColorPair(_))) => true,
            Some(Declaration::Paint(op)) => matches!(
                (op.field, op.value),
                (_, PaintValue::Pair(_) | PaintValue::None)
                    | (PaintField::Fill | PaintField::Stroke, PaintValue::Current)
            ),
            _ => false,
        }
    };
    let border_color_value_literal = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return false;
        }
        matches!(
            parse_checked(b, v),
            Some(Declaration::Paint(op)) if matches!(op.value, PaintValue::Pair(_))
        )
    };
    let text_color_value_literal = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return false;
        }
        matches!(
            parse_checked(b, v),
            Some(Declaration::Set(
                StyleValue::Color(_) | StyleValue::ColorPair(_)
            ))
        )
    };
    let border_color_value_role_free = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return true;
        }
        match parse_checked(b, v) {
            Some(Declaration::Clear) => true,
            Some(Declaration::Paint(op)) => matches!(
                op.value,
                PaintValue::Pair(_) | PaintValue::None | PaintValue::Current
            ),
            _ => false,
        }
    };
    let border_color_value_literal_or_current = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return true;
        }
        match parse_checked(b, v) {
            Some(Declaration::Clear) => true,
            Some(Declaration::Paint(op)) => {
                matches!(op.value, PaintValue::Pair(_) | PaintValue::Current)
            }
            _ => false,
        }
    };
    let border_style_value_silent = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        if matches!(v, Value::Option(None)) {
            return true;
        }
        matches!(
            parse_with_roles(p, b, v, true),
            Some(Declaration::Clear) | Some(Declaration::Set(StyleValue::Keyword(0 | 1)))
        )
    };
    let border_style_value_inset = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        matches!(
            parse_with_roles(p, b, v, true),
            Some(Declaration::Set(StyleValue::Keyword(3)))
        )
    };
    // `BoxStyle::inspect` + `ComputedStyle::apply_box` write `border_width` only for static
    // literal `StyleValue::Factor(bits)` (never computed bindings or `0rem`/`0em`/`0%`, which leave
    // the default 3.0 width intact in `eligibility::tree_gaps`).
    let border_width_literal_zero = |b: &exact_plan::BindingsRow| -> bool {
        exact_core_plan::binding_literal_value(p, b).is_some_and(|v| {
            !matches!(v, Value::Option(None))
                && matches!(
                    parse_checked(b, &v),
                    Some(Declaration::Set(StyleValue::Factor(bits))) if f32::from_bits(bits) == 0.0
                )
        })
    };
    // `parse_checked` enforces both role/platform refusal (`allow_roles = true` rejects shadow
    // colour roles in `core-link::style`) and `theme_needs_role` for sliced or role-overridden
    // theme tokens.
    let box_shadow_role_free = |b: &exact_plan::BindingsRow, v: &Value| -> bool {
        matches!(v, Value::Option(None)) || parse_checked(b, v).is_some()
    };

    for b in p.bindings.iter() {
        if b.kind != BindingKind::Style {
            continue;
        }
        let Some(sid) = StyleId::from_bit(u32::from(b.id)) else {
            continue;
        };
        if matches!(
            sid,
            StyleId::BackgroundColor
                | StyleId::TextColor
                | StyleId::TintColor
                | StyleId::Fill
                | StyleId::Stroke
        ) && !all_closed(p, &b, &non_border_value_role_free)
        {
            return true;
        }
        if sid == StyleId::BoxShadow && !all_closed(p, &b, &box_shadow_role_free) {
            return true;
        }
    }

    // Evaluate each border side's effective style, width, and colour together (`ComputedStyle::painted_border`).
    // A side with zero width or `none`/`hidden` style never emits a border role; an `inset` side without a
    // role colour uses fixed `INSET_SHADES`; a side using `currentColor` (or omitted colour) on a node with
    // a provably fixed literal `color` uses that literal ink; any other drawn side without a provably literal
    // colour falls back to `ColourRole::CanvasText`.
    for node in p.nodes.iter() {
        let mut style_can_draw = [false; 4];
        let mut style_always_inset = [false; 4];
        let mut width_can_draw = [true; 4];
        let mut color_always_literal = [false; 4];
        let mut color_literal_or_current = [true; 4];
        let mut color_role_free = [true; 4];
        let mut text_always_literal = false;
        for bid in node.bindings.iter() {
            let b = p.binding(bid);
            if b.kind != BindingKind::Style {
                continue;
            }
            let Some(sid) = StyleId::from_bit(u32::from(b.id)) else {
                continue;
            };
            let set_style =
                |side: usize, can_draw: &mut [bool; 4], always_inset: &mut [bool; 4]| {
                    can_draw[side] = !all_closed(p, &b, &border_style_value_silent);
                    // `eligibility::tree_gaps` (`!role_paint`) recognizes `inset` only from static
                    // literal border-style bindings (`BoxStyle::inspect`).
                    always_inset[side] = exact_core_plan::binding_literal_value(p, &b)
                        .is_some_and(|v| border_style_value_inset(&b, &v));
                };
            let set_color = |side: usize,
                             always_lit: &mut [bool; 4],
                             lit_or_cur: &mut [bool; 4],
                             role_free: &mut [bool; 4]| {
                // Match `core-plan`'s `fixed_border_colours` proof (`static literal` or
                // `closed_values` with >= 2 distinct arms) alongside `binding_closed_values` so
                // `plan_uses_colour_roles == false` implies literal-colour admission succeeds.
                let admitted_fixed =
                    exact_core_plan::binding_literal_value(p, &b).is_some_and(|v| {
                        each_expanded(p, &b, &v, |ev| border_color_value_literal(&b, ev))
                    }) || exact_core_plan::closed_values(p, &b, |v| {
                        each_expanded(p, &b, &v, |ev| border_color_value_literal(&b, ev))
                            .then_some(())
                    })
                    .is_some();
                always_lit[side] = admitted_fixed && all_closed(p, &b, &border_color_value_literal);
                lit_or_cur[side] = all_closed(p, &b, &border_color_value_literal_or_current);
                role_free[side] = all_closed(p, &b, &border_color_value_role_free);
            };
            match sid {
                StyleId::TextColor => {
                    // `BoxStyle::inspect` sets `literal_colour = Some(true)` only for static
                    // literal `color` bindings, never computed expressions.
                    text_always_literal = exact_core_plan::binding_literal_value(p, &b)
                        .is_some_and(|v| {
                            each_expanded(p, &b, &v, |ev| text_color_value_literal(&b, ev))
                        });
                }
                StyleId::BorderStyleTop => {
                    set_style(0, &mut style_can_draw, &mut style_always_inset)
                }
                StyleId::BorderStyleRight => {
                    set_style(1, &mut style_can_draw, &mut style_always_inset)
                }
                StyleId::BorderStyleBottom => {
                    set_style(2, &mut style_can_draw, &mut style_always_inset)
                }
                StyleId::BorderStyleLeft => {
                    set_style(3, &mut style_can_draw, &mut style_always_inset)
                }
                StyleId::BorderWidthTop => {
                    width_can_draw[0] = !border_width_literal_zero(&b);
                }
                StyleId::BorderWidthRight => {
                    width_can_draw[1] = !border_width_literal_zero(&b);
                }
                StyleId::BorderWidthBottom => {
                    width_can_draw[2] = !border_width_literal_zero(&b);
                }
                StyleId::BorderWidthLeft => {
                    width_can_draw[3] = !border_width_literal_zero(&b);
                }
                StyleId::BorderColorTop => set_color(
                    0,
                    &mut color_always_literal,
                    &mut color_literal_or_current,
                    &mut color_role_free,
                ),
                StyleId::BorderColorRight => set_color(
                    1,
                    &mut color_always_literal,
                    &mut color_literal_or_current,
                    &mut color_role_free,
                ),
                StyleId::BorderColorBottom => set_color(
                    2,
                    &mut color_always_literal,
                    &mut color_literal_or_current,
                    &mut color_role_free,
                ),
                StyleId::BorderColorLeft => set_color(
                    3,
                    &mut color_always_literal,
                    &mut color_literal_or_current,
                    &mut color_role_free,
                ),
                _ => {}
            }
        }
        for side in 0..4 {
            if style_can_draw[side] && width_can_draw[side] {
                let safe = if style_always_inset[side] {
                    color_role_free[side]
                } else {
                    color_always_literal[side]
                        || (text_always_literal && color_literal_or_current[side])
                };
                if !safe {
                    return true;
                }
            }
        }
    }
    false
}

/// Whether `p` declares any `<dialog>`, `role="alertdialog"`, `popover`, `commandfor`,
/// `popovertarget`, or imperative `showModal`/`close` dialog commands (`P9`, `P11`).
pub fn plan_uses_dialogs(p: &Plan) -> bool {
    exact_core_plan::dialog_commands_required(p) || exact_core_plan::needs_dialogs(p)
}

/// Whether `p` declares any `Video` node (excluding `<audio>`, which carries `SemanticTag = "audio"`).
pub fn plan_uses_video(p: &Plan) -> bool {
    let video_type = exact_kernel_style::generated::NodeType::Video as u8;
    let semantic_tag = exact_kernel_style::generated::PropId::SemanticTag as u16;
    p.nodes.iter().any(|n| {
        if n.node_type != video_type {
            return false;
        }
        let is_audio = n.bindings.iter().any(|id| {
            let b = p.binding(id);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == semantic_tag
                && exact_core_plan::direct(p.code(b.expr), exact_plan::Opcode::Str)
                    .is_some_and(|s| p.str(exact_plan::StrId(s)) == "audio")
        });
        !is_audio
    })
}

/// Whether `p` declares any `NativeView` node (app-owned or package-owned custom view).
pub fn plan_uses_native_views(p: &Plan) -> bool {
    let native_view = exact_kernel_style::generated::NodeType::NativeView as u8;
    p.nodes.iter().any(|n| n.node_type == native_view)
}

/// A text node can own inline runs directly or through a dynamic child site.
pub fn plan_uses_paragraphs(p: &Plan) -> bool {
    p.nodes
        .iter()
        .filter_map(|node| node.parent)
        .chain(p.regions.iter().filter_map(|region| region.parent))
        .chain(p.component_uses.iter().filter_map(|u| u.parent))
        .chain(p.component_slots.iter().filter_map(|slot| slot.parent))
        .any(|id| p.node(id).node_type == exact_kernel_style::generated::NodeType::Text as u8)
}

/// Whether `p` declares any inline `<svg>` vector node (`vectors.bin`).
pub fn plan_uses_vectors(p: &Plan) -> bool {
    let svg = exact_kernel_style::generated::NodeType::Svg as u8;
    p.nodes.iter().any(|n| n.node_type == svg)
}

/// Whether `p` declares any `href` property binding that can resolve to an external URL
/// (matching `core-engine` `publication.rs`: non-empty and not a single-leading-slash app path).
pub fn plan_uses_hrefs(p: &Plan) -> bool {
    let href = exact_kernel_style::generated::PropId::Href as u16;
    p.bindings.iter().any(|b| {
        if b.kind != exact_plan::BindingKind::Prop || b.id != href {
            return false;
        }
        let mut may_be_external = false;
        let closed = exact_core_plan::closed_words(p, &b, |val| {
            if !val.is_empty() && (!val.starts_with('/') || val.starts_with("//")) {
                may_be_external = true;
            }
        });
        !closed || may_be_external
    })
}

/// The only member of a constant gesture dataset. Conditional values and
/// additional properties require a host that can rebind the whole program.
pub fn literal_gesture<'a>(p: &'a Plan, b: &exact_plan::BindingsRow) -> Option<&'a str> {
    use exact_plan::Opcode;
    let mut ops = exact_plan::bytecode::instructions(p.read_code(p.code(b.expr)).0);
    let key = ops.next()?.ok()?;
    let value = ops.next()?.ok()?;
    let build = ops.next()?.ok()?;
    if key.op != Opcode::Str
        || value.op != Opcode::Str
        || build.op != Opcode::NativeProps
        || build.args[0] != 1
        || ops.next()?.ok()?.op != Opcode::Return
        || ops.next().is_some()
        || p.strings.get(usize::try_from(key.args[0]).ok()?)? != "exact-gesture"
    {
        return None;
    }
    let text = p.strings.get(usize::try_from(value.args[0]).ok()?)?;
    (!text.trim().is_empty()).then_some(text)
}

/// Whether `p` declares any non-`"none"` `translate` binding on a node not guaranteed to be
/// gesture-owned (`PropId::Dataset` unconditionally setting only `"exact-gesture"`).
///
/// Mirrors `core-engine` `publication.rs`: gesture-owned nodes do not project into `Table::Transform`.
pub fn plan_uses_standalone_translate(p: &Plan) -> bool {
    use exact_kernel_style::StyleId;
    let tx = StyleId::Translate as u16;
    let tx_pct = StyleId::TranslatePercent as u16;
    let tx_z = StyleId::TranslateZ as u16;
    let dataset = exact_kernel_style::generated::PropId::Dataset as u16;
    let none_code = [
        exact_plan::Opcode::None as u8,
        exact_plan::Opcode::Return as u8,
    ];
    p.nodes.iter().any(|node| {
        let has_gesture = node
            .bindings
            .iter()
            .map(|bid| p.binding(bid))
            .filter(|b| b.kind == exact_plan::BindingKind::Prop && b.id == dataset)
            .last()
            .is_some_and(|b| literal_gesture(p, &b).is_some());
        if has_gesture {
            return false;
        }
        node.bindings.iter().any(|bid| {
            let b = p.binding(bid);
            if b.kind != exact_plan::BindingKind::Style
                || (b.id != tx && b.id != tx_pct && b.id != tx_z)
            {
                return false;
            }
            if p.code(b.expr) == none_code {
                return false;
            }
            if let Some(val) = exact_core_plan::literal_value(p, &b) {
                if matches!(val, exact_plan::Value::Option(None)) {
                    return false;
                }
                if let Some(text) = val.as_str() {
                    let t = text.trim();
                    return !t.is_empty()
                        && !t.eq_ignore_ascii_case("none")
                        && !t.eq_ignore_ascii_case("unset")
                        && !t.eq_ignore_ascii_case("initial");
                }
                return true;
            }
            true
        })
    })
}

/// Select the Android transform table when a painted node reads a translation or planar angle.
pub fn plan_uses_android_transforms(plan: &Plan) -> bool {
    plan_uses_standalone_translate(plan)
        || plan.bindings.iter().any(|b| {
            exact_core_plan::presentation::planar_rotation(plan, &b)
                .is_some_and(|angle| angle % 360. != 0.)
        })
}

/// Whether `p` declares any active `-exact-scroll-edge-effect` binding (`LLP 1172.002` E7, `P9` opt-in).
pub fn plan_uses_scroll_edge(p: &Plan) -> bool {
    use exact_kernel_style::generated::{SafeAreaEdges, ScrollEdgeEffect, StyleId};
    p.bindings.iter().any(|b| {
        let hidden = b.id == StyleId::ScrollEdgeEffectHidden as u16;
        if b.kind != exact_plan::BindingKind::Style
            || (!hidden && b.id != StyleId::ScrollEdgeEffect as u16)
        {
            return false;
        }
        let active = |word: &str| {
            if hidden {
                SafeAreaEdges::bits(word).is_some_and(|bits| bits != 0)
            } else {
                ScrollEdgeEffect::parse_style(word).is_some_and(|code| code != 0)
            }
        };
        if let Some(value) = exact_core_plan::literal_value(p, &b) {
            return value.as_str().is_some_and(active);
        }
        let mut any = false;
        !exact_core_plan::closed_words(p, &b, |w| any |= active(w)) || any
    })
}

/// Whether `p` declares pull-to-refresh (`refresh=` handler or `refreshing=` prop)
/// on any `<scroll>` (`ScrollView`) or `<list>` (`List`) node (`P9`).
pub fn plan_uses_refresh(p: &Plan) -> bool {
    refresh_sites(p).next().is_some()
}

pub fn refresh_sites(p: &Plan) -> impl Iterator<Item = exact_core_plan::AdmissionSite> + '_ {
    use exact_core_plan::AdmissionSite;
    p.nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| exact_core_plan::is_refresh_owner(node.node_type))
        .flat_map(move |(index, node)| {
            let owner = exact_plan::NodesId(index as u32);
            let handlers = node
                .handlers
                .iter()
                .filter(move |id| p.handler(*id).event == exact_plan::EventKind::Refresh)
                .map(move |id| AdmissionSite::Handler(owner, id));
            let bindings = node
                .bindings
                .iter()
                .filter(move |id| exact_core_plan::native_tables::binding_is_refreshing(p, *id))
                .map(move |id| AdmissionSite::NodeBinding(owner, id));
            handlers.chain(bindings)
        })
}
