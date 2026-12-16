//! A painted side is the width and colours the core's published row resolved, unless the
//! side has a selected colour pair; the background, corners and the roles a scene row
//! cannot carry as colours are the selected paint's.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::style_ir::{BorderPaint, ComputedStyle};
use exact_core_plan::paint::PaintInputs;
use exact_scene::KernelBorderStyle;

#[derive(Clone, Copy)]
struct Color(u32);

impl Color {
    const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(((r as u32) << 24) | ((g as u32) << 16) | ((b as u32) << 8) | (a as u32))
    }
    const fn r(self) -> u8 {
        (self.0 >> 24) as u8
    }
    const fn g(self) -> u8 {
        (self.0 >> 16) as u8
    }
    const fn b(self) -> u8 {
        (self.0 >> 8) as u8
    }
    const fn a(self) -> u8 {
        self.0 as u8
    }
}

/// CSS `border-style: inset` shading for an RGBA colour (`P11` single source of truth).
pub fn inset_rgba(rgba: u32, shadowed: bool) -> u32 {
    inset_color(Some(Color(rgba)), shadowed).0
}

fn inset_color(color: Option<Color>, shadowed: bool) -> Color {
    let c = color.unwrap_or(Color(exact_schema::metrics::INSET_CURRENT_RGBA));
    let linear = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.040_45 {
            v / 12.92
        } else {
            let base = (v + 0.055) / 1.055;
            #[cfg(exact_core_no_std)]
            {
                libm::powf(base, 2.4)
            }
            #[cfg(not(exact_core_no_std))]
            {
                base.powf(2.4)
            }
        }
    };
    let lum = 0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b());
    let scaled = |c: Color, m: f32| {
        let ch = |v: u8| ((v as f32 / 255.0) * m * 255.999_98).clamp(0.0, 255.0) as u8;
        Color::rgba(ch(c.r()), ch(c.g()), ch(c.b()), c.a())
    };
    let light = |c: Color| {
        let v = c.r().max(c.g()).max(c.b()) as f32 / 255.0;
        if v == 0.0 {
            Color::rgba(0x54, 0x54, 0x54, c.a())
        } else {
            scaled(c, (v + 0.33).min(1.0) / v)
        }
    };
    let dark = |c: Color| {
        let v = c.r().max(c.g()).max(c.b()) as f32 / 255.0;
        let m = if v == 0.0 {
            0.0
        } else {
            ((v - 0.33) / v).max(0.0)
        };
        scaled(c, m)
    };
    match shadowed {
        _ if lum <= 0.014_443_844 => {
            if shadowed {
                light(c)
            } else {
                light(light(c))
            }
        }
        true => dark(c),
        false if lum > 0.830_77 => c,
        false => light(c),
    }
}

