//! Finite style alternatives for the live template and their build-time declarations.
use crate::{
    census::Census,
    expr::Scope,
    mode::{self, Ink, Tuples},
    plan::Plan,
    resource::{quote, shadow_binding},
};
use exact_kernel_style::{StyleId, StyleMask};
use exact_plan::{BindingsId, BindingsRow};
use std::collections::BTreeMap;

pub(crate) fn live_choice(plan: &Plan, b: &BindingsRow) -> bool {
    b.kind == exact_plan::BindingKind::Style
        && match StyleId::from_bit(b.id.into()) {
            Some(StyleId::PressColor | StyleId::PressBackgroundColor | StyleId::PressCursor) => {
                crate::expr::constant(plan, b.expr, &Scope::default()).is_none()
            }
            Some(StyleId::Filter | StyleId::BackgroundColor) => {
                crate::active::depends(plan, b.expr)
            }
            Some(
                StyleId::BoxShadow | StyleId::Animation | StyleId::ClipPath | StyleId::PressHaptic,
            ) => crate::active::reads_state(plan, b.expr),
            _ => false,
        }
}

pub(crate) fn margin(id: StyleId) -> bool {
    use StyleId::*;
    matches!(id, MarginTop | MarginRight | MarginBottom | MarginLeft)
}

pub(crate) fn numeric(b: &BindingsRow) -> Option<StyleId> {
    use StyleId::*;
    let id = StyleId::from_bit(b.id.into())?;
    matches!(
        id,
        Left | Right
            | Top
            | Bottom
            | Width
            | Height
            | MinWidth
            | MinHeight
            | MaxWidth
            | MaxHeight
            | FlexBasis
            | FlexGrow
            | FlexShrink
            | Order
            | Rotate
            | FontSize
            | ColumnGap
            | RowGap
            | BorderRadiusTopLeft
            | BorderRadiusTopRight
            | BorderRadiusBottomLeft
            | BorderRadiusBottomRight
            | Scale
            | Translate
            | GridTemplateColumns
            | GridTemplateRows
    )
    .then_some(id)
}

#[derive(Default)]
pub(crate) struct Parts {
    pub static_css: Vec<String>,
    pub live_css: Vec<(u16, String)>,
    pub declared: StyleMask,
    pub tokens: BTreeMap<&'static str, String>,
    pub link_ink: Option<String>,
    pub paint_parts: Vec<(usize, usize)>,
}

pub(crate) struct Site<'a> {
    pub scope: &'a Scope,
    pub tuples: &'a Tuples,
    pub tag: &'a str,
    pub ink: &'a str,
    pub demand: &'a Ink,
    pub node_site: usize,
    pub shaped: bool,
    pub declares_defaults: bool,
    pub omitted_color: bool,
    pub root_background: bool,
    pub document_root: bool,
}

