//! Fixed declarations are shared by every mount of their plan node. An operation names
//! its reader directly, so a product links only the readers its declarations use.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{Declaration, StyleLink};
use alloc::collections::{BTreeMap, BTreeMap as HashMap};
use exact_core::CoreSession;
use exact_plan::{BindingKind, Plan};

pub use crate::paint_field::PaintField;

pub fn field(name: &str) -> Option<PaintField> {
    crate::paint_field::field::<{ cfg!(any(not(exact_core_product), exact_vectors)) }>(name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintValue {
    None,
    Current,
    Pair([u32; 2]),
    /// A role's pair where the platform draws that role in the accent.
    Accent([u32; 2]),
    Origin([u32; 2], u8),
    Rotation([u32; 3], u32),
    Fit(u32),
    Index(Option<i32>),
    Opacity(u32),
    Role(u8),
    Points(u32),
    Em(u32),
    Rem(u32),
    Percent(u32),
}

pub const IDENTITY_ROTATION: ([f32; 3], f32) = ([0., 0., 1.], 0.);

/// A zero angle establishes a stacking context (CSS Transforms 2).
/// A value of `none` removes that context and resets the gesture angle.
#[derive(Clone, Copy)]
pub enum Rotation {
    Clear,
    Axis([f32; 3], f32),
}

impl Rotation {
    pub fn transform(self) -> ([f32; 3], f32) {
        match self {
            Self::Clear => IDENTITY_ROTATION,
            Self::Axis(axis, angle) => (axis, angle),
        }
    }
}

pub fn rotates(b: &exact_plan::BindingsRow) -> bool {
    use crate::vocab::StyleId;
    b.kind == BindingKind::Style
        && (b.id == StyleId::Rotate as u16 || b.id == StyleId::RotateAxis as u16)
}

pub fn rotation(value: &exact_plan::Value) -> Option<([f32; 3], f32)> {
    match value {
        exact_plan::Value::Number(n) if (*n as f32).is_finite() => Some(([0., 0., 1.], *n as f32)),
        _ => exact_schema::rotation::parse(value.as_str()?),
    }
}

#[path = "shadows.rs"]
mod shadows;
pub use shadows::{ShadowColour, ShadowLayer, ShadowList};

#[path = "motion.rs"]
mod motion;
pub use motion::{
    press_opacity_active, press_scale_active, AnimEasing, AnimEntry, AnimList, AnimStop,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Current,
    Pair([u32; 2]),
    Role(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VectorColor {
    None,
    Current,
    Pair([u32; 2]),
    Role(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeColor {
    Auto,
    Inherit,
    Pair([u32; 2]),
}

/// Only declarations at this node. A pair is selected in the consuming view's scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourScope {
    pub dark: Option<bool>,
    pub accent: ScopeColor,
    pub caret: ScopeColor,
}

impl PaintInputs<'_> {
    pub fn colour_scope(&self) -> Option<ColourScope> {
        let dark = match self.color_scheme {
            Some(1) => Some(false),
            Some(2) => Some(true),
            _ => None,
        };
        let accent = self.accent_color.unwrap_or(ScopeColor::Inherit);
        let caret = self.caret_color.unwrap_or(ScopeColor::Inherit);
        (dark.is_some() || accent != ScopeColor::Inherit || caret != ScopeColor::Inherit).then_some(
            ColourScope {
                dark,
                accent,
                caret,
            },
        )
    }
}

/// One to three light/dark RGBA pairs and their optional one-based platform roles.
/// The linked declaration owns the storage, shared by repeated mounts.
pub type Palette = alloc::sync::Arc<[[u32; 3]]>;

/// Baked direction components as binary32 and the two resolved stop lists.
/// A repeated mount shares both lists with its declaration.
#[derive(Debug, PartialEq, Eq)]
pub struct LinearFill {
    pub axis: [u32; 2],
    pub corner: bool,
    pub ramps: [alloc::boxed::Box<[[u32; 2]]>; 2],
}

pub type Gradient = alloc::sync::Arc<LinearFill>;

#[derive(Default)]
pub struct PaintInputs<'a> {
    pub shadows: &'a [ShadowLayer],
    pub owned_shadows: Option<ShadowList>,
    pub background: [u32; 2],
    pub gradient: Option<Gradient>,
    /// One plus the schema colour role of the background and each physical side.
    pub roles: [u8; 5],
    pub borders: [Option<[u32; 2]>; 4],
    /// The pairs that stand for the accent: the background, then each physical side.
    /// Only a native Paint row carries them.
    #[cfg(exact_native)]
    pub accent: u8,
    /// Zero for an absent declaration, otherwise one plus the schema enum.
    pub object_fit: u32,
    pub press_haptic: u32,
    pub foreground_blur: Option<f32>,
    pub symbol_rendering: u32,
    pub symbol_palette: Option<Palette>,
    pub tint: Option<Tint>,
    pub corners: [[f32; 2]; 4],
    pub placeholder: Option<[u32; 2]>,
    pub z_index: Option<i32>,
    pub opacity: Option<f32>,
    pub fill: Option<VectorColor>,
    pub stroke: Option<VectorColor>,
    /// Radius, stroke width and stroke opacity on an individual shape.
    #[cfg(any(not(exact_core_product), exact_vectors))]
    pub vector_metrics: [f32; 3],
    pub translate: Option<[f32; 2]>,
    pub translate_percent: Option<[f32; 2]>,
    pub translate_z: Option<f32>,
    pub scale: Option<f32>,
    pub rotation: Option<Rotation>,
    /// An authored none cancels playback without discarding the latest pose.
    pub skip_transition: [bool; 2],
    /// Position of the authored pivot relative to the centre of the mounted box.
    pub scale_origin: Option<[f32; 2]>,
    pub color_scheme: Option<u8>,
    pub accent_color: Option<ScopeColor>,
    pub caret_color: Option<ScopeColor>,
    pub glass_tint: Option<[u32; 2]>,
    pub press_opacity: Option<f32>,
    pub press_opacity_to: Option<f32>,
    pub press_scale: Option<f32>,
    pub press_background_color: Option<[u32; 2]>,
    pub enter_anims: &'a [AnimEntry],
    pub owned_enter_anims: Option<AnimList>,
    pub exit_anims: &'a [AnimEntry],
    pub owned_exit_anims: Option<AnimList>,
    pub scroll_edge_effect: u16,
    pub scroll_edge_hidden: u8,
}

impl PaintInputs<'_> {
    pub fn symbol(&self, kind: u32) -> (u32, &[[u32; 3]]) {
        use exact_schema::SymbolRendering;
        if kind != 2 {
            return (0, &[]);
        }
        let palette = if self.symbol_rendering == SymbolRendering::Palette as u32 {
            self.symbol_palette.as_deref().unwrap_or_default()
        } else {
            &[]
        };
        (self.symbol_rendering, palette)
    }
}

#[derive(Clone, Copy)]
struct Basis<'a> {
    core: &'a CoreSession,
    size: [f32; 2],
    row: &'a exact_core::scene_delta::TextNode,
}
type Apply = fn(&mut PaintInputs, [u32; 2], [u32; 2], Basis);

/// A product's typed literal and its selected reader.
#[derive(Clone, Copy, Debug)]
pub struct PaintOp {
    pub field: PaintField,
    pub value: PaintValue,
    apply: Apply,
}

impl PartialEq for PaintOp {
    fn eq(&self, other: &Self) -> bool {
        self.field == other.field && self.value == other.value
    }
}
impl Eq for PaintOp {}

fn background(out: &mut PaintInputs, pair: [u32; 2], _: [u32; 2], _: Basis) {
    out.background = pair;
}
fn border(out: &mut PaintInputs, pair: [u32; 2], [side, _]: [u32; 2], _: Basis) {
    out.borders[side as usize] = Some(pair);
}
fn border_current(out: &mut PaintInputs, _: [u32; 2], [side, _]: [u32; 2], _: Basis) {
    out.borders[side as usize] = None;
    out.roles[side as usize + 1] = 0;
    #[cfg(exact_native)]
    {
        out.accent &= !(2 << side);
    }
}
fn accent_background(out: &mut PaintInputs, pair: [u32; 2], _: [u32; 2], _: Basis) {
    out.background = pair;
    #[cfg(exact_native)]
    {
        out.accent |= 1;
    }
}
fn accent_border(out: &mut PaintInputs, pair: [u32; 2], [side, _]: [u32; 2], _: Basis) {
    out.borders[side as usize] = Some(pair);
    #[cfg(exact_native)]
    {
        out.accent |= 2 << side;
    }
}
fn colour_role(out: &mut PaintInputs, data: [u32; 2], [slot, _]: [u32; 2], _: Basis) {
    out.roles[slot as usize] = data[0] as u8;
}
fn object_fit(out: &mut PaintInputs, data: [u32; 2], _: [u32; 2], _: Basis) {
    out.object_fit = data[0];
}
fn tint_pair(out: &mut PaintInputs, pair: [u32; 2], _: [u32; 2], _: Basis) {
    out.tint = Some(Tint::Pair(pair));
}
fn corner_points(out: &mut PaintInputs, bits: [u32; 2], [i, _]: [u32; 2], _: Basis) {
    out.corners[i as usize] = [f32::from_bits(bits[0]); 2];
}
fn corner_em(out: &mut PaintInputs, bits: [u32; 2], [i, _]: [u32; 2], basis: Basis) {
    let font = basis.row.layout.map_or(16., |l| l.text.size(l.font_size));
    out.corners[i as usize] = [font * f32::from_bits(bits[0]); 2];
}
fn corner_rem(out: &mut PaintInputs, bits: [u32; 2], [i, _]: [u32; 2], basis: Basis) {
    out.corners[i as usize] = [basis.core.body_font().points() * f32::from_bits(bits[0]); 2];
}
fn corner_percent(out: &mut PaintInputs, bits: [u32; 2], [i, _]: [u32; 2], basis: Basis) {
    out.corners[i as usize] = basis.size.map(|v| {
        (f64::from(v) * f64::from(f32::from_bits(bits[0])) / 100.).min(f64::from(f32::MAX)) as f32
    });
}
// A scalar constructor pairs its representation with the one field writer
// selected by the product. Decoding happens without a property switch.
macro_rules! scalar {
    ($name:ident, $field:ident, $value:ident, $decode:expr) => {
        pub fn $name(bits: u32) -> Self {
            Self::new(
                PaintField::$field,
                PaintValue::$value(bits),
                |out, [bits, _], _, _| {
                    out.$name = ($decode)(bits);
                },
            )
        }
    };
}

fn optional_float(bits: u32) -> Option<f32> {
    Some(f32::from_bits(bits))
}

impl PaintOp {
    fn new(field: PaintField, value: PaintValue, apply: Apply) -> Self {
        Self {
            field,
            value,
            apply,
        }
    }

    scalar!(opacity, Opacity, Opacity, optional_float);
    scalar!(translate_z, TranslateZ, Points, optional_float);
    scalar!(foreground_blur, ForegroundBlur, Points, optional_float);
    scalar!(scale, Scale, Points, optional_float);
    scalar!(press_opacity, PressOpacity, Opacity, optional_float);
    scalar!(press_opacity_to, PressOpacityTo, Opacity, optional_float);
    scalar!(press_scale, PressScale, Points, optional_float);

    scalar!(
        symbol_rendering,
        SymbolRendering,
        Fit,
        core::convert::identity
    );
    scalar!(press_haptic, PressHaptic, Fit, core::convert::identity);
    scalar!(scroll_edge_effect, ScrollEdgeEffect, Fit, |n| n as u16);
    scalar!(scroll_edge_hidden, ScrollEdgeHidden, Fit, |n| n as u8);
    scalar!(color_scheme, ColorScheme, Fit, |n| Some(n as u8));

    pub fn z_index(value: Option<i32>) -> Self {
        Self {
            field: PaintField::ZIndex,
            value: PaintValue::Index(value),
            apply: |out, [bits, present], _, _| out.z_index = (present != 0).then_some(bits as i32),
        }
    }

    #[cfg(any(not(exact_core_product), exact_vectors))]
    pub fn vector_metric(index: u8, bits: u32) -> Self {
        Self {
            field: PaintField::VectorMetric(index),
            value: PaintValue::Points(bits),
            apply: |out, [bits, _], [i, _], _| {
                out.vector_metrics[i as usize] = f32::from_bits(bits)
            },
        }
    }

    pub fn background(pair: [u32; 2]) -> Self {
        Self::new(PaintField::Background, PaintValue::Pair(pair), background)
    }
    pub fn border(side: u8, pair: [u32; 2]) -> Self {
        Self::new(PaintField::Border(side), PaintValue::Pair(pair), border)
    }
    /// A literal link keeps the pair of a role the platform draws in the accent,
    /// so a host can still follow the tint of the view it paints.
    pub fn accent_background(pair: [u32; 2]) -> Self {
        Self::new(
            PaintField::Background,
            PaintValue::Accent(pair),
            accent_background,
        )
    }
    pub fn accent_border(side: u8, pair: [u32; 2]) -> Self {
        Self::new(
            PaintField::Border(side),
            PaintValue::Accent(pair),
            accent_border,
        )
    }
    pub fn border_current(side: u8) -> Self {
        Self::new(
            PaintField::Border(side),
            PaintValue::Current,
            border_current,
        )
    }
    pub fn fill(color: VectorColor) -> Self {
        let (value, apply): (PaintValue, Apply) = match color {
            VectorColor::None => (PaintValue::None, |p, _, _, _| {
                p.fill = Some(VectorColor::None)
            }),
            VectorColor::Current => (PaintValue::Current, |p, _, _, _| {
                p.fill = Some(VectorColor::Current)
            }),
            VectorColor::Pair(pair) => (PaintValue::Pair(pair), |p, pair, _, _| {
                p.fill = Some(VectorColor::Pair(pair))
            }),
            VectorColor::Role(role) => (PaintValue::Role(role), |p, v, _, _| {
                p.fill = Some(VectorColor::Role(v[0] as u8))
            }),
        };
        Self::new(PaintField::Fill, value, apply)
    }
    pub fn stroke(color: VectorColor) -> Self {
        let (value, apply): (PaintValue, Apply) = match color {
            VectorColor::None => (PaintValue::None, |p, _, _, _| {
                p.stroke = Some(VectorColor::None)
            }),
            VectorColor::Current => (PaintValue::Current, |p, _, _, _| {
                p.stroke = Some(VectorColor::Current)
            }),
            VectorColor::Pair(pair) => (PaintValue::Pair(pair), |p, pair, _, _| {
                p.stroke = Some(VectorColor::Pair(pair))
            }),
            VectorColor::Role(role) => (PaintValue::Role(role), |p, v, _, _| {
                p.stroke = Some(VectorColor::Role(v[0] as u8))
            }),
        };
        Self::new(PaintField::Stroke, value, apply)
    }
    pub fn role(field: PaintField, role: u8) -> Self {
        Self::new(field, PaintValue::Role(role), colour_role)
    }
    pub fn tint(tint: Tint) -> Self {
        let (value, apply): (PaintValue, Apply) = match tint {
            Tint::Current => (PaintValue::Current, |p, _, _, _| {
                p.tint = Some(Tint::Current)
            }),
            Tint::Pair(pair) => (PaintValue::Pair(pair), tint_pair),
            Tint::Role(role) => (PaintValue::Role(role), |p, v, _, _| {
                p.tint = Some(Tint::Role(v[0] as u8))
            }),
        };
        Self::new(PaintField::Tint, value, apply)
    }
    pub fn fit(value: u32) -> Self {
        Self::new(PaintField::ObjectFit, PaintValue::Fit(value), object_fit)
    }
    fn corner(i: u8, value: PaintValue, apply: Apply) -> Self {
        Self::new(PaintField::Corner(i), value, apply)
    }
    pub fn points(i: u8, n: u32) -> Self {
        Self::corner(i, PaintValue::Points(n), corner_points)
    }
    pub fn em(i: u8, n: u32) -> Self {
        Self::corner(i, PaintValue::Em(n), corner_em)
    }
    pub fn rem(i: u8, n: f32) -> Option<Self> {
        let valid = n >= 0. && (n * exact_core::style_ir::range::FONT_SIZE_END).is_finite();
        valid.then(|| Self::corner(i, PaintValue::Rem(n.to_bits()), corner_rem))
    }
    pub fn percent(i: u8, n: u32) -> Self {
        Self::corner(i, PaintValue::Percent(n), corner_percent)
    }
    pub fn translate(pair: [u32; 2]) -> Self {
        Self {
            field: PaintField::Translate,
            value: PaintValue::Pair(pair),
            apply: |out, pair, _, _| {
                out.translate = Some([f32::from_bits(pair[0]), f32::from_bits(pair[1])]);
            },
        }
    }
    pub fn translate_percent(pair: [u32; 2]) -> Self {
        Self {
            field: PaintField::TranslatePercent,
            value: PaintValue::Pair(pair),
            apply: |out, pair, _, _| {
                out.translate_percent = Some([f32::from_bits(pair[0]), f32::from_bits(pair[1])]);
            },
        }
    }
    pub fn clear_rotation() -> Self {
        Self {
            field: PaintField::Rotate,
            value: PaintValue::None,
            apply: |out, _, _, _| out.rotation = Some(Rotation::Clear),
        }
    }
    pub fn rotation(axis: [u32; 3], degrees: u32) -> Self {
        Self {
            field: PaintField::Rotate,
            value: PaintValue::Rotation(axis, degrees),
            apply: |out, [x, y], [z, angle], _| {
                out.rotation = Some(Rotation::Axis(
                    [x, y, z].map(f32::from_bits),
                    f32::from_bits(angle),
                ));
            },
        }
    }
    pub fn transform_origin(bits: [u32; 2], percent: u8) -> Self {
        Self {
            field: PaintField::TransformOrigin,
            value: PaintValue::Origin(bits, percent),
            apply: |out, bits, [percent, _], basis| {
                out.scale_origin = Some(core::array::from_fn(|i| {
                    let size = basis.size[i];
                    let value = f32::from_bits(bits[i]);
                    let point = if percent & (1 << i) != 0 {
                        value * 0.01 * size
                    } else {
                        value
                    };
                    point - 0.5 * size
                }));
            },
        }
    }
    pub fn skip_transition(layout: bool) -> Self {
        Self {
            field: PaintField::Transition,
            value: PaintValue::Fit(layout.into()),
            apply: |out, [layout, _], _, _| out.skip_transition[usize::from(layout != 0)] = true,
        }
    }
    pub fn accent_color(accent: ScopeColor) -> Self {
        let (value, apply): (PaintValue, Apply) = match accent {
            ScopeColor::Auto => (PaintValue::None, |p, _, _, _| {
                p.accent_color = Some(ScopeColor::Auto);
            }),
            ScopeColor::Inherit => (PaintValue::Current, |p, _, _, _| {
                p.accent_color = Some(ScopeColor::Inherit);
            }),
            ScopeColor::Pair(pair) => (PaintValue::Pair(pair), |p, pair, _, _| {
                p.accent_color = Some(ScopeColor::Pair(pair));
            }),
        };
        Self::new(PaintField::AccentColor, value, apply)
    }
    pub fn caret_color(pair: Option<[u32; 2]>) -> Self {
        Self {
            field: PaintField::CaretColor,
            value: pair.map_or(PaintValue::None, PaintValue::Pair),
            apply: if pair.is_some() {
                |out, pair, _, _| out.caret_color = Some(ScopeColor::Pair(pair))
            } else {
                |out, _, _, _| out.caret_color = Some(ScopeColor::Auto)
            },
        }
    }
    pub fn glass_tint(pair: [u32; 2]) -> Self {
        Self {
            field: PaintField::GlassTint,
            value: PaintValue::Pair(pair),
            apply: |out, pair, _, _| out.glass_tint = Some(pair),
        }
    }
    pub fn press_background_color(pair: [u32; 2]) -> Self {
        Self {
            field: PaintField::PressBackgroundColor,
            value: PaintValue::Pair(pair),
            apply: |out, pair, _, _| out.press_background_color = Some(pair),
        }
    }
}

enum Op {
    Scalar(Scalar),
    RootScalar(Scalar),
    Shadows(ShadowList),
    Gradient(Option<Gradient>),
    Palette(Palette),
    Anims(AnimList),
    ClearAnims(bool),
    Empty,
}
#[derive(Clone, Copy)]
struct Scalar {
    apply: Apply,
    value: [u32; 2],
    detail: [u32; 2],
}

enum Source {
    Fixed(Op),
    Choice(u16, Vec<Op>),
    Regional {
        ordinal: u16,
        ops: core::ops::Range<usize>,
    },
    Dynamic {
        ordinal: u16,
    },
    InlineTranslate {
        ordinal: u16,
        kind: InlineTranslateKind,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineTranslateKind {
    Translate,
    TranslatePercent,
    TranslateZ,
}

fn inline_translate_kind(ordinal: u16) -> Option<InlineTranslateKind> {
    let id = crate::vocab::StyleId::from_bit(u32::from(ordinal))?;
    match field(id.name()) {
        Some(PaintField::Translate) => Some(InlineTranslateKind::Translate),
        Some(PaintField::TranslatePercent) => Some(InlineTranslateKind::TranslatePercent),
        Some(PaintField::TranslateZ) => Some(InlineTranslateKind::TranslateZ),
        _ => None,
    }
}

impl Op {
    fn from(declaration: Declaration) -> Option<Self> {
        match declaration {
            Declaration::Paint(op) => {
                let mut detail = match op.field {
                    PaintField::Background
                    | PaintField::ObjectFit
                    | PaintField::SymbolRendering
                    | PaintField::Tint
                    | PaintField::ZIndex
                    | PaintField::Opacity
                    | PaintField::Fill
                    | PaintField::Stroke
                    | PaintField::Translate
                    | PaintField::TranslatePercent
                    | PaintField::TranslateZ
                    | PaintField::ForegroundBlur
                    | PaintField::PressHaptic
                    | PaintField::Scale
                    | PaintField::Rotate
                    | PaintField::Transition
                    | PaintField::TransformOrigin
                    | PaintField::ColorScheme
                    | PaintField::AccentColor
                    | PaintField::CaretColor
                    | PaintField::GlassTint
                    | PaintField::ScrollEdgeEffect
                    | PaintField::PressOpacity
                    | PaintField::PressOpacityTo
                    | PaintField::PressScale
                    | PaintField::PressBackgroundColor
                    | PaintField::ScrollEdgeHidden => [0; 2],
                    #[cfg(any(not(exact_core_product), exact_vectors))]
                    PaintField::VectorMetric(i) if i < 3 => [u32::from(i), 0],
                    PaintField::Border(i) | PaintField::Corner(i) if i < 4 => [u32::from(i), 0],
                    _ => return None,
                };
                let value = match op.value {
                    PaintValue::None | PaintValue::Current => [0; 2],
                    PaintValue::Pair(pair) | PaintValue::Accent(pair) => pair,
                    PaintValue::Rotation([x, y, z], degrees) => {
                        detail = [z, degrees];
                        [x, y]
                    }
                    PaintValue::Origin(pair, percent) => {
                        detail[0] = percent.into();
                        pair
                    }
                    PaintValue::Role(id) => {
                        detail[0] += u32::from(matches!(op.field, PaintField::Border(_)));
                        [id.into(), 0]
                    }
                    PaintValue::Index(z) => [z.unwrap_or_default() as u32, z.is_some().into()],
                    PaintValue::Opacity(n)
                    | PaintValue::Fit(n)
                    | PaintValue::Em(n)
                    | PaintValue::Rem(n)
                    | PaintValue::Points(n)
                    | PaintValue::Percent(n) => [n, 0],
                };
                let scalar = Scalar {
                    apply: op.apply,
                    value,
                    detail,
                };
                Some(if matches!(op.value, PaintValue::Rem(_)) {
                    Self::RootScalar(scalar)
                } else {
                    Self::Scalar(scalar)
                })
            }
            Declaration::Palette(p) => Some(Self::Palette(p)),
            Declaration::Gradient(g) => Some(Self::Gradient(g)),
            Declaration::Shadows(s) => Some(Self::Shadows(s)),
            Declaration::KeyframeAnims(a) => Some(Self::Anims(a)),
            Declaration::EmptyAnim(is_exit) => Some(Self::ClearAnims(is_exit)),
            Declaration::EmptyShadow | Declaration::Clear => Some(Self::Empty),
            Declaration::PlaceholderColour(pair) => Some(Self::Scalar(Scalar {
                apply: |out, pair, _, _| out.placeholder = Some(pair),
                detail: [0; 2],
                value: pair,
            })),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum DynamicKey {
    None,
    Number(u64),
    Str(String),
}

struct DynamicPaint {
    parse: StyleLink,
    bindings: BTreeMap<(u32, u16), exact_plan::BindingsRow>,
    ops: core::cell::RefCell<Vec<Op>>,
    keys: core::cell::RefCell<BTreeMap<(u16, bool, DynamicKey), u32>>,
}

impl DynamicPaint {
    fn intern_binding(
        &self,
        plan: &Plan,
        binding: &exact_plan::BindingsRow,
        value: &exact_plan::Value,
    ) -> Option<u32> {
        let key = match value {
            exact_plan::Value::Option(None) => DynamicKey::None,
            exact_plan::Value::Number(n) => DynamicKey::Number(n.to_bits()),
            v => DynamicKey::Str(v.as_str()?.to_owned()),
        };
        if let Some(&idx) = self
            .keys
            .borrow()
            .get(&(binding.id, binding.written, key.clone()))
        {
            return Some(idx);
        }
        let decl = if matches!(value, exact_plan::Value::Option(None)) {
            if binding.id == crate::vocab::StyleId::Animation as u16 {
                Declaration::EmptyAnim(false)
            } else if binding.id == crate::vocab::StyleId::ExitAnimation as u16 {
                Declaration::EmptyAnim(true)
            } else {
                Declaration::Clear
            }
        } else {
            (self.parse)(plan, binding, value)?
        };
        let op = Op::from(decl)?;
        let mut ops = self.ops.borrow_mut();
        let idx = u32::try_from(ops.len()).ok()?;
        ops.push(op);
        self.keys
            .borrow_mut()
            .insert((binding.id, binding.written, key), idx);
        Some(idx)
    }

    fn intern(
        &self,
        plan: &Plan,
        declaration: u32,
        ordinal: u16,
        value: &exact_plan::Value,
    ) -> Option<u32> {
        let binding = self.bindings.get(&(declaration, ordinal))?;
        self.intern_binding(plan, binding, value)
    }
}

pub struct PaintRows {
    pub(crate) link_body: Option<fn(&PaintRows, &mut CoreSession, &[exact_plan::NodesId])>,
    /// A clear bit proves that the declaration has no paint. Collisions use the map.
    declarations: u64,
    scoped: bool,
    entries: HashMap<u32, Box<[Source]>>,
    regional: Option<Box<Regional>>,
    dynamic: Option<Box<DynamicPaint>>,
    read: for<'a> fn(
        &'a PaintRows,
        u32,
        &exact_core::scene_delta::TextNode,
        [f32; 2],
        &CoreSession,
    ) -> Option<PaintInputs<'a>>,
}
impl PaintRows {
    pub(crate) fn intern_binding(
        &self,
        plan: &Plan,
        binding: &exact_plan::BindingsRow,
        value: &exact_plan::Value,
    ) -> Option<u32> {
        self.dynamic.as_ref()?.intern_binding(plan, binding, value)
    }

    pub(crate) fn publish_host_style(
        &self,
        plan: &Plan,
        declaration: u32,
        field: u16,
        value: &exact_plan::Value,
        turn: &mut exact_core::Turn<'_>,
        site: exact_core::SlotId,
    ) -> Result<(), exact_core::CoreFault> {
        if let Some(kind) = inline_translate_kind(field) {
            if let Some(binding) = self
                .dynamic
                .as_ref()
                .and_then(|d| d.bindings.get(&(declaration, field)))
            {
                return self
                    .publish_inline_translate(plan, binding, field, kind, value, turn, site, None);
            }
        }
        let idx = self
            .choice_index(plan, declaration, field, value)
            .ok_or(exact_core::CoreFault::InvalidPlan)?;
        turn.set_style_choice(site, field, idx)
    }

    fn publish_inline_translate(
        &self,
        plan: &Plan,
        binding: &exact_plan::BindingsRow,
        ordinal: u16,
        kind: InlineTranslateKind,
        value: &exact_plan::Value,
        turn: &mut exact_core::Turn<'_>,
        site: exact_core::SlotId,
        journal: Option<(&mut Vec<String>, u32)>,
    ) -> Result<(), exact_core::CoreFault> {
        let clear = |turn: &mut exact_core::Turn<'_>| match kind {
            InlineTranslateKind::Translate | InlineTranslateKind::TranslatePercent => {
                turn.clear_style_choice_pair(site, ordinal)
            }
            InlineTranslateKind::TranslateZ => turn.clear_style_choice(site, ordinal),
        };
        if matches!(value, exact_plan::Value::Option(None)) {
            return clear(turn);
        }
        if let Some(text) = value.as_str() {
            let trimmed = text.trim_matches(['\t', '\n', '\u{c}', '\r', ' ']);
            if trimmed.eq_ignore_ascii_case("none") {
                return clear(turn);
            }
            if let Some((px, pct, z)) = crate::computed::parse_translate_parts_open(text) {
                return match kind {
                    InlineTranslateKind::Translate => turn.set_style_choice_pair(
                        site,
                        ordinal,
                        [px[0].to_bits(), px[1].to_bits()],
                    ),
                    InlineTranslateKind::TranslatePercent => turn.set_style_choice_pair(
                        site,
                        ordinal,
                        [pct[0].to_bits(), pct[1].to_bits()],
                    ),
                    InlineTranslateKind::TranslateZ => {
                        turn.set_style_choice(site, ordinal, z.to_bits())
                    }
                };
            }
        }
        let parse = self
            .dynamic
            .as_ref()
            .ok_or(exact_core::CoreFault::InvalidPlan)?
            .parse;
        let Some(decl) = parse(plan, binding, value) else {
            // An invalid computed translate unsets all three rows. Report it once.
            value.as_str().ok_or(exact_core::CoreFault::InvalidPlan)?;
            if let (InlineTranslateKind::Translate, Some((journal, view))) = (kind, journal) {
                journal.push(format!("view {view}: invalid translate value; unset"));
            }
            return clear(turn);
        };
        match (kind, decl) {
            (_, Declaration::Clear) => clear(turn),
            (
                InlineTranslateKind::Translate,
                Declaration::Paint(PaintOp {
                    field: PaintField::Translate,
                    value: PaintValue::Pair(pair),
                    ..
                }),
            )
            | (
                InlineTranslateKind::TranslatePercent,
                Declaration::Paint(PaintOp {
                    field: PaintField::TranslatePercent,
                    value: PaintValue::Pair(pair),
                    ..
                }),
            ) => turn.set_style_choice_pair(site, ordinal, pair),
            (
                InlineTranslateKind::TranslateZ,
                Declaration::Paint(PaintOp {
                    field: PaintField::TranslateZ,
                    value: PaintValue::Points(bits),
                    ..
                }),
            ) => turn.set_style_choice(site, ordinal, bits),
            _ => Err(exact_core::CoreFault::InvalidPlan),
        }
    }

    pub(crate) fn choice_index(
        &self,
        plan: &Plan,
        declaration: u32,
        field: u16,
        value: &exact_plan::Value,
    ) -> Option<u32> {
        if let Some(map) = self
            .regional
            .as_ref()
            .and_then(|r| r.choices.get(&(declaration, field)))
        {
            return match value {
                exact_plan::Value::Option(None) => map.none,
                exact_plan::Value::Number(n) => map.numbers.get(&n.to_bits()).copied(),
                s => s.as_str().and_then(|s| map.strings.get(s).copied()),
            };
        }
        self.dynamic
            .as_ref()?
            .intern(plan, declaration, field, value)
    }
}

pub type MetricLink = fn(
    &Plan,
    &exact_plan::BindingsRow,
    &exact_plan::Value,
    crate::StyleColumn,
) -> Option<Declaration>;

pub struct PaintUnit {
    pub prepare:
        fn(&Plan, StyleLink, Option<MetricLink>, Option<crate::StyleColumn>) -> Option<PaintRows>,
    #[cfg(not(exact_core_no_std))]
    pub(crate) rotation: Option<&'static crate::presentation::RotationChecks>,
    #[cfg(not(exact_core_no_std))]
    pub(crate) scale_origin:
        Option<fn(&Plan, &exact_plan::NodesRow, &exact_plan::BindingsRow) -> bool>,
    pub(crate) bind: Option<crate::computed::Bind>,
}
pub const FIXED: PaintUnit = fixed_with::<0>();
pub const BOUND: PaintUnit = bound_with::<0>();
/// [`FIXED`] for a plan that declares the rows with no unit `ROWS` names
/// ([`crate::unread_rows`]): the walk passes each by.
pub const fn fixed_with<const ROWS: u32>() -> PaintUnit {
    PaintUnit {
        prepare: prepare::<false, false, ROWS>,
        #[cfg(not(exact_core_no_std))]
        rotation: None,
        #[cfg(not(exact_core_no_std))]
        scale_origin: None,
        bind: None,
    }
}
/// [`BOUND`] for a plan that declares the rows with no unit `ROWS` names.
pub const fn bound_with<const ROWS: u32>() -> PaintUnit {
    PaintUnit {
        prepare: prepare::<true, false, ROWS>,
        bind: Some(bind::<ROWS>),
        ..FIXED
    }
}
/// [`BOUND`] with open dynamic paint parsing for the dynamic loader.
pub const fn dynamic_bound_with<const ROWS: u32>() -> PaintUnit {
    PaintUnit {
        prepare: prepare::<true, true, ROWS>,
        bind: Some(bind_dynamic::<ROWS>),
        ..FIXED
    }
}

fn declaration_bit(id: u32) -> u64 {
    1 << (id % u64::BITS)
}

fn read<'a, const BOUND: bool>(
    rows: &'a PaintRows,
    declaration: u32,
    row: &exact_core::scene_delta::TextNode,
    size: [f32; 2],
    core: &CoreSession,
) -> Option<PaintInputs<'a>> {
    if rows.declarations & declaration_bit(declaration) == 0 {
        return None;
    }
    let work = core.table_work();
    let basis = Basis { core, size, row };
    work.count(|c| c.entries_compared += 1);
    let entries = rows.entries.get(&declaration)?;
    let mut out = PaintInputs::default();
    for source in entries {
        work.count(|c| c.entries_compared += 1);
        let op = match source {
            Source::Fixed(op) => op,
            Source::Choice(key, choices) if BOUND => {
                let Some(op) = row
                    .properties
                    .style_choice(*key)
                    .and_then(|i| choices.get(i as usize))
                else {
                    continue;
                };
                op
            }
            Source::Regional { ordinal, ops } if BOUND => {
                let Some(op) = row.properties.style_choice(*ordinal).and_then(|i| {
                    rows.regional
                        .as_ref()?
                        .ops
                        .get(ops.clone())?
                        .get(i as usize)
                }) else {
                    continue;
                };
                op
            }
            Source::Dynamic { ordinal } if BOUND => {
                let Some(i) = row.properties.style_choice(*ordinal) else {
                    continue;
                };
                let Some(dynamic) = rows.dynamic.as_ref() else {
                    continue;
                };
                let ops = dynamic.ops.borrow();
                match ops.get(i as usize) {
                    Some(Op::Scalar(op) | Op::RootScalar(op)) => {
                        let op = *op;
                        drop(ops);
                        (op.apply)(&mut out, op.value, op.detail, basis);
                    }
                    Some(Op::Palette(p)) => out.symbol_palette = Some(p.clone()),
                    Some(Op::Gradient(g)) => out.gradient = g.clone(),
                    Some(Op::Shadows(s)) => {
                        let s = s.clone();
                        drop(ops);
                        out.owned_shadows = Some(s);
                    }
                    Some(Op::Anims(a)) => {
                        let a = a.clone();
                        drop(ops);
                        if a.is_exit() {
                            out.exit_anims = &[];
                            out.owned_exit_anims = Some(a);
                        } else {
                            out.enter_anims = &[];
                            out.owned_enter_anims = Some(a);
                        }
                    }
                    Some(Op::ClearAnims(exit)) => {
                        let exit = *exit;
                        drop(ops);
                        if exit {
                            out.exit_anims = &[];
                            out.owned_exit_anims = None;
                        } else {
                            out.enter_anims = &[];
                            out.owned_enter_anims = None;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            Source::InlineTranslate { ordinal, kind } if BOUND => {
                match kind {
                    InlineTranslateKind::Translate => {
                        if let Some(pair) = row.properties.style_choice_pair(*ordinal) {
                            out.translate =
                                Some([f32::from_bits(pair[0]), f32::from_bits(pair[1])]);
                        }
                    }
                    InlineTranslateKind::TranslatePercent => {
                        if let Some(pair) = row.properties.style_choice_pair(*ordinal) {
                            out.translate_percent =
                                Some([f32::from_bits(pair[0]), f32::from_bits(pair[1])]);
                        }
                    }
                    InlineTranslateKind::TranslateZ => {
                        if let Some(bits) = row.properties.style_choice(*ordinal) {
                            out.translate_z = Some(f32::from_bits(bits));
                        }
                    }
                }
                continue;
            }
            Source::Choice(..)
            | Source::Regional { .. }
            | Source::Dynamic { .. }
            | Source::InlineTranslate { .. } => {
                unreachable!("fixed paint contains only literals")
            }
        };
        match op {
            Op::Scalar(op) | Op::RootScalar(op) => (op.apply)(&mut out, op.value, op.detail, basis),
            Op::Palette(p) => out.symbol_palette = Some(p.clone()),
            Op::Gradient(g) => out.gradient = g.clone(),
            Op::Shadows(s) => (s.read)(s, &mut out),
            Op::Anims(a) => (a.read)(a, &mut out),
            Op::ClearAnims(exit) => {
                if *exit {
                    out.exit_anims = &[];
                    out.owned_exit_anims = None;
                } else {
                    out.enter_anims = &[];
                    out.owned_enter_anims = None;
                }
            }
            Op::Empty => {}
        }
    }
    Some(out)
}

type Literal<'a> = exact_core::style_ir::literal::Literal<'a>;

#[derive(Default)]
struct Regional {
    choices: BTreeMap<(u32, u16), Choices>,
    ops: Vec<Op>,
}
impl Regional {
    fn add(&mut self, declaration: u32, ordinal: u16, choices: Choices, ops: Vec<Op>) -> Source {
        let start = self.ops.len();
        self.ops.extend(ops);
        self.choices.insert((declaration, ordinal), choices);
        Source::Regional {
            ordinal,
            ops: start..self.ops.len(),
        }
    }
}
impl PaintRows {
    pub(crate) fn reads_body(&self, id: u32) -> bool {
        let reads = |op: &Op| matches!(op, Op::RootScalar(_));
        self.entries.get(&id).is_some_and(|sources| {
            sources.iter().any(|source| match source {
                Source::Fixed(op) => reads(op),
                Source::Choice(_, ops) => ops.iter().any(reads),
                Source::Regional { ops, .. } => self
                    .regional
                    .as_ref()
                    .is_some_and(|r| r.ops[ops.clone()].iter().any(reads)),
                Source::Dynamic { ordinal } => crate::vocab::StyleId::from_bit(u32::from(*ordinal))
                    .is_some_and(|id| matches!(field(id.name()), Some(PaintField::Corner(_)))),
                Source::InlineTranslate { .. } => false,
            })
        })
    }
    fn link_body_paint(&self, core: &mut CoreSession, order: &[exact_plan::NodesId]) {
        let declarations: alloc::collections::BTreeSet<_> = self
            .entries
            .keys()
            .copied()
            .filter(|&id| self.reads_body(id))
            .collect();
        if declarations.is_empty() {
            core.clear_body_paint();
            return;
        }
        let slots: alloc::collections::BTreeSet<_> = order
            .iter()
            .enumerate()
            .filter(|(_, id)| declarations.contains(&id.0))
            .map(|(i, _)| i as u32)
            .collect();
        core.link_body_paint(move |slot, declaration| match declaration {
            Some(id) => declarations.contains(&id),
            None => slots.contains(&slot),
        });
    }
    pub(crate) fn has_regional(&self) -> bool {
        self.regional.is_some() || self.dynamic.is_some()
    }

    pub(crate) fn regional_choice(
        &self,
        plan: &Plan,
        declaration: u32,
        ordinal: u16,
        value: Literal<'_>,
    ) -> Option<u32> {
        if let Some(choices) = self
            .regional
            .as_ref()
            .and_then(|r| r.choices.get(&(declaration, ordinal)))
        {
            return match value {
                Literal::Number(n) => choices.numbers.get(&n.to_bits()),
                Literal::Str(s) => choices.strings.get(s),
                Literal::Bool(_) => None,
            }
            .copied();
        }
        let val = match value {
            Literal::Number(n) => exact_plan::Value::Number(n),
            Literal::Str(s) => exact_plan::Value::str(s),
            Literal::Bool(b) => exact_plan::Value::Bool(b),
        };
        self.dynamic
            .as_ref()?
            .intern(plan, declaration, ordinal, &val)
    }
}
#[derive(Default)]
struct Choices {
    none: Option<u32>,
    numbers: BTreeMap<u64, u32>,
    strings: BTreeMap<String, u32>,
}
impl crate::BoundStyle for Choices {
    fn publish(
        &self,
        _: &Plan,
        _: Option<&PaintRows>,
        turn: &mut exact_core::Turn<'_>,
        site: exact_core::SlotId,
        field: exact_core::scene_delta::Field,
        value: &exact_plan::Value,
        _: &mut Vec<String>,
        _: u32,
    ) -> Result<(), exact_core::CoreFault> {
        let exact_core::scene_delta::Field::HostStyle(field) = field else {
            return Err(exact_core::CoreFault::InvalidPlan);
        };
        let index = match value {
            exact_plan::Value::Option(None) => self.none.as_ref(),
            exact_plan::Value::Number(n) => self.numbers.get(&n.to_bits()),
            s => s.as_str().and_then(|s| self.strings.get(s)),
        }
        .ok_or(exact_core::CoreFault::InvalidPlan)?;
        turn.set_style_choice(site, field, *index)
    }
}

struct DynamicChoice(exact_plan::BindingsRow);

impl crate::BoundStyle for DynamicChoice {
    fn publish(
        &self,
        plan: &Plan,
        paint: Option<&PaintRows>,
        turn: &mut exact_core::Turn<'_>,
        site: exact_core::SlotId,
        field: exact_core::scene_delta::Field,
        value: &exact_plan::Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), exact_core::CoreFault> {
        let exact_core::scene_delta::Field::HostStyle(ordinal) = field else {
            return Err(exact_core::CoreFault::InvalidPlan);
        };
        if let Some(kind) = inline_translate_kind(ordinal) {
            return paint
                .ok_or(exact_core::CoreFault::InvalidPlan)?
                .publish_inline_translate(
                    plan,
                    &self.0,
                    ordinal,
                    kind,
                    value,
                    turn,
                    site,
                    Some((journal, view)),
                );
        }
        let idx = paint
            .and_then(|rows| rows.intern_binding(plan, &self.0, value))
            .ok_or(exact_core::CoreFault::InvalidPlan)?;
        turn.set_style_choice(site, ordinal, idx)
    }
}
fn choices<const ROWS: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    parse: StyleLink,
) -> Option<(Choices, Vec<Op>)> {
    let mut keys = Choices::default();
    let mut declarations = Vec::new();
    for (v, d) in crate::guarded_forms::<ROWS>(p, b, parse)? {
        if !matches!(
            d,
            Declaration::Paint(_)
                | Declaration::Palette(_)
                | Declaration::Gradient(_)
                | Declaration::Shadows(_)
                | Declaration::EmptyShadow
                | Declaration::KeyframeAnims(_)
                | Declaration::EmptyAnim(_)
                | Declaration::PlaceholderColour(_)
                | Declaration::Clear
        ) {
            return None;
        }
        // Equivalent input spellings select the same published row.
        let i = declarations
            .iter()
            .position(|op| op == &d)
            .unwrap_or_else(|| {
                declarations.push(d);
                declarations.len() - 1
            });
        let i = u32::try_from(i).ok()?;
        match v {
            exact_plan::Value::Option(None) => keys.none = Some(i),
            exact_plan::Value::Number(n) => {
                keys.numbers.insert(n.to_bits(), i);
            }
            s => {
                let raw = s.as_str()?;
                keys.strings.insert(raw.to_owned(), i);
                if let Some(resolved) = crate::theme::fixed_literal(p, raw) {
                    keys.strings.entry(resolved.to_owned()).or_insert(i);
                }
            }
        }
    }
    Some((
        keys,
        declarations
            .into_iter()
            .map(Op::from)
            .collect::<Option<_>>()?,
    ))
}
fn bind<const ROWS: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    parse: StyleLink,
) -> Option<Box<dyn crate::BoundStyle>> {
    Some(Box::new(choices::<ROWS>(p, b, parse)?.0))
}

fn bind_dynamic<const ROWS: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    parse: StyleLink,
) -> Option<Box<dyn crate::BoundStyle>> {
    if let Some((keys, _)) = choices::<ROWS>(p, b, parse) {
        return Some(Box::new(keys));
    }
    let is_open = crate::code::guarded_values::<ROWS>(p, b, |_| Some(())).is_none();
    let key = crate::binding_name(b);
    let paint_rule = is_open
        && crate::support::lookup(&key).is_some_and(|r| {
            matches!(
                r,
                crate::support::Lower::Paint(_) | crate::support::Lower::PlaceholderColour
            )
        });
    paint_rule.then(|| Box::new(DynamicChoice(*b)) as Box<dyn crate::BoundStyle>)
}

/// Each declaration has one winning operand per physical field. Repeated mounts share
/// the constants. A bound row holds its selected alternative in the committed reader.
/// `ROWS` are the rows with no unit the plan may declare, the bits of
/// [`crate::UNREAD_ROWS`] its product selects.
fn prepare<const BOUND: bool, const DYNAMIC: bool, const ROWS: u32>(
    p: &Plan,
    parse: StyleLink,
    metric: Option<MetricLink>,
    column: Option<crate::StyleColumn>,
) -> Option<PaintRows> {
    let mut rows = HashMap::new();
    let mut regional = None::<Box<Regional>>;
    let mut dynamic = None::<Box<DynamicPaint>>;
    let mut scoped = false;
    for (i, node) in p.nodes.iter().enumerate() {
        let mut winners = BTreeMap::new();
        for id in node.bindings.iter() {
            let b = p.binding(id);
            // The table says which rows are read: one with no unit has no literal made
            // of it, and no parser is asked about it.
            if b.kind != BindingKind::Style || crate::support::unread_style::<ROWS>(b.id) {
                continue;
            }
            scoped |= b.id == crate::vocab::StyleId::ColorScheme as u16
                || b.id == crate::vocab::StyleId::AccentColor as u16;
            let source = if let Some(v) = crate::literal_value(p, &b) {
                let resolved = v
                    .as_str()
                    .and_then(|name| crate::theme::any_token(p, name))
                    .map(exact_plan::Value::str);
                let effective = resolved.as_ref().unwrap_or(&v);
                metric
                    .zip(column)
                    .and_then(|(m, col)| m(p, &b, effective, col))
                    .or_else(|| parse(p, &b, effective))
                    .and_then(Op::from)
                    .map(Source::Fixed)
            } else if BOUND {
                choices::<ROWS>(p, &b, parse)
                    .map(|(choices, ops)| {
                        if node.arm.is_some() || !p.regions.is_empty() {
                            regional
                                .get_or_insert_with(Default::default)
                                .add(i as u32, b.id, choices, ops)
                        } else {
                            Source::Choice(b.id, ops)
                        }
                    })
                    .or_else(|| {
                        if !DYNAMIC
                            || crate::code::guarded_values::<ROWS>(p, &b, |_| Some(())).is_some()
                        {
                            return None;
                        }
                        let key = crate::binding_name(&b);
                        let is_paint = crate::support::lookup(&key).is_some_and(|r| {
                            matches!(
                                r,
                                crate::support::Lower::Paint(_)
                                    | crate::support::Lower::PlaceholderColour
                            )
                        });
                        if !is_paint {
                            return None;
                        }
                        let dyn_paint = dynamic.get_or_insert_with(|| {
                            Box::new(DynamicPaint {
                                parse,
                                bindings: BTreeMap::new(),
                                ops: Default::default(),
                                keys: Default::default(),
                            })
                        });
                        dyn_paint.bindings.insert((i as u32, b.id), b);
                        if let Some(kind) = inline_translate_kind(b.id) {
                            Some(Source::InlineTranslate {
                                ordinal: b.id,
                                kind,
                            })
                        } else {
                            Some(Source::Dynamic { ordinal: b.id })
                        }
                    })
            } else {
                None
            };
            if let Some(source) = source {
                winners.insert(b.id, source);
            }
        }
        winners.retain(|_, s| !matches!(s, Source::Fixed(Op::Empty | Op::ClearAnims(_))));
        if !winners.is_empty() {
            rows.insert(i as u32, winners.into_values().collect());
        }
    }
    (!rows.is_empty()).then(|| PaintRows {
        link_body: if ROWS & crate::ROOT_FONT != 0 {
            Some(PaintRows::link_body_paint)
        } else {
            None
        },
        scoped,
        declarations: rows.keys().fold(0, |bits, &id| bits | declaration_bit(id)),
        entries: rows,
        regional,
        dynamic,
        read: read::<BOUND>,
    })
}

/// The core and the fixed operands shared by its mounted rows. A snapshot holds its
/// own bound choices, so reading it can never observe a later edit's operand.
pub struct Reader<'a> {
    pub(crate) windows: Option<crate::state::WindowReader<'a>>,
    pub(crate) core: &'a exact_core::CoreSession,
    pub(crate) paint: Option<&'a PaintRows>,
}
impl core::ops::Deref for Reader<'_> {
    type Target = exact_core::CoreSession;
    fn deref(&self) -> &Self::Target {
        self.core
    }
}
impl<'a> Reader<'a> {
    pub fn has_canvas_colour_scopes(&self) -> bool {
        self.paint.is_some_and(|paint| paint.scoped)
    }

    pub fn list_generation(&self, id: exact_core::SlotId) -> Option<u32> {
        self.windows?.generation(self.core, id)
    }
    /// The list's outstanding placement request (LLP 1172.002.001).
    pub fn list_request(&self, id: exact_core::SlotId) -> Option<crate::PlacementRequest> {
        self.windows?.request(id)
    }
    pub fn list_total_count(&self, id: exact_core::SlotId) -> Option<u32> {
        self.windows?.total_count(id)
    }
    pub fn paint(
        &self,
        declaration: u32,
        row: &exact_core::scene_delta::TextNode,
        size: [f32; 2],
    ) -> Option<PaintInputs<'a>> {
        let paint = self.paint?;
        (paint.read)(paint, declaration, row, size, self.core)
    }
}