#[inline(never)]
pub(super) fn paint<const BORDERS: bool>(
    sides: &mut exact_scene::Sides,
    node: u32,
    border: BorderPaint,
    style: &ComputedStyle,
    paint: Option<&PaintInputs>,
    text: bool,
    symbol: bool,
) -> Result<Option<exact_scene::Paint>, String> {
    let widths = if BORDERS {
        border.widths.map(f32::from_bits)
    } else {
        [0.; 4]
    };
    let [light, dark] = paint.map_or([0; 2], |p| p.background);
    let corners = paint.map_or([[0.; 2]; 4], |p| p.corners);
    let mut roles = paint.map_or([0; 5], |p| p.roles);
    let ink = if style.text.role_ink() {
        style.color as u8
    } else {
        0
    };
    let drawn =
        roles[0] != 0 || widths != [0.; 4] || (light | dark) & 255 != 0 || corners != [[0.; 2]; 4];
    let text_role = if text && style.text.colour() { ink } else { 0 };
    let symbol_role = if symbol && style.text.colour() {
        ink
    } else {
        0
    };
    if !drawn && text_role == 0 && symbol_role == 0 {
        return Ok(None);
    }
    let mut colours = [[0; 2]; 4];
    let mut patterns = [0; 4];
    // A pair that stands for the accent keeps that fact where the pair itself is painted.
    #[cfg(exact_native)]
    let selected = paint.map_or(0, |p| u32::from(p.accent));
    #[cfg(exact_native)]
    let mut accent = selected & 1;
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    let mut inset = 0;
    for (i, out) in colours.iter_mut().enumerate() {
        if widths[i] == 0. {
            roles[i + 1] = 0;
            continue;
        }
        if matches!(
            KernelBorderStyle::of(style.border_style[i].into()),
            Some(KernelBorderStyle::Dotted | KernelBorderStyle::Dashed)
        ) {
            patterns[i] = style.border_style[i];
        }
        if roles[i + 1] != 0 {
            #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
            {
                inset |= u32::from(style.border_style[i] == 3) << i;
            }
            continue;
        }
        let color = paint.and_then(|p| p.borders[i]);
        *out = if color.is_none() && border.roles & 1 << i == 0 {
            // The core resolved this side: an inset shade or the box's colour.
            let (light, dark) = border.colours[i];
            [light, dark]
        } else if style.border_style[i] == 3 {
            [0, 1].map(|scheme| inset_color(color.map(|v| Color(v[scheme])), i == 0 || i == 3).0)
        } else if color.is_none() && ink != 0 {
            roles[i + 1] = ink;
            [0; 2]
        } else {
            if let Some(pair) = color {
                #[cfg(exact_native)]
                {
                    accent |= selected & (2 << i);
                }
                pair
            } else {
                #[cfg(any(target_os = "ios", exact_no_scene_colours))]
                return Err("border needs a scene colour role".into());
                #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
                {
                    roles[i + 1] = exact_scene::ColourRole::CanvasText as u8;
                    [0; 2]
                }
            }
        };
    }
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    if roles != [0; 5] || text_role != 0 || symbol_role != 0 {
        use exact_scene::{ColourRole, ColourRoles};
        let role = |id: u8| ColourRole::of(id.into()).ok_or("unknown scene colour role");
        let [bg, t, r, b, l] = roles;
        super::publication::side(
            sides,
            ColourRoles {
                node,
                background: role(bg)?,
                top: role(t)?,
                right: role(r)?,
                bottom: role(b)?,
                left: role(l)?,
                text: role(text_role)?,
                symbol_tint: role(symbol_role)?,
                inset,
                ..Default::default()
            },
        );
    }
    if !drawn {
        return Ok(None);
    }
    let [t, r, b, l] = widths;
    let [[tl, td], [rl, rd], [bl, bd], [ll, ld]] = colours;
    let [[tlx, tly], [trx, try_], [brx, bry], [blx, bly]] = corners;
    let styles = u32::from_le_bytes(patterns);
    if styles != 0 {
        super::publication::side(sides, exact_scene::BorderPattern::new(node, styles));
    }
    let row = exact_scene::Paint::new(
        node, light, dark, t, tl, td, r, rl, rd, b, bl, bd, l, ll, ld, tlx, tly, trx, try_, brx,
        bry, blx, bly,
    );
    #[cfg(exact_native)]
    let row = exact_scene::Paint { accent, ..row };
    Ok(Some(row))
}

#[cfg(not(exact_core_no_std))]
pub(super) struct VectorPaintData {
    pub site: u32,
    pub current: (u32, u32, u32),
    pub fill: (u32, u32, u32),
    pub stroke: (u32, u32, u32),
    #[cfg(exact_vectors)]
    pub metrics: [f32; 3],
}

