//! Host-installed CSS math and environment length resolution (`min()`, `max()`,
//! `clamp()`, `env()`). Unlinked products (such as `#![no_std]` `hello`) carry
//! `math: None` and link zero bytes of comparison-tree evaluation.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::{
    layout_seam::{FontCalculation, LayoutEnv},
    style_ir::{BodyFont, ComputedStyle, StyleValue},
};
pub use exact_layout::{
    AuthoredPercentage, CalcExpression, CalcFunction, CalcId, CalcOperator, CalcValue, LengthValue,
};

/// Resolve a host-interned CSS math/environment expression (`StyleValue::Math(id)`).
/// Arguments: `(id, env, signed, intern)`.
/// Returning `None` means the expression is undefined at computed-value time (e.g.
/// an undefined `viewport-segment-*`), so the property takes its initial value.
pub type MathResolver =
    fn(u32, MathEnv<'_>, bool, &mut dyn FnMut(CalcValue) -> CalcId) -> Option<LengthValue>;

/// A box observes the overlap at its own position. The document remains
/// immutable even when one expression combines both kinds of inset.
pub struct MathEnv<'a> {
    document: &'a LayoutEnv,
    input_px: f64,
    root_font: f32,
    font: Option<(f32, &'a Cell<FontCalculation>)>,
    local: [i32; 5],
    regional: Option<&'a [[i32; 4]; 5]>,
    extension: [i32; 4],
    container: [Option<i32>; 2],
    read: Option<&'a Cell<InsetReads>>,
}

impl<'a> From<&'a LayoutEnv> for MathEnv<'a> {
    fn from(document: &'a LayoutEnv) -> Self {
        Self {
            document,
            input_px: 0.,
            root_font: BodyFont::default().points(),
            font: None,
            local: [0; 5],
            regional: None,
            extension: [0; 4],
            container: [None; 2],
            read: None,
        }
    }
}

impl core::ops::Deref for MathEnv<'_> {
    type Target = LayoutEnv;
    fn deref(&self) -> &LayoutEnv {
        self.document
    }
}

// Track sources while evaluating the existing expression, including both
// arms of comparisons. The used length comes from the accepted fragment.
#[derive(Clone, Copy, Default)]
struct InsetReads {
    window: u8,
    local_edges: u8,
    region_credit: [i32; 4],
    region_edges: u8,
    view_edges: u16,
    container: bool,
}