impl Site<'_> {
    pub(crate) fn binding(
        &self,
        plan: &Plan,
        id: BindingsId,
        b: &BindingsRow,
        census: &mut Census,
        parts: &mut Parts,
        attrs: &mut Vec<String>,
    ) -> Result<(), String> {
        let Self {
            scope,
            tuples,
            tag,
            ink,
            demand,
            node_site,
            shaped,
            declares_defaults,
            omitted_color,
            root_background,
            document_root,
        } = *self;
        let Parts {
            static_css: styles,
            live_css: live_styles,
            declared,
            tokens,
            link_ink,
            paint_parts,
        } = parts;
        let site = format!("binding:{}", id.0);
        let style = StyleId::from_bit(b.id.into()).expect("validated style");
        if crate::mode::pin(b) || style == StyleId::RotateAxis {
            return Ok(());
        }
        if let Some((selector, property)) = crate::projection::styles::part(style) {
            if live_choice(plan, b) {
                let paint = BindingsRow {
                    id: property as u16,
                    ..*b
                };
                let attr = format!("data-exact-press-{}", b.id);
                let mut choices = scope.clone();
                choices.optional_style = true;
                let (value, _) = crate::expr::finite(plan, b.expr, &choices, &mut |value| {
                    if matches!(value, exact_plan::Value::Option(None)) {
                        return Ok("null".into());
                    }
                    let (css, _) = mode::leaf(plan, &paint, value, tuples, census)?;
                    census.paired_paint |= css.paired;
                    let key = crate::chunk_api::digest(css.text.as_bytes());
                    let choice = format!(r#"[{attr}="{key}"]"#);
                    let rule = crate::projection::styles::state_paint(
                        plan, node_site, paint.id, &choice, selector, &css.text,
                    );
                    let rules = census.control_paint.entry(node_site).or_default();
                    if !rules.contains(&rule) {
                        rules.push_str(&rule);
                    }
                    Ok(quote(&key))
                })?;
                let value = crate::bindings::value(plan, b.expr, scope, id, value, census)?;
                attrs.push(format!("'{attr}':{value}"));
            }
            return Ok(());
        }
        if !crate::projection::nodes::keep_style(tag, b.id, b.written) {
            return Ok(());
        }
        if tag == "pattern" && crate::projection::styles::pattern_length(style) {
            let row = style;
            let mut length_scope = scope.clone();
            length_scope.svg_length = Some(row);
            let name = crate::projection::styles::css_name(row);
            let (length, _) = crate::expr::finite(plan, b.expr, &length_scope, &mut |value| {
                let length = |tuple| {
                    let (style, _) = mode::read(plan, b, value, tuple)?;
                    if !style.mask.has(row) {
                        return Ok(String::from("0"));
                    }
                    crate::projection::styles::value(
                        &style,
                        row,
                        crate::projection::styles::Printer::Length,
                        plan,
                    )
                };
                let mut values = tuples.iter().copied().map(length);
                let first = values.next().expect("a style has a tuple")?;
                for other in values {
                    if other? != first {
                        return Err(format!(
                            "SVG pattern {name} needs the same tile length in each theme mode or an explicit state binding"
                        ));
                    }
                }
                Ok(quote(&first))
            })?;
            let length = if shaped {
                length
            } else {
                crate::bindings::value(plan, b.expr, scope, id, length, census)?
            };
            attrs.push(format!("{name}:{length}"));
            census.record(format!("binding {}", id.0), "script");
            return Ok(());
        }
        let translation = matches!(
            style,
            StyleId::Translate | StyleId::TranslatePercent | StyleId::TranslateZ
        );
        if translation && !plan.facts.motion.enabled() && style != StyleId::Translate {
            return Ok(());
        }
        if (!translation || plan.facts.motion.enabled())
            && !crate::projection::STYLES
                .iter()
                .any(|(s, ..)| *s as u16 == b.id)
        {
            if plan.facts.motion.enabled() {
                if let Some(css_expr) =
                    crate::motion::dynamic_style(plan, id, b, scope, shaped, census, &site)?
                {
                    live_styles.push((b.id, css_expr));
                    return Ok(());
                }
            }
            return Err(crate::projection::styles::unsupported(style));
        }
        if census.pointer.binding(id.0) {
            declared.set(style);
            return Ok(());
        }
        let link_color_fallback = |census: &mut Census,
                                   styles: &mut Vec<String>,
                                   link_ink: &mut Option<String>|
         -> Result<(), String> {
            let native = exact_plan::Value::str("LinkText");
            let (color, _) = mode::leaf(plan, b, &native, &[0].into(), census)?;
            let color = demand.color(plan, ink, color.text, None)?;
            let inherit = demand.color(plan, ink, "color:inherit;".into(), None)?;
            let value = census.expression(plan, b.expr, scope, &site);
            let value = if shaped {
                value
            } else {
                crate::bindings::value(plan, b.expr, scope, id, value, census)?
            };
            let ink = format!(
                "((v)=>{{if(v==='inherit')return '{inherit}';if(v==='LinkText')return {};throw Error('A live routed link tint needs LinkText or inherit')}})({value})",
                quote(&color)
            );
            *link_ink = Some(ink.clone());
            styles.push(ink);
            census.record(format!("binding {}", id.0), "script");
            Ok(())
        };
        let is_link_color = crate::resource::link_color(plan, b, tag);
        if is_link_color && !b.written {
            return link_color_fallback(census, styles, link_ink);
        }
        let mut color_scope = scope.clone();
        color_scope.numeric_style = numeric(b);
        let length = crate::bindings::length(b);
        color_scope.string_choices = length || style == StyleId::BackgroundColor;
        color_scope.optional_style = true;
        color_scope.root_background = root_background && style == StyleId::BackgroundColor;
        let icon_tint =
            matches!(tag, "svg" | "img") && style == StyleId::TextColor && !demand.resets;
        color_scope.swatch =
            (!document_root && (style == StyleId::BackgroundColor || icon_tint)).then_some(style);
        let stops = if length {
            plan.facts
                .length_stops
                .get()
                .unwrap_or(&census.length_stops)
                .for_binding(plan, b.expr, color_scope.numeric_style.is_some())?
        } else {
            None
        };
        // Direct slot writers still need finite stops. Computed insets use
        // the same number and unit checks as computed dimensions.
        use StyleId::{PaddingBottom, PaddingLeft, PaddingRight, PaddingTop};
        if margin(style)
            || matches!(
                style,
                PaddingTop | PaddingRight | PaddingBottom | PaddingLeft
            )
        {
            color_scope.numeric_style = Some(style);
        }
        if plan.facts.motion.enabled()
            && matches!(
                style,
                StyleId::Rotate | StyleId::Scale | StyleId::Opacity | StyleId::Height
            )
            && crate::active::reads_state(plan, b.expr)
        {
            if let Some(css_expr) =
                crate::motion::dynamic_style(plan, id, b, scope, shaped, census, &site)?
            {
                live_styles.push((b.id, css_expr));
                return Ok(());
            }
        }
        let mut leaf = |value: &exact_plan::Value| {
            // A choice can carry its option on each arm. Only a present arm sets a style.
            let value = match value {
                exact_plan::Value::Option(None) => return Ok(quote("")),
                exact_plan::Value::Option(Some(payload)) => payload.as_ref(),
                value => value,
            };
            if style == StyleId::LetterSpacing && value.as_str() == Some("normal") {
                return Ok(quote("letter-spacing:normal;"));
            }
            if style == StyleId::Translate && !plan.facts.motion.enabled() {
                let planar = value
                    .as_str()
                    .is_some_and(|s| s.split_ascii_whitespace().count() <= 2);
                if !planar {
                    return Err("translate needs one or two lengths or percentages".into());
                }
            }
            let (css, themed) = crate::mode::leaf(plan, b, value, tuples, census)?;
            census.root_height |= document_root && css.root_height;
            census.paired_paint |=
                css.paired && (!shadow_binding(b) || census.mounted_shadows.contains(&node_site));
            if themed {
                tokens.insert(style.name(), value.text().to_string());
            }
            let css = if style == StyleId::TextColor {
                demand.color(plan, ink, css.text, themed.then_some((b, value)))?
            } else {
                css.text
            };
            Ok(quote(&css))
        };
        let css = if let Some(dyn_css) =
            crate::component_factories::dynamic_style(plan, b, scope, &mut leaf)?
        {
            dyn_css
        } else if let Some(value) = (style == StyleId::Transition)
            .then(|| crate::bindings::fixed_value(plan, b.expr))
            .flatten()
        {
            leaf(&value)?
        } else if let Some(stops) = stops {
            super::stops::print(plan, b.expr, &color_scope, &stops, &mut leaf)?
        } else {
            match crate::expr::finite(plan, b.expr, &color_scope, &mut leaf) {
                Ok((css, _)) => css,
                Err(_) if is_link_color => {
                    return link_color_fallback(census, styles, link_ink);
                }
                Err(err) => return Err(err),
            }
        };
        if declares_defaults {
            declared.set(style);
        }
        let literal = serde_json::from_str::<String>(&css).is_ok();
        if let Some(edit) = &mut census.shadow_edit {
            if shadow_binding(b) {
                edit.used = true;
                if !literal {
                    edit.alternatives.insert(id.0, css.clone());
                }
            }
        }
        if literal {
            if census.paint.is_some() && (omitted_color || crate::paint_edit::eligible(b)) {
                paint_parts.push((id.0 as usize, styles.len()));
            }
            styles.push(css);
        } else {
            live_styles.push((
                b.id,
                crate::bindings::value(plan, b.expr, scope, id, css, census)?,
            ));
        }
        Ok(())
    }
}