#[cfg(not(exact_core_no_std))]
pub(super) fn resolve_vector_paint(
    kind: exact_scene::Kind,
    site: exact_core_plan::Site,
    row: &exact_core::scene_delta::TextNode,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    core: &exact_core_plan::paint::Reader<'_>,
    parent_site: impl Fn(exact_core::SlotId) -> Option<exact_core_plan::Site>,
) -> Result<VectorPaintData, String> {
    use exact_core_plan::paint::VectorColor;
    let is_label = |id: u8| {
        exact_schema::metrics::role_of(id)
            .is_some_and(|role| matches!(role.name, "CanvasText" | "label"))
    };
    let current = match row.layout {
        Some(l) if l.text.role_ink() => {
            if is_label((l.color - 1) as u8) {
                (0, 0, 0)
            } else {
                return Err(
                    "vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour"
                        .into(),
                );
            }
        }
        Some(l) if l.text.paired_ink() => (1, l.color, l.dark),
        Some(l) if l.text.colour() => (1, l.color, l.color),
        _ => (0, 0, 0),
    };
    let mut fill = paint.and_then(|p| p.fill);
    let mut stroke = paint.and_then(|p| p.stroke);
    if kind == exact_scene::Kind::SvgPart && (fill.is_none() || stroke.is_none()) {
        let mut parent = row.layout.and_then(|l| l.parent);
        while let Some(pid) = parent {
            let Some(prow) = core.reader().get(pid) else {
                break;
            };
            if let Some(psite) = parent_site(pid) {
                if let Some(pp) = core.paint(psite.declaration, &prow, [0.; 2]) {
                    fill = fill.or(pp.fill);
                    stroke = stroke.or(pp.stroke);
                }
            }
            if fill.is_some() && stroke.is_some() {
                break;
            }
            parent = prow.layout.and_then(|l| l.parent);
        }
    }
    let resolve = |vc: VectorColor| -> Result<(u32, u32, u32), String> {
        match vc {
            VectorColor::None => Ok((1, 0, 0)),
            VectorColor::Current => Ok(current),
            VectorColor::Pair([l, d]) => Ok((1, l, d)),
            VectorColor::Role(r) if is_label(r - 1) => Ok((0, 0, 0)),
            VectorColor::Role(_) => Err(
                "vector paint needs sRGB or light-dark colours; replace the platform or wide-gamut colour"
                    .into(),
            ),
        }
    };
    let fill = resolve(fill.unwrap_or(VectorColor::Current))?;
    let stroke = resolve(stroke.unwrap_or(VectorColor::None))?;
    Ok(VectorPaintData {
        site: site.declaration,
        #[cfg(exact_vectors)]
        metrics: paint.map_or([0.; 3], |p| p.vector_metrics),
        current,
        fill,
        stroke,
    })
}

#[cfg(exact_vectors)]
pub(super) fn project_vector_paint(
    _plan: &exact_plan::Plan,
    sides: &mut exact_scene::Sides,
    node: u32,
    kind: exact_scene::Kind,
    site: exact_core_plan::Site,
    row: &exact_core::scene_delta::TextNode,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
    core: &exact_core_plan::paint::Reader<'_>,
    parent_site: impl Fn(exact_core::SlotId) -> Option<exact_core_plan::Site>,
) -> Result<(), String> {
    #[cfg(any(not(exact_core_product), exact_bound_path))]
    let path = if kind == exact_scene::Kind::SvgPart
        && exact_vector::lower::has_bound_path(_plan, site.declaration)
    {
        vector_path(&row.properties)
    } else {
        String::new()
    };
    #[cfg(all(exact_core_product, not(exact_bound_path)))]
    let path = String::new();
    let data = resolve_vector_paint(kind, site, row, paint, core, parent_site)?;
    super::publication::insert(
        sides,
        exact_scene::VectorPaint::new(
            node,
            data.site,
            data.current.0,
            data.current.1,
            data.current.2,
            data.fill.0,
            data.fill.1,
            data.fill.2,
            data.stroke.0,
            data.stroke.1,
            data.stroke.2,
            data.metrics[0],
            data.metrics[1],
            data.metrics[2],
        ),
        path,
    );
    Ok(())
}

#[cfg(exact_canvas_images)]
pub(super) fn image_tint(
    sides: &mut exact_scene::Sides,
    node: u32,
    row: &exact_core::scene_delta::TextNode,
    tint: exact_core_plan::paint::Tint,
) -> Result<[u32; 2], String> {
    use exact_core_plan::paint::Tint;
    let role = match tint {
        Tint::Pair(pair) => return Ok(pair),
        Tint::Role(id) => id,
        Tint::Current => match row.layout {
            Some(layout) if layout.text.role_ink() => layout.color as u8,
            Some(layout) if layout.text.colour() => {
                return Ok(layout.text.ink(layout.color, layout.dark));
            }
            _ => {
                #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
                {
                    exact_scene::ColourRole::CanvasText as u8
                }
                #[cfg(any(target_os = "ios", exact_no_scene_colours))]
                {
                    return Err("raster tint needs a scene colour role".into());
                }
            }
        },
    };
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    {
        use exact_scene::{ColourRole, ColourRoles, Side};
        let (row, _) = ColourRoles::of_mut(sides)
            .entry(node.into())
            .or_insert_with(|| {
                (
                    ColourRoles {
                        node,
                        ..Default::default()
                    },
                    String::new(),
                )
            });
        row.tint = ColourRole::of(role.into()).ok_or("unknown raster tint role")?;
    }
    #[cfg(any(target_os = "ios", exact_no_scene_colours))]
    return Err(format!("raster tint requires colour role {role}"));
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    Ok([0; 2])
}