impl MathEnv<'_> {
    fn viewport_length(&self, axis: ViewportAxis, amount: f64) -> f64 {
        if let Some((_, reads)) = self.font {
            reads.set(FontCalculation {
                reads_viewport: true,
                ..reads.get()
            });
        }
        f64::from(vp_basis(axis, self.viewport)) * amount / 100.
    }

    fn rem(&self, amount: f64) -> f64 {
        if let Some((_, reads)) = self.font {
            reads.set(FontCalculation {
                reads_root: true,
                ..reads.get()
            });
        }
        f64::from(self.root_font) * amount
    }

    fn font_percent(&self, amount: f64) -> Option<f64> {
        let (parent, reads) = self.font?;
        reads.set(FontCalculation {
            reads_parent: true,
            ..reads.get()
        });
        Some(f64::from(parent) * amount / 100.)
    }

    fn container_length(&self, axis: ViewportAxis, n: f64) -> f64 {
        if let Some(read) = self.read {
            let mut sources = read.get();
            sources.container = true;
            read.set(sources);
        }
        let size = core::array::from_fn(|i| {
            self.container[i].map_or(self.viewport[i], |v| v as f32 / 64.)
        });
        f64::from(vp_basis(axis, size)) * n / 100.
    }

    fn window_edge(&self, edge: u8) -> Option<f64> {
        let value = *self.safe_area.get(usize::from(edge))?;
        if let Some(read) = self.read {
            let mut sources = read.get();
            sources.window |= 1 << edge;
            read.set(sources);
        }
        Some(f64::from(value))
    }

    fn edge_depth(&self, edge: u8) -> Option<f64> {
        if edge >= 4 {
            return None;
        }
        self.depth(edge)
    }

    fn window_inset(&self, screen: bool, edge: u8, fallback: Option<f32>) -> Option<f64> {
        let band = if screen {
            self.screen
        } else {
            self.window_content
        };
        Some(f64::from(match band {
            Some(values) => *values.get(usize::from(edge))?,
            None => fallback?,
        }))
    }

    fn title_bar(&self, var: u8, fallback: Option<(f32, f32)>) -> Option<CalcExpression> {
        let (percent, px) = match self.titlebar_area {
            Some(area) => (0., *area.get(usize::from(var))?),
            None => fallback?,
        };
        Some(linear(f64::from(percent), f64::from(px)))
    }

    fn region_depth(&self, region: u8, edge: u8) -> Option<f64> {
        let edge = usize::from(edge);
        let extension = *self.extension.get(edge)?;
        let value = match self.regional {
            Some(bands) => (bands.get(usize::from(region))?[edge] - extension).max(0),
            None if region < 5 => 0,
            None => return None,
        };
        if let Some(read) = self.read {
            let mut sources = read.get();
            sources.region_credit[edge] = sources.region_credit[edge].max(value);
            sources.region_edges |= 1 << edge;
            if region != 0 {
                sources.view_edges |= 1 << (4 * usize::from(region - 1) + edge);
            }
            read.set(sources);
        }
        Some(f64::from(value) / 64.)
    }

    fn depth(&self, edge: u8) -> Option<f64> {
        if let Some(read) = self.read {
            let mut sources = read.get();
            sources.local_edges |= 1 << edge;
            read.set(sources);
        }
        Some(f64::from(*self.local.get(usize::from(edge))?) / 64.)
    }
}

/// Viewport axis for `#![no_std]` static CSS math tables (`O5`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportAxis {
    Width,
    Height,
    Min,
    Max,
}

/// Compact `#![no_std]`-compatible immutable expression IR emitted into generated
/// products that author CSS math/viewport/environment lengths (`P9`, `O5`).
///
/// Composite nodes store `(start, len)` subslice ranges into the same static
/// `&[MathOp]` slice; the root expression for `StyleValue::Math(id)` (`1..=k`)
/// lives at `roots[id - 1]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MathOp {
    Auto,
    /// One finite px value supplied by the mounted binding.
    InputPx,
    Points(f32),
    Percent(f32),
    Number(f64),
    Calc(f32, f32),
    Env(u8, f32),
    Viewport(ViewportAxis, f32),
    Rem(f64),
    Px(f64),
    PercentF64(f64),
    ViewportF64(ViewportAxis, f64),
    Container(ViewportAxis, f64),
    EnvInset(u8),
    LocalInset(u8),
    /// A region clipped to this box by the nearest content owner.
    LocalRegion(u8, u8),
    /// Display (true) or content layout rect (false), physical edge and optional fallback.
    WindowInset(bool, u8, Option<f32>),
    KeyboardBottom,
    /// `env(-exact-<region>-inset-<edge>)`: `(region 0..5, edge 0..4)`.
    Region(u8, u8),
    /// `env(-exact-<region>-inset-<edge>) + plus`: compact form `(region, edge, plus)`.
    RegionPlus(u8, u8, f32),
    /// `env(viewport-segment-<var> <x> <y>)`: `(var 0..6, x, y)`.
    /// `var`: `0=width, 1=height, 2=top, 3=left, 4=bottom, 5=right`.
    Segment(u8, u8, u8),
    /// `env(viewport-segment-<var> <x> <y>) + plus`: compact form `(var, x, y, plus)`.
    SegmentPlus(u8, u8, u8, f32),
    /// Index into `[x, y, width, height]` and optional `(percent, px)` fallback.
    TitleBar(u8, Option<(f32, f32)>),
    Sum(u16, u16),
    Product(u16, u16),
    Negate(u16),
    Invert(u16),
    Min(u16, u16),
    Max(u16, u16),
    /// `(min_idx, val_idx, max_idx)` where `u16::MAX` represents CSS `none`.
    Clamp(u16, u16, u16),
}

