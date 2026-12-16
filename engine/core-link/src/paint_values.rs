//! The binding bridge decides validity and the meaning of a paint literal. A paint
//! requiring an environment or a colour role has no fixed operand.
use super::super::paint::{press_opacity_active, press_scale_active, PaintField, PaintOp};
use exact_kernel_style::svg::filter::{FilterFn, FilterList};
use exact_kernel_style::{ColorValue, Dimension, RowValue, StyleId, StyleProps};
use exact_plan::{BindingsId, BindingsRow, Plan, Value};

const _: () = {
    assert!(exact_motion::MAX_ANIMATIONS == exact_scene::motion::MAX_ANIMS);
    assert!(exact_motion::MAX_KEYFRAMES == exact_scene::motion::MAX_STOPS);
};

fn foreground_blur_radius(filters: &FilterList) -> Option<f32> {
    match filters.0.as_slice() {
        [] => Some(0.),
        [FilterFn::Blur(radius)] if (0. ..=64.).contains(radius) => Some(*radius),
        _ => None,
    }
}

/// Bake both appearances once. The host only resolves the current appearance
/// and Core Animation interpolates the kernel's premultiplied ramp.
pub(super) fn gradient(
    image: &exact_kernel_style::gradient::BackgroundImage,
) -> Option<Option<super::super::paint::Gradient>> {
    use exact_kernel_style::gradient::{premultiplied_ramp, GradientKind, StopUnit};
    let g = match image.layers() {
        [] => return Some(None),
        [g] => g,
        _ => return None,
    };
    let GradientKind::Linear(direction) = g.kind else {
        return None;
    };
    let (axis, corner) = direction.axis();
    if g.repeating
        || !axis.iter().all(|v| v.is_finite())
        || g.stops.iter().any(|s| {
            s.unit != StopUnit::Percent
                || !(0.0..=100.).contains(&s.at)
                || !matches!(s.color, ColorValue::Fixed(_) | ColorValue::LightDark(..))
        })
    {
        return None;
    }
    let ramps = [false, true].map(|dark| {
        premultiplied_ramp(&g.resolved(dark))
            .into_iter()
            .map(|(pos, c)| [pos.to_bits(), c.0])
            .collect::<Box<[_]>>()
    });
    if ramps
        .iter()
        .any(|r| !(2..=exact_scene::GradientRamp::default().stops.len()).contains(&r.len()))
    {
        return None;
    }
    Some(Some(
        super::super::paint::LinearFill {
            axis: axis.map(f32::to_bits),
            corner,
            ramps,
        }
        .into(),
    ))
}

pub fn plan_uses_foreground_blur(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && b.id == StyleId::Filter as u16
            && super::super::binding_closed_values(plan, &b, |value| {
                let filters = FilterList::parse(value.as_str()?)?;
                (foreground_blur_radius(&filters) == Some(0.)).then_some(())
            })
            .is_none()
    })
}

/// Whether `p` declares any `box-shadow` binding whose value is not statically `"none"`.
pub fn plan_uses_box_shadow(p: &Plan) -> bool {
    uses_layers(p, StyleId::BoxShadow)
}

pub fn plan_uses_gradient(p: &Plan) -> bool {
    uses_layers(p, StyleId::BackgroundImage)
}

fn uses_layers(p: &Plan, style: StyleId) -> bool {
    p.bindings.iter().any(|b| {
        if b.kind != exact_plan::BindingKind::Style || b.id != style as u16 {
            return false;
        }
        if p.code(b.expr)
            == [
                exact_plan::Opcode::None as u8,
                exact_plan::Opcode::Return as u8,
            ]
        {
            return false;
        }
        if let Some(val) = super::super::literal_value(p, &b) {
            return val.as_str().is_some_and(|text| {
                let t = text.trim();
                !t.is_empty()
                    && !t.eq_ignore_ascii_case("none")
                    && !t.eq_ignore_ascii_case("unset")
                    && !t.eq_ignore_ascii_case("initial")
            });
        }
        true
    })
}