#[cfg(feature = "development")]
pub(super) fn unsupported_colours(plan: &exact_plan::Plan) -> Vec<(u32, &'static str, String)> {
    use exact_core_plan::vocab::StyleId;
    use exact_plan::{BindingKind, Opcode, StrId};
    let mut out = Vec::new();
    for (i, node) in plan.nodes.iter().enumerate() {
        for b_id in node.bindings.iter() {
            let b = plan.binding(b_id);
            if b.kind != BindingKind::Style {
                continue;
            }
            let css = match StyleId::from_bit(u32::from(b.id)).map(|id| id.name()) {
                Some("background_color") => "background-color",
                Some("text_color") => "color",
                Some("border_color") => "border-color",
                Some("border_top_color") => "border-top-color",
                Some("border_right_color") => "border-right-color",
                Some("border_bottom_color") => "border-bottom-color",
                Some("border_left_color") => "border-left-color",
                _ => continue,
            };
            let [op, b0, b1, b2, b3, ret] = plan.read_code(plan.code(b.expr)).0 else {
                continue;
            };
            if *op != Opcode::Str as u8 || *ret != Opcode::Return as u8 {
                continue;
            }
            let raw = plan.str(StrId(u32::from_le_bytes([*b0, *b1, *b2, *b3])));
            if raw.trim_start().starts_with("color(") {
                out.push((i as u32, css, raw.to_owned()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host paints a border by the core's resolved row: a side in a written colour paints
    /// its exact width and colours, a side the core leaves to a role is the scene's text
    /// colour role beside the paint (refused where a platform carries no role), and a box
    /// with no painted side and no selected paint paints nothing.
    #[test]
    fn a_border_paints_the_cores_side_and_its_role() {
        let style = ComputedStyle::default();
        let mut sides = exact_scene::Sides::default();
        let mut border = BorderPaint::default();
        border.widths[3] = 1.001f32.to_bits();
        border.colours[3] = (0x336699ff, 0x112233ff);
        let painted = paint::<true>(&mut sides, 7, border, &style, None, false, false);
        let painted = painted.unwrap().unwrap();
        let left = (painted.left, painted.left_light, painted.left_dark);
        assert_eq!((painted.node, left), (7, (1.001, 0x336699ff, 0x112233ff)));
        border.roles = 1 << 3;
        let role = paint::<true>(&mut sides, 7, border, &style, None, false, false);
        #[cfg(any(target_os = "ios", exact_no_scene_colours))]
        assert_eq!(
            role.err().as_deref(),
            Some("border needs a scene colour role")
        );
        #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
        {
            use exact_scene::{ColourRole, ColourRoles, Side};
            assert_eq!(role.unwrap().map(|p| p.left), Some(1.001));
            let roles = ColourRoles::of(&sides).get(&7).map(|(r, _)| r.left);
            assert_eq!(roles, Some(ColourRole::CanvasText));
        }
        let none = paint::<true>(
            &mut sides,
            7,
            BorderPaint::default(),
            &style,
            None,
            false,
            false,
        );
        assert!(none.unwrap().is_none());
    }
}

#[cfg(all(test, exact_native))]
#[path = "border_tests.rs"]
mod accent_tests;

/// The path row transports a bounded, parsed record. Empty means no outline.
#[cfg(all(exact_vectors, any(not(exact_core_product), exact_bound_path)))]
fn vector_path(properties: &exact_core::scene_delta::Properties) -> String {
    use base64::Engine as _;
    use exact_core::scene_delta::columns::Value;
    let Some(set) = properties.carried() else {
        return String::new();
    };
    let Some(Value::Str(d)) = set.get(exact_schema::PropId::D as u16) else {
        return String::new();
    };
    d.with_str(exact_vector::lower::path_wire)
        .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
        .unwrap_or_default()
}