/// Immutable per-product math expression table emitted only when a plan uses
/// `StyleValue::Math(_)` (`P9`: 0 B when unused).
#[derive(Clone, Copy, Debug)]
pub struct MathTable {
    pub roots: &'static [u16],
    pub ops: &'static [MathOp],
}

const MAX_CALC_PX: f64 = 33_554_432.0;

#[inline]
fn narrow_px(v: f64) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-MAX_CALC_PX, MAX_CALC_PX) as f32 + 0.0
    }
}

#[inline]
fn clamp_px(v: f32, signed: bool) -> Option<LengthValue> {
    if !v.is_finite() {
        return None;
    }
    Some(LengthValue::Px(if signed { v } else { v.max(0.0) }))
}

#[inline]
fn vp_basis(axis: ViewportAxis, vp: [f32; 2]) -> f32 {
    match axis {
        ViewportAxis::Width => vp[0],
        ViewportAxis::Height => vp[1],
        ViewportAxis::Min => vp[0].min(vp[1]),
        ViewportAxis::Max => vp[0].max(vp[1]),
    }
}

#[inline]
fn segment_wide(env: &LayoutEnv, var: u8, x: u8, y: u8) -> Option<f64> {
    let rect = env.fold.segment(x, y)?;
    Some(match var {
        0 => f64::from(rect.width),
        1 => f64::from(rect.height),
        2 => f64::from(rect.y),
        3 => f64::from(rect.x),
        4 => f64::from(rect.y) + f64::from(rect.height),
        5 => f64::from(rect.x) + f64::from(rect.width),
        _ => return None,
    })
}

#[inline]
fn pick_f64(a: f64, b: f64, max: bool) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    let a_first = if a == b {
        a.is_sign_negative() != max
    } else {
        (a < b) != max
    };
    if a_first {
        a
    } else {
        b
    }
}

fn eval_scalar(ops: &[MathOp], idx: u16, env: &MathEnv<'_>) -> Option<f64> {
    let op = *ops.get(usize::from(idx))?;
    match op {
        MathOp::InputPx => Some(env.input_px),
        MathOp::Px(v) | MathOp::Number(v) => Some(v),
        MathOp::Points(v) => Some(f64::from(v)),
        MathOp::Rem(v) => Some(env.rem(v)),
        MathOp::Viewport(axis, n) => Some(env.viewport_length(axis, f64::from(n))),
        MathOp::Container(axis, n) => Some(env.container_length(axis, n)),
        MathOp::ViewportF64(axis, n) => Some(env.viewport_length(axis, n)),
        MathOp::Env(edge, plus) => Some(env.window_edge(edge)? + f64::from(plus)),
        MathOp::LocalInset(edge) => env.edge_depth(edge),
        MathOp::WindowInset(screen, edge, fallback) => env.window_inset(screen, edge, fallback),
        MathOp::LocalRegion(region, edge) => env.region_depth(region, edge),
        MathOp::KeyboardBottom => env.depth(4),
        MathOp::EnvInset(edge) => Some(env.window_edge(edge)?),
        MathOp::Region(region, edge) => Some(f64::from(env.regions.inset_or(
            region,
            edge,
            env.safe_area,
        )?)),
        MathOp::RegionPlus(region, edge, plus) => {
            Some(f64::from(env.regions.inset_or(region, edge, env.safe_area)?) + f64::from(plus))
        }
        MathOp::Segment(var, x, y) => segment_wide(env, var, x, y),
        MathOp::SegmentPlus(var, x, y, plus) => {
            Some(segment_wide(env, var, x, y)? + f64::from(plus))
        }
        MathOp::TitleBar(var, fallback) => Some(env.title_bar(var, fallback)?.px),
        MathOp::Sum(start, len) => {
            let mut total = 0.0;
            for i in start..start.checked_add(len)? {
                total += eval_scalar(ops, i, env)?;
            }
            Some(total)
        }
        MathOp::Product(start, len) => {
            let mut total = 1.0;
            for i in start..start.checked_add(len)? {
                total *= eval_scalar(ops, i, env)?;
            }
            Some(total)
        }
        MathOp::Negate(inner) => Some(-eval_scalar(ops, inner, env)?),
        MathOp::Invert(inner) => Some(1.0 / eval_scalar(ops, inner, env)?),
        MathOp::Min(start, len) | MathOp::Max(start, len) => {
            let is_max = matches!(op, MathOp::Max(..));
            let mut out: Option<f64> = None;
            for i in start..start.checked_add(len)? {
                let v = eval_scalar(ops, i, env)?;
                out = Some(out.map_or(v, |o| pick_f64(o, v, is_max)));
            }
            out
        }
        MathOp::Clamp(lo, val, hi) => {
            let mut v = eval_scalar(ops, val, env)?;
            if hi != u16::MAX {
                v = pick_f64(v, eval_scalar(ops, hi, env)?, false);
            }
            if lo != u16::MAX {
                v = pick_f64(eval_scalar(ops, lo, env)?, v, true);
            }
            Some(v)
        }
        MathOp::Percent(p) => env.font_percent(f64::from(p)),
        MathOp::PercentF64(p) => env.font_percent(p),
        MathOp::Calc(p, px) => Some(env.font_percent(f64::from(p))? + f64::from(px)),
        MathOp::Auto => None,
    }
}