/// Whether `p` declares any `translate` (`Translate`, `TranslatePercent`, `TranslateZ`)
/// binding whose value is not statically `"none"`.
pub fn plan_uses_translate(p: &Plan) -> bool {
    let tx = StyleId::Translate as u16;
    let tx_pct = StyleId::TranslatePercent as u16;
    let tx_z = StyleId::TranslateZ as u16;
    p.bindings.iter().any(|b| {
        if b.kind != exact_plan::BindingKind::Style
            || (b.id != tx && b.id != tx_pct && b.id != tx_z)
        {
            return false;
        }
        if p.code(b.expr)
            == [
                exact_plan::Opcode::None as u8,
                exact_plan::Opcode::Return as u8,
            ]
        {
            return false;
        }
        if let Some(val) = super::super::literal_value(p, &b) {
            return val.as_str().is_some_and(|text| {
                let t = text.trim();
                !t.is_empty()
                    && !t.eq_ignore_ascii_case("none")
                    && !t.eq_ignore_ascii_case("unset")
                    && !t.eq_ignore_ascii_case("initial")
            });
        }
        true
    })
}

/// Whether `p` declares any tactile press-feedback style binding (`press_opacity`,
/// `press_opacity_to`, `press_scale`, `press_background_color`) whose value is not statically a no-op.
pub fn plan_uses_press_feedback(p: &Plan) -> bool {
    press_feedback_bindings(p).next().is_some()
}

pub fn press_feedback_bindings(p: &Plan) -> impl Iterator<Item = BindingsId> + '_ {
    let op = StyleId::PressOpacity as u16;
    let op_to = StyleId::PressOpacityTo as u16;
    let sc = StyleId::PressScale as u16;
    let bg = StyleId::PressBackgroundColor as u16;
    let bindings = p.bindings.iter().enumerate();
    let active = bindings.filter(move |(_, b)| {
        if b.kind != exact_plan::BindingKind::Style
            || (b.id != op && b.id != op_to && b.id != sc && b.id != bg)
        {
            return false;
        }
        if p.code(b.expr)
            == [
                exact_plan::Opcode::None as u8,
                exact_plan::Opcode::Return as u8,
            ]
        {
            return false;
        }
        if let Some(val) = super::super::literal_value(p, b) {
            if b.id == op || b.id == sc || b.id == op_to {
                let numeric = match &val {
                    Value::Number(n) => Some(*n),
                    _ => val.as_str().and_then(|s| s.trim().parse::<f64>().ok()),
                };
                if let Some(n) = numeric {
                    if !n.is_finite() {
                        return false;
                    }
                    let v = n as f32;
                    if !v.is_finite() {
                        return false;
                    }
                    if b.id == op {
                        return press_opacity_active(v);
                    }
                    if b.id == sc {
                        return press_scale_active(v);
                    }
                    return true;
                }
            }
            if let Some(text) = val.as_str() {
                let t = text.trim();
                return !t.is_empty()
                    && !t.eq_ignore_ascii_case("none")
                    && !t.eq_ignore_ascii_case("unset")
                    && !t.eq_ignore_ascii_case("initial");
            }
        }
        true
    });
    active.map(|(index, _)| BindingsId(index as u32))
}

/// Whether `p` declares any `animation` or `-exact-exit-animation` binding whose value is not
/// statically `"none"`.
pub fn plan_uses_animations(p: &Plan) -> bool {
    animation_bindings(p).next().is_some()
}

pub fn animation_bindings(p: &Plan) -> impl Iterator<Item = BindingsId> + '_ {
    let enter = StyleId::Animation as u16;
    let exit = StyleId::ExitAnimation as u16;
    let bindings = p.bindings.iter().enumerate();
    let active = bindings.filter(move |(_, b)| {
        if b.kind != exact_plan::BindingKind::Style || (b.id != enter && b.id != exit) {
            return false;
        }
        if p.code(b.expr)
            == [
                exact_plan::Opcode::None as u8,
                exact_plan::Opcode::Return as u8,
            ]
        {
            return false;
        }
        if let Some(val) = super::super::literal_value(p, b) {
            return val.as_str().is_some_and(|text| {
                let t = text.trim();
                !t.is_empty()
                    && !t.eq_ignore_ascii_case("none")
                    && !t.eq_ignore_ascii_case("unset")
                    && !t.eq_ignore_ascii_case("initial")
            });
        }
        true
    });
    active.map(|(index, _)| BindingsId(index as u32))
}

fn convert_easing(e: &exact_motion::Easing) -> Option<super::super::paint::AnimEasing> {
    use super::super::paint::AnimEasing;
    use exact_motion::Easing;
    match e {
        Easing::Linear => Some(AnimEasing::Linear),
        Easing::Ease => Some(AnimEasing::Ease),
        Easing::EaseIn => Some(AnimEasing::EaseIn),
        Easing::EaseOut => Some(AnimEasing::EaseOut),
        Easing::EaseInOut => Some(AnimEasing::EaseInOut),
        Easing::CubicBezier { x1, y1, x2, y2 } => {
            let pts = [*x1 as f32, *y1 as f32, *x2 as f32, *y2 as f32];
            (pts.iter().all(|v| v.is_finite())
                && (0.0..=1.0).contains(&pts[0])
                && (0.0..=1.0).contains(&pts[2]))
            .then(|| AnimEasing::CubicBezier(pts.map(f32::to_bits)))
        }
        Easing::Steps { .. } | Easing::PiecewiseLinear(_) => None,
    }
}

pub(super) fn parse_keyframe_anim(
    plan: &Plan,
    id: StyleId,
    value: &Value,
) -> Option<super::super::Declaration> {
    use super::super::paint::{AnimEntry, AnimList, AnimStop};
    use super::super::Declaration;
    use exact_motion::{Animations, Keyframes, Property};
    use std::borrow::Cow;

    let is_exit = id == StyleId::ExitAnimation;
    if matches!(value, Value::Option(None)) {
        return Some(Declaration::EmptyAnim(is_exit));
    }
    let text = value.as_str()?.trim();
    if text.is_empty()
        || text.eq_ignore_ascii_case("none")
        || text.eq_ignore_ascii_case("unset")
        || text.eq_ignore_ascii_case("initial")
    {
        return Some(Declaration::EmptyAnim(is_exit));
    }
    let parsed = Animations::parse(text).ok()?;
    if parsed.0.is_empty() {
        return Some(Declaration::EmptyAnim(is_exit));
    }
    if parsed.0.len() > exact_motion::MAX_ANIMATIONS {
        return None;
    }
    let mut entries = Vec::with_capacity(parsed.0.len());
    for mut anim in parsed.0 {
        if anim.name.len() > u16::MAX as usize {
            return None;
        }
        let row = plan
            .keyframes
            .iter()
            .rev()
            .find(|row| plan.str(row.name) == anim.name)?;
        let kf = Keyframes::parse(plan.str(row.css)).ok()?;
        if kf.0.len() > exact_motion::MAX_KEYFRAMES {
            return None;
        }
        anim.keyframes = kf;
        if is_exit && (anim.paused || !anim.end_time().is_finite()) {
            return None;
        }
        let direction = anim.direction as u8;
        let fill_mode = anim.fill as u8;
        if direction > 3 || fill_mode > 3 {
            return None;
        }
        if !anim.duration.is_finite() || anim.duration < 0.0 {
            return None;
        }
        let duration_ms = (anim.duration * 1000.0) as f32;
        if !duration_ms.is_finite() || duration_ms < 0.0 {
            return None;
        }
        if !anim.delay.is_finite() {
            return None;
        }
        let delay_ms = (anim.delay * 1000.0) as f32;
        if !delay_ms.is_finite() {
            return None;
        }
        let infinite = anim.iterations.is_infinite() && anim.iterations.is_sign_positive();
        let iterations = if infinite {
            0.0f32
        } else {
            if !anim.iterations.is_finite() || anim.iterations < 0.0 {
                return None;
            }
            let it = anim.iterations as f32;
            if !it.is_finite() || it < 0.0 {
                return None;
            }
            it
        };
        let easing = convert_easing(&anim.easing)?;
        let mut stops = Vec::with_capacity(anim.keyframes.0.len());
        let mut prev_offset = 0.0f32;
        for frame in anim.keyframes.0.iter() {
            if !frame.offset.is_finite() {
                return None;
            }
            let offset = frame.offset as f32;
            if !offset.is_finite() || !(0.0..=1.0).contains(&offset) || offset < prev_offset {
                return None;
            }
            prev_offset = offset;
            let stop_easing = match &frame.easing {
                None => None,
                Some(e) => Some(convert_easing(e)?),
            };
            let mut stop = AnimStop {
                offset: offset.to_bits(),
                easing: stop_easing,
                opacity: None,
                translate: None,
                scale: None,
                rotate: None,
                background: None,
            };
            for (prop, val) in &frame.values {
                match prop {
                    Property::Opacity => {
                        if !val.x.is_finite() {
                            return None;
                        }
                        let op = val.x as f32;
                        if !op.is_finite() {
                            return None;
                        }
                        stop.opacity = Some(op.clamp(0.0, 1.0).to_bits());
                    }
                    Property::Translate => {
                        let tr = [val.x as f32, val.y as f32, val.z as f32, val.w as f32];
                        if !tr.iter().all(|v| v.is_finite()) {
                            return None;
                        }
                        stop.translate = Some(tr.map(f32::to_bits));
                    }
                    Property::Scale => {
                        let sc = val.x as f32;
                        if !sc.is_finite() {
                            return None;
                        }
                        stop.scale = Some(sc.to_bits());
                    }
                    Property::Rotate => {
                        let rot = val.x as f32;
                        if !rot.is_finite() {
                            return None;
                        }
                        stop.rotate = Some(rot.to_bits());
                    }
                    Property::BackgroundColor => {
                        let light = u32::from_be_bytes(val.to_rgba8());
                        let dark = frame
                            .dark
                            .iter()
                            .find(|(p, _)| *p == Property::BackgroundColor)
                            .map_or(light, |(_, dv)| u32::from_be_bytes(dv.to_rgba8()));
                        stop.background = Some([light, dark]);
                    }
                    _ => return None,
                }
            }
            stops.push(stop);
        }
        entries.push(AnimEntry {
            name: Cow::Owned(anim.name),
            duration_ms: duration_ms.to_bits(),
            delay_ms: delay_ms.to_bits(),
            iterations: iterations.to_bits(),
            infinite,
            paused: anim.paused,
            direction,
            fill_mode,
            easing,
            stops: stops.into_boxed_slice(),
        });
    }
    Some(Declaration::KeyframeAnims(AnimList::new(
        entries.into_boxed_slice(),
        is_exit,
    )))
}