pub fn eval_font_ops(
    ops: &[MathOp],
    root: u16,
    input_px: f64,
    viewport: [f32; 2],
    root_font: f32,
    parent: f32,
) -> Option<FontCalculation> {
    let document = LayoutEnv {
        viewport,
        ..LayoutEnv::default()
    };
    let reads = Cell::new(FontCalculation::default());
    let env = MathEnv {
        input_px,
        root_font,
        font: Some((parent, &reads)),
        ..MathEnv::from(&document)
    };
    let points = narrow_px(eval_scalar(ops, root, &env)?).max(0.);
    Some(FontCalculation {
        points,
        ..reads.get()
    })
}

impl MathTable {
    pub fn font(
        &self,
        id: u32,
        input_px: f64,
        viewport: [f32; 2],
        root_font: f32,
        parent: f32,
    ) -> Option<FontCalculation> {
        let root = *self.roots.get(id.checked_sub(1)? as usize)?;
        eval_font_ops(self.ops, root, input_px, viewport, root_font, parent)
    }
}

#[inline]
fn linear(percent: f64, px: f64) -> CalcExpression {
    CalcExpression {
        px,
        fraction: percent / 100.,
        percent: AuthoredPercentage::from_basis_points(0),
    }
}

#[inline]
fn linear_px(px: f64) -> CalcValue {
    CalcValue::Linear(linear(0., px))
}