pub(crate) fn render_anim_list(list: &super::super::paint::AnimList) -> String {
    use super::super::paint::AnimEasing;
    use std::fmt::Write as _;
    let fmt_easing = |e: AnimEasing| -> String {
        match e {
            AnimEasing::Linear => "exact_core_plan::paint::AnimEasing::Linear".into(),
            AnimEasing::Ease => "exact_core_plan::paint::AnimEasing::Ease".into(),
            AnimEasing::EaseIn => "exact_core_plan::paint::AnimEasing::EaseIn".into(),
            AnimEasing::EaseOut => "exact_core_plan::paint::AnimEasing::EaseOut".into(),
            AnimEasing::EaseInOut => "exact_core_plan::paint::AnimEasing::EaseInOut".into(),
            AnimEasing::CubicBezier(pts) => {
                format!("exact_core_plan::paint::AnimEasing::CubicBezier({pts:?})")
            }
        }
    };
    let mut out = String::from("KeyframeAnims(exact_core_plan::paint::AnimList::new(Box::new([");
    for e in list.entries() {
        let _ = write!(
            out,
            "exact_core_plan::paint::AnimEntry {{ name: alloc::borrow::Cow::Borrowed({:?}), duration_ms: {}, delay_ms: {}, iterations: {}, infinite: {}, paused: {}, direction: {}, fill_mode: {}, easing: {}, stops: Box::new([",
            &*e.name,
            e.duration_ms,
            e.delay_ms,
            e.iterations,
            e.infinite,
            e.paused,
            e.direction,
            e.fill_mode,
            fmt_easing(e.easing),
        );
        for s in e.stops.iter() {
            let stop_easing = match s.easing {
                None => "None".to_owned(),
                Some(se) => format!("Some({})", fmt_easing(se)),
            };
            let _ = write!(
                out,
                "exact_core_plan::paint::AnimStop {{ offset: {}, easing: {stop_easing}, opacity: {:?}, translate: {:?}, scale: {:?}, rotate: {:?}, background: {:?} }},",
                s.offset, s.opacity, s.translate, s.scale, s.rotate, s.background,
            );
        }
        out.push_str("]) },");
    }
    let _ = write!(out, "]), {}))", list.is_exit());
    out
}