fn eval_calc(ops: &[MathOp], idx: u16, env: &MathEnv<'_>) -> Option<CalcValue> {
    let op = *ops.get(usize::from(idx))?;
    match op {
        MathOp::InputPx => Some(linear_px(env.input_px)),
        MathOp::Px(v) => Some(linear_px(v)),
        MathOp::Points(v) => Some(linear_px(f64::from(v))),
        MathOp::Percent(p) => Some(CalcValue::Linear(linear(f64::from(p), 0.))),
        MathOp::PercentF64(p) => Some(CalcValue::Linear(linear(p, 0.))),
        MathOp::Number(v) => Some(CalcValue::Number(v)),
        MathOp::Rem(v) => Some(linear_px(env.rem(v))),
        MathOp::Viewport(axis, n) => Some(linear_px(
            f64::from(vp_basis(axis, env.viewport)) * f64::from(n) / 100.0,
        )),
        MathOp::Container(axis, n) => Some(linear_px(env.container_length(axis, n))),
        MathOp::ViewportF64(axis, n) => Some(linear_px(
            f64::from(vp_basis(axis, env.viewport)) * n / 100.0,
        )),
        MathOp::Env(edge, plus) => Some(linear_px(env.window_edge(edge)? + f64::from(plus))),
        MathOp::LocalInset(edge) => Some(linear_px(env.edge_depth(edge)?)),
        MathOp::WindowInset(screen, edge, fallback) => {
            Some(linear_px(env.window_inset(screen, edge, fallback)?))
        }
        MathOp::LocalRegion(region, edge) => Some(linear_px(env.region_depth(region, edge)?)),
        MathOp::KeyboardBottom => Some(linear_px(env.depth(4)?)),
        MathOp::EnvInset(edge) => Some(linear_px(env.window_edge(edge)?)),
        MathOp::Region(region, edge) => Some(linear_px(f64::from(env.regions.inset_or(
            region,
            edge,
            env.safe_area,
        )?))),
        MathOp::RegionPlus(region, edge, plus) => Some(linear_px(
            f64::from(env.regions.inset_or(region, edge, env.safe_area)?) + f64::from(plus),
        )),
        MathOp::Segment(var, x, y) => Some(linear_px(segment_wide(env, var, x, y)?)),
        MathOp::SegmentPlus(var, x, y, plus) => {
            Some(linear_px(segment_wide(env, var, x, y)? + f64::from(plus)))
        }
        MathOp::TitleBar(var, fallback) => Some(CalcValue::Linear(env.title_bar(var, fallback)?)),
        MathOp::Calc(p, v) => Some(CalcValue::Linear(linear(f64::from(p), f64::from(v)))),
        MathOp::Sum(start, len) => {
            let end = start.checked_add(len)?;
            if start >= end {
                return None;
            }
            let mut acc = eval_calc(ops, start, env)?;
            for i in (start + 1)..end {
                let rhs = eval_calc(ops, i, env)?;
                acc = CalcValue::binary(CalcOperator::Add, acc, rhs).ok()?;
            }
            Some(acc)
        }
        MathOp::Product(start, len) => {
            let end = start.checked_add(len)?;
            if start >= end {
                return None;
            }
            let mut acc = eval_calc(ops, start, env)?;
            for i in (start + 1)..end {
                let rhs = eval_calc(ops, i, env)?;
                acc = CalcValue::binary(CalcOperator::Multiply, acc, rhs).ok()?;
            }
            Some(acc)
        }
        MathOp::Negate(inner) => {
            let v = eval_calc(ops, inner, env)?;
            CalcValue::binary(CalcOperator::Multiply, CalcValue::Number(-1.0), v).ok()
        }
        MathOp::Invert(inner) => {
            let v = eval_calc(ops, inner, env)?;
            CalcValue::binary(CalcOperator::Divide, CalcValue::Number(1.0), v).ok()
        }
        MathOp::Min(start, len) | MathOp::Max(start, len) => {
            let end = start.checked_add(len)?;
            let func = if matches!(op, MathOp::Min(..)) {
                CalcFunction::Min
            } else {
                CalcFunction::Max
            };
            let mut args = Vec::with_capacity(usize::from(len));
            for i in start..end {
                args.push(eval_calc(ops, i, env)?);
            }
            CalcValue::compare(func, args).ok()
        }
        MathOp::Clamp(lo, val, hi) => {
            let v = eval_calc(ops, val, env)?;
            match (lo != u16::MAX, hi != u16::MAX) {
                (true, true) => CalcValue::compare(
                    CalcFunction::Clamp,
                    vec![eval_calc(ops, lo, env)?, v, eval_calc(ops, hi, env)?],
                )
                .ok(),
                (true, false) => {
                    CalcValue::compare(CalcFunction::Max, vec![eval_calc(ops, lo, env)?, v]).ok()
                }
                (false, true) => {
                    CalcValue::compare(CalcFunction::Min, vec![v, eval_calc(ops, hi, env)?]).ok()
                }
                (false, false) => Some(v),
            }
        }
        MathOp::Auto => None,
    }
}