pub(super) fn parse(
    p: &Plan,
    b: &BindingsRow,
    k: StyleId,
    f: PaintField,
    v: &Value,
    allow_roles: bool,
) -> Option<PaintOp> {
    if matches!(f, PaintField::VectorMetric(_)) {
        return match super::super::parse_scalar_open(p, b, v)? {
            super::super::Declaration::Paint(op) => Some(op),
            _ => None,
        };
    }
    let mut patch = StyleProps::default();
    let resolved;
    let v = if let Some(s) = v
        .as_str()
        .and_then(|s| super::super::theme_fixed_literal(p, s))
    {
        resolved = Value::str(s);
        &resolved
    } else {
        v
    };
    if v.as_str().is_some_and(|s| {
        let s = s.trim().to_ascii_lowercase();
        (s.contains("-exact-")
            || s.contains("color(--")
            || exact_kernel_style::style::theme::names(&s))
            && exact_kernel_style::style::roles::role(&s).is_none()
    }) {
        return None;
    }
    super::set_binding_style(&mut patch, b, v, p).ok()?;
    if let Some((unit, n)) = patch.relative.get(k) {
        use exact_kernel_style::style::relative::Unit;
        let PaintField::Corner(i) = f else {
            return None;
        };
        if !n.is_finite() || n < 0. {
            return None;
        }
        return match unit {
            Unit::Em => Some(PaintOp::em(i, n.to_bits())),
            Unit::Rem => PaintOp::rem(i, n),
            _ => None,
        };
    }
    if !patch.mask.has(k) {
        return None;
    }
    if f == PaintField::Tint {
        use super::super::paint::Tint;
        let tint = match patch.tint_color {
            None => Tint::Current,
            Some(ColorValue::Fixed(c)) => Tint::Pair([c.0; 2]),
            Some(ColorValue::LightDark(l, d)) => Tint::Pair([l.0, d.0]),
            Some(ColorValue::Role(id)) if allow_roles => Tint::Role(id + 1),
            Some(ColorValue::Role(id)) => Tint::Pair(super::resolve_role_pair(p, id)?),
            Some(ColorValue::Platform(pid)) if !allow_roles => {
                match exact_kernel_style::style::roles::platform(pid)?.fallback {
                    ColorValue::Fixed(c) => Tint::Pair([c.0; 2]),
                    ColorValue::LightDark(l, d) => Tint::Pair([l.0, d.0]),
                    _ => return None,
                }
            }
            _ => return None,
        };
        return Some(PaintOp::tint(tint));
    }
    if matches!(f, PaintField::Fill | PaintField::Stroke) {
        use super::super::paint::VectorColor;
        use exact_kernel_style::svg::Paint as SvgPaint;
        let RowValue::Paint(svg) = patch.get(k) else {
            return None;
        };
        let vc = match svg {
            SvgPaint::None => VectorColor::None,
            SvgPaint::CurrentColor => VectorColor::Current,
            SvgPaint::Color(ColorValue::Fixed(c)) => VectorColor::Pair([c.0; 2]),
            SvgPaint::Color(ColorValue::LightDark(l, d)) => VectorColor::Pair([l.0, d.0]),
            SvgPaint::Color(ColorValue::Role(id)) if allow_roles => VectorColor::Role(*id + 1),
            SvgPaint::Color(ColorValue::Role(id)) => {
                VectorColor::Pair(super::resolve_role_pair(p, *id)?)
            }
            _ => return None,
        };
        return Some(if f == PaintField::Fill {
            PaintOp::fill(vc)
        } else {
            PaintOp::stroke(vc)
        });
    }
    if f == PaintField::ColorScheme {
        return Some(PaintOp::color_scheme(patch.color_scheme as u32));
    }
    if f == PaintField::AccentColor {
        use super::super::paint::ScopeColor;
        let accent = match patch.accent_color {
            None => ScopeColor::Auto,
            Some(ColorValue::Role(id)) if exact_kernel_style::style::roles::is_tint_role(id) => {
                ScopeColor::Inherit
            }
            Some(colour) => match colour.fallback() {
                ColorValue::Fixed(c) => ScopeColor::Pair([c.0; 2]),
                ColorValue::LightDark(l, d) => ScopeColor::Pair([l.0, d.0]),
                _ => return None,
            },
        };
        return Some(PaintOp::accent_color(accent));
    }
    if f == PaintField::CaretColor {
        let pair = match patch.caret_color {
            None => None,
            Some(ColorValue::Role(id)) => Some(super::resolve_role_pair(p, id)?),
            Some(colour) => Some(match colour.fallback() {
                ColorValue::Fixed(c) => [c.0; 2],
                ColorValue::LightDark(l, d) => [l.0, d.0],
                _ => return None,
            }),
        };
        return Some(PaintOp::caret_color(pair));
    }
    if f == PaintField::GlassTint {
        let pair = match patch.rare.glass_tint.fallback() {
            ColorValue::Fixed(c) => [c.0; 2],
            ColorValue::LightDark(l, d) => [l.0, d.0],
            _ => return None,
        };
        return Some(PaintOp::glass_tint(pair));
    }
    if f == PaintField::ScrollEdgeEffect {
        return Some(PaintOp::scroll_edge_effect(patch.scroll_edge_effect.into()));
    }
    if f == PaintField::ScrollEdgeHidden {
        return Some(PaintOp::scroll_edge_hidden(
            patch.scroll_edge_effect_hidden.into(),
        ));
    }
    if f == PaintField::Translate {
        return Some(PaintOp::translate([
            patch.translate.x.to_bits(),
            patch.translate.y.to_bits(),
        ]));
    }
    if f == PaintField::TranslatePercent {
        return Some(PaintOp::translate_percent([
            patch.translate_percent.x.to_bits(),
            patch.translate_percent.y.to_bits(),
        ]));
    }
    if f == PaintField::TranslateZ {
        return Some(PaintOp::translate_z(patch.translate_z.to_bits()));
    }
    if f == PaintField::TransformOrigin {
        let mut percent = 0;
        let mut axis = |value: &Dimension, bit| match value {
            Dimension::Points(n) => Some(n.to_bits()),
            Dimension::Percent(n) => {
                percent |= bit;
                Some(n.to_bits())
            }
            _ => None,
        };
        let bits = [
            axis(&patch.transform_origin.x, 1)?,
            axis(&patch.transform_origin.y, 2)?,
        ];
        return Some(PaintOp::transform_origin(bits, percent));
    }
    if f == PaintField::Scale {
        return Some(PaintOp::scale(patch.scale.to_bits()));
    }
    if f == PaintField::PressOpacity {
        return patch
            .press_opacity
            .is_finite()
            .then(|| PaintOp::press_opacity(patch.press_opacity.clamp(0., 1.).to_bits()));
    }
    if f == PaintField::PressOpacityTo {
        return patch
            .press_opacity_to
            .is_finite()
            .then(|| PaintOp::press_opacity_to(patch.press_opacity_to.clamp(0., 1.).to_bits()));
    }
    if f == PaintField::PressScale {
        return patch
            .press_scale
            .is_finite()
            .then(|| PaintOp::press_scale(patch.press_scale.to_bits()));
    }
    if f == PaintField::PressBackgroundColor {
        let pair = match patch.press_background_color {
            ColorValue::Fixed(c) => [c.0; 2],
            ColorValue::LightDark(l, d) => [l.0, d.0],
            ColorValue::Role(role) => super::resolve_role_pair(p, role)?,
            ColorValue::Platform(pid) => {
                match exact_kernel_style::style::roles::platform(pid)?.fallback {
                    ColorValue::Fixed(c) => [c.0; 2],
                    ColorValue::LightDark(l, d) => [l.0, d.0],
                    _ => return None,
                }
            }
            ColorValue::Wide(_) => match patch.press_background_color.fallback() {
                ColorValue::Fixed(c) => [c.0; 2],
                ColorValue::LightDark(l, d) => [l.0, d.0],
                _ => return None,
            },
            _ => return None,
        };
        return Some(PaintOp::press_background_color(pair));
    }
    match (f, patch.get(k)) {
        (PaintField::ForegroundBlur, RowValue::Filter(filters)) => {
            let radius = foreground_blur_radius(filters)?;
            Some(PaintOp::foreground_blur(radius.to_bits()))
        }
        (PaintField::PressHaptic, RowValue::Enum("none")) => Some(PaintOp::press_haptic(0)),
        (PaintField::PressHaptic, RowValue::Enum(word)) => {
            let cue = exact_plan::HAPTIC_KINDS
                .iter()
                .position(|&name| name == word)?;
            Some(PaintOp::press_haptic(cue as u32 + 1))
        }
        (PaintField::ZIndex, _) => Some(PaintOp::z_index(patch.z_index)),
        (PaintField::Opacity, _) => Some(PaintOp::opacity(patch.opacity.clamp(0., 1.).to_bits())),
        (PaintField::SymbolRendering, RowValue::Enum(_)) => {
            Some(PaintOp::symbol_rendering(patch.symbol_rendering as u32))
        }
        (PaintField::ObjectFit, RowValue::Enum(_)) => {
            Some(PaintOp::fit(patch.object_fit as u32 + 1))
        }
        (PaintField::Corner(i), RowValue::Dimension(Dimension::Points(n)))
            if n.is_finite() && n >= 0. =>
        {
            Some(PaintOp::points(i, n.to_bits()))
        }
        (PaintField::Corner(i), RowValue::Dimension(Dimension::Percent(n)))
            if n.is_finite() && n >= 0. =>
        {
            Some(PaintOp::percent(i, n.to_bits()))
        }
        (PaintField::Border(i), RowValue::Enum("currentcolor")) => Some(PaintOp::border_current(i)),
        (field, RowValue::ColorValue(colour)) => {
            if let ColorValue::Role(role) = colour {
                if allow_roles && matches!(field, PaintField::Background | PaintField::Border(_)) {
                    return Some(PaintOp::role(field, role + 1));
                }
                if !matches!(field, PaintField::Background | PaintField::Border(_)) {
                    return None;
                }
                let pair = super::resolve_role_pair(p, role)?;
                // UIKit dims the tint behind a presentation. A literal hex never dims.
                let accent = exact_kernel_style::style::roles::follows_accent(role, false);
                return match field {
                    PaintField::Background if accent => Some(PaintOp::accent_background(pair)),
                    PaintField::Background => Some(PaintOp::background(pair)),
                    PaintField::Border(i) if accent => Some(PaintOp::accent_border(i, pair)),
                    PaintField::Border(i) => Some(PaintOp::border(i, pair)),
                    _ => None,
                };
            }
            if let ColorValue::Platform(pid) = colour {
                if allow_roles || !matches!(field, PaintField::Background | PaintField::Border(_)) {
                    return None;
                }
                let pair = match exact_kernel_style::style::roles::platform(pid)?.fallback {
                    ColorValue::Fixed(c) => [c.0; 2],
                    ColorValue::LightDark(a, b) => [a.0, b.0],
                    _ => return None,
                };
                return match field {
                    PaintField::Background => Some(PaintOp::background(pair)),
                    PaintField::Border(i) => Some(PaintOp::border(i, pair)),
                    _ => None,
                };
            }
            let pair = match colour {
                ColorValue::Fixed(c) => [c.0; 2],
                ColorValue::LightDark(a, b) => [a.0, b.0],
                _ => return None,
            };
            match field {
                PaintField::Background => Some(PaintOp::background(pair)),
                PaintField::Border(i) => Some(PaintOp::border(i, pair)),
                _ => None,
            }
        }
        _ => None,
    }
}