/// Evaluate a slice of `MathOp`s rooted at `root` under `env` (`#![no_std]`, single
/// evaluator shared by dynamic `exact-core-link` and static `MathTable`, `P11`).
pub fn eval_ops<'a>(
    ops: &[MathOp],
    root: u16,
    env: impl Into<MathEnv<'a>>,
    signed: bool,
    intern_calc: &mut dyn FnMut(CalcValue) -> CalcId,
) -> Option<LengthValue> {
    let env = &env.into();
    let op = *ops.get(usize::from(root))?;
    match op {
        MathOp::Auto => Some(LengthValue::Auto),
        MathOp::Points(v) => clamp_px(v, signed),
        MathOp::Percent(p) => {
            let scaled = f64::from(p) * 100.0;
            let bp = if scaled >= 0.0 {
                (scaled + 0.5) as i32
            } else {
                (scaled - 0.5) as i32
            };
            if (f64::from(bp) / 100.0) as f32 == p {
                Some(LengthValue::AuthoredPercent(
                    AuthoredPercentage::from_basis_points(bp),
                ))
            } else {
                Some(LengthValue::Percent(p / 100.0))
            }
        }
        MathOp::Calc(p, v) => {
            let expr = linear(f64::from(p), f64::from(v));
            let val = if signed {
                CalcValue::Linear(expr)
            } else {
                CalcValue::compare(
                    CalcFunction::Max,
                    vec![
                        CalcValue::Linear(CalcExpression::default()),
                        CalcValue::Linear(expr),
                    ],
                )
                .ok()?
            };
            Some(LengthValue::Calc(intern_calc(val)))
        }
        MathOp::Env(edge, plus) => {
            clamp_px(narrow_px(env.window_edge(edge)? + f64::from(plus)), signed)
        }
        MathOp::Region(region, edge) => clamp_px(
            narrow_px(f64::from(env.regions.inset_or(
                region,
                edge,
                env.safe_area,
            )?)),
            signed,
        ),
        MathOp::RegionPlus(region, edge, plus) => clamp_px(
            narrow_px(
                f64::from(env.regions.inset_or(region, edge, env.safe_area)?) + f64::from(plus),
            ),
            signed,
        ),
        MathOp::Segment(var, x, y) => clamp_px(narrow_px(segment_wide(env, var, x, y)?), signed),
        MathOp::SegmentPlus(var, x, y, plus) => clamp_px(
            narrow_px(segment_wide(env, var, x, y)? + f64::from(plus)),
            signed,
        ),
        MathOp::Viewport(axis, n) => clamp_px(vp_basis(axis, env.viewport) * n / 100.0, signed),
        _ => expression(ops, root, env, signed, intern_calc),
    }
}

// Evaluate all terms before narrowing a length or clamping a size.
fn expression(
    ops: &[MathOp],
    root: u16,
    env: &MathEnv<'_>,
    signed: bool,
    intern_calc: &mut dyn FnMut(CalcValue) -> CalcId,
) -> Option<LengthValue> {
    let calc = eval_calc(ops, root, env)?;
    if !calc.reads_basis() {
        let v = narrow_px(eval_scalar(ops, root, env)?);
        return clamp_px(v, signed);
    }
    let val = if signed {
        calc
    } else {
        CalcValue::compare(
            CalcFunction::Max,
            vec![CalcValue::Linear(CalcExpression::default()), calc],
        )
        .ok()?
    };
    Some(LengthValue::Calc(intern_calc(val)))
}

/// Evaluate an entry `id` (`1..=table.roots.len()`) from an immutable static
/// [`MathTable`] with exact parity to dynamic `exact-core-link::math::resolve`
/// (`#![no_std]`, zero `exact-kernel` dependency).
pub fn eval_table<'a>(
    table: &MathTable,
    id: u32,
    env: impl Into<MathEnv<'a>>,
    signed: bool,
    intern_calc: &mut dyn FnMut(CalcValue) -> CalcId,
) -> Option<LengthValue> {
    let root = *table.roots.get(id.checked_sub(1)? as usize)?;
    eval_ops(table.ops, root, env, signed, intern_calc)
}

// Only drivers with a box calculation need to retain and roll back its root.
pub(super) struct BoxMath {
    resolve: MathResolver,
    pub root: BodyFont,
    pub before: Option<BodyFont>,
}

/// Attach a CSS math/environment length resolver to a `CoreLayoutDriver` or terminal driver.
/// Non-core custom drivers (e.g. test doubles) are returned unchanged.
pub fn with_math(
    mut driver: Box<dyn LayoutDriver>,
    resolver: MathResolver,
) -> Result<Box<dyn LayoutDriver>, String> {
    let linked = || {
        Box::new(BoxMath {
            resolve: resolver,
            root: BodyFont::default(),
            before: None,
        })
    };
    if let Some(inner) =
        (&mut *driver as &mut dyn core::any::Any).downcast_mut::<CoreLayoutDriver>()
    {
        inner.math = Some(linked());
    } else if let Some(term) = (&mut *driver as &mut dyn core::any::Any)
        .downcast_mut::<crate::terminal::TerminalLayoutDriver>()
    {
        term.0.math = Some(linked());
    }
    Ok(driver)
}

pub(crate) fn has_math(style: &ComputedStyle) -> bool {
    let m = |v: StyleValue| matches!(v, StyleValue::Math(_) | StyleValue::MathPx(..));
    m(style.width)
        || m(style.height)
        || m(style.flex_basis)
        || style.limits.iter().flatten().copied().any(m)
        || style.insets.iter().copied().any(m)
        || style.padding.iter().copied().any(m)
        || style.margin.iter().copied().any(m)
        || style.gap.iter().copied().any(m)
}

impl CoreLayoutDriver {
    pub(crate) fn resolve_math(
        &mut self,
        id: u32,
        signed: bool,
        initial: LengthValue,
        padding: Option<usize>,
    ) -> Result<(LengthValue, Option<i32>), CoreFault> {
        self.resolve_before_extension((id, 0.), signed, initial, padding, [0; 4])
    }

    pub(super) fn resolve_before_extension(
        &mut self,
        (id, input_px): (u32, f64),
        signed: bool,
        initial: LengthValue,
        padding: Option<usize>,
        by: [i32; 4],
    ) -> Result<(LengthValue, Option<i32>), CoreFault> {
        let math = self.math.as_deref().ok_or(CoreFault::MalformedStyle)?;
        let vp = [
            self.viewport_space.width as f32 / 64.,
            self.viewport_space.height as f32 / 64.,
        ];
        let env = match self.env.as_deref() {
            Some(held) => LayoutEnv {
                viewport: if held.viewport[0] > 0.0 && held.viewport[1] > 0.0 {
                    held.viewport
                } else {
                    vp
                },
                ..*held
            },
            None => LayoutEnv {
                safe_area: [
                    self.safe_area[0] as f32 / 64.,
                    self.safe_area[1] as f32 / 64.,
                    self.safe_area[2] as f32 / 64.,
                    self.safe_area[3] as f32 / 64.,
                ],
                viewport: vp,
                ..LayoutEnv::default()
            },
        };
        let read = Cell::new(InsetReads::default());
        let slot = self.math_slot;
        let reader = slot.and_then(|s| self.observations.as_ref()?.readers.get(&s));
        let mut local = reader.map(|r| r.insets).unwrap_or_default();
        if by != [0; 4] {
            for i in 0..4 {
                local[i] = (local[i] - by[i]).max(0);
            }
            local[4] = (local[4] - by[2]).max(0);
        }
        let container = slot
            .and_then(|s| self.observations.as_ref()?.queries.get(&s).map(|q| q.size))
            .unwrap_or_default();
        let input = MathEnv {
            input_px,
            container,
            document: &env,
            root_font: math.root.points(),
            font: None,
            local,
            regional: reader.and_then(|r| r.regions.as_deref()),
            extension: by,
            read: Some(&read),
        };
        let resolved = (math.resolve)(id, input, signed, &mut |val| {
            self.job.intern_calc_value(val)
        });
        let sources = read.get();
        if sources.container {
            let slot = slot.ok_or(CoreFault::InvalidPlan)?;
            self.observe_query(slot);
        }
        if sources.local_edges != 0 || sources.region_edges != 0 {
            let slot = slot.ok_or(CoreFault::InvalidPlan)?;
            self.observe_reader(slot, sources.region_edges != 0, sources.view_edges);
        }
        let mut limit = 0;
        let mut matched = false;
        if let Some(edge) = padding {
            matched =
                (sources.local_edges | sources.window | sources.region_edges) & (1 << edge) != 0;
            if sources.window & (1 << edge) != 0 {
                limit = self.safe_area[edge];
            }
            if sources.local_edges & (1 << edge) != 0 {
                limit = limit.max(local[edge]);
            }
            // The part beyond the safe band is an ordinary layout margin.
            limit = limit.max(sources.region_credit[edge].min(local[edge]));
            if edge == 2 && sources.local_edges & (1 << 4) != 0 {
                matched = true;
                limit = limit.max(local[4]);
            }
        }
        Ok((resolved.unwrap_or(initial), matched.then_some(limit)))
    }

    pub(crate) fn update_safe_area(&mut self, values: [i32; 4]) -> Result<(), CoreFault> {
        let env = match self.env.as_deref() {
            Some(held) => LayoutEnv {
                safe_area: [
                    values[0] as f32 / 64.,
                    values[1] as f32 / 64.,
                    values[2] as f32 / 64.,
                    values[3] as f32 / 64.,
                ],
                ..*held
            },
            None => LayoutEnv {
                safe_area: [
                    values[0] as f32 / 64.,
                    values[1] as f32 / 64.,
                    values[2] as f32 / 64.,
                    values[3] as f32 / 64.,
                ],
                viewport: [
                    self.viewport_space.width as f32 / 64.,
                    self.viewport_space.height as f32 / 64.,
                ],
                ..LayoutEnv::default()
            },
        };
        self.update_env(&env)
    }

    pub(crate) fn commit_math(&mut self) {
        if let Some(math) = &mut self.math {
            math.before = None;
        }
    }

    pub(crate) fn rollback_math(&mut self) {
        if let Some(math) = &mut self.math {
            if let Some(root) = math.before.take() {
                math.root = root;
            }
        }
    }

    pub(crate) fn update_root_font(&mut self, root: BodyFont) -> Result<bool, CoreFault> {
        let Some(math) = &mut self.math else {
            return Ok(false);
        };
        if math.root == root {
            return Ok(false);
        }
        if self.txn_active {
            math.before.get_or_insert(math.root);
        }
        math.root = root;
        self.restyle_math_nodes()?;
        Ok(true)
    }

    pub(crate) fn update_env(&mut self, next: &LayoutEnv) -> Result<(), CoreFault> {
        let units = next.safe_area_units().ok_or(CoreFault::OutOfBounds)?;
        let env_changed = self.env.as_deref() != Some(next);
        let safe_changed = self.safe_area != units;
        if !env_changed && !safe_changed {
            return Ok(());
        }
        if self.txn_active {
            if self.safe_area_before.is_none() {
                self.safe_area_before = Some(self.safe_area);
            }
            if self.env_before.is_none() {
                self.env_before = Some(self.env.clone());
            }
        }
        self.safe_area = units;
        self.env = Some(Box::new(*next));
        self.restyle_math_nodes()
    }

    pub(crate) fn restyle_math_nodes(&mut self) -> Result<(), CoreFault> {
        if self.math.is_none() {
            return Ok(());
        }
        let slots: Vec<SlotId> = self
            .nodes
            .iter()
            .filter_map(|(bits, meta)| {
                (meta.key.is_some() && has_math(&meta.style)).then_some(SlotId {
                    slot: bits as u32,
                    generation: (bits >> 32) as u32,
                })
            })
            .collect();
        for slot in slots {
            let Some(meta) = self.nodes.find(&slot_key(slot)) else {
                continue;
            };
            let (Some(key), kind, style) = (meta.key, meta.kind, meta.style.clone()) else {
                continue;
            };
            let (_, box_style) = self.styled_for(slot, kind, &style)?;
            if self.job.tree().style(key) != &*box_style {
                self.job.txn_set_shared_style(key, box_style);
            }
        }
        Ok(())
    }
}
