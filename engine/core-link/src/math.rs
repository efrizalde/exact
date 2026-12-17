//! Intern and resolve CSS math and environment length expressions (`min()`,
//! `max()`, `clamp()`, `env()`) using `exact_kernel`'s parsed `Dimension` trees.
//!
//! Both dynamic `core-link` resolution and static `#![no_std]` `MathTable` emission
//! lower through [`lower_dimension`] and evaluate through the single shared
//! `exact_core_layout::math::eval_ops` evaluator (`P11`).
use exact_core::layout_seam::{LayoutDriver, LayoutEnv};
use exact_core_layout::math::{CalcId, CalcValue, LengthValue, MathOp};
use exact_kernel_style::style::{
    calc::{EnvTerm, Node, Unit},
    Dimension, Env, Rect,
};
use std::sync::{LazyLock, Mutex, Once};

/// Combine the statically linked reading with one live length. Operand roots
/// are adjacent in the math table, including when the first one has children.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Combine {
    Sum,
    Min,
    Max,
}

impl Combine {
    pub(crate) fn apply(self, ops: &mut Vec<MathOp>, fixed: u16) -> Option<u16> {
        if usize::from(fixed) + 1 != ops.len() {
            return None;
        }
        ops.push(MathOp::InputPx);
        let root = u16::try_from(ops.len()).ok()?;
        ops.push(match self {
            Self::Sum => MathOp::Sum(fixed, 2),
            Self::Min => MathOp::Min(fixed, 2),
            Self::Max => MathOp::Max(fixed, 2),
        });
        Some(root)
    }
}

static SEGMENTS_LINKED: Once = Once::new();

pub(super) fn link_segments() {
    SEGMENTS_LINKED.call_once(exact_kernel_style::style::link_segments);
}

static TABLE: LazyLock<Mutex<Vec<Dimension>>> = LazyLock::new(|| Mutex::new(Vec::new()));

pub(super) fn intern(dim: Dimension) -> u32 {
    let mut table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = table.iter().position(|existing| existing == &dim) {
        return (pos + 1) as u32;
    }
    table.push(dim);
    table.len() as u32
}

#[allow(dead_code)]
pub fn dimension(id: u32) -> Option<Dimension> {
    let table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    table.get(id.checked_sub(1)? as usize).cloned()
}

pub(crate) fn resolve_font(
    id: u32,
    viewport: [f32; 2],
    root_font: f32,
    parent: f32,
) -> Option<exact_core::layout_seam::FontCalculation> {
    let mut ops = Vec::new();
    let root = lower_dimension(&dimension(id)?, &mut ops)?;
    exact_core_layout::math::eval_font_ops(&ops, root, viewport, root_font, parent)
}

pub fn attach(driver: Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, String> {
    exact_core_layout::with_math(driver, resolve_at)
}

/// Convert `LayoutEnv` into a `kernel_style::Env` solely for dynamic CSS `env()` fallback
/// substitution (when an authored `env(var, fallback)` carries fallback tokens).
fn to_kernel_env(env: &LayoutEnv) -> Env {
    let mut k = Env::new(
        env.safe_area[0],
        env.safe_area[1],
        env.safe_area[2],
        env.safe_area[3],
    );
    k.viewport_width = env.viewport[0];
    k.viewport_height = env.viewport[1];
    if env.regions.present {
        k.regions = Some(env.regions.edges);
    }
    k.cols = env.fold.cols.max(1);
    k.rows = env.fold.rows.max(1);
    if env.fold.segment_count > 0 {
        k.segments = env
            .fold
            .active_segments()
            .iter()
            .map(|r| Rect::new(r.x, r.y, r.width, r.height))
            .collect();
    }
    k
}

/// Evaluate a dynamically interned CSS math expression directly (exposed for parity tests).
///
/// Routes every lowered expression through the exact same `lower_dimension` +
/// `exact_core_layout::math::eval_ops` pipeline used by `#![no_std]` `MathTable` (`P11`).
pub fn resolve(
    id: u32,
    env: &LayoutEnv,
    signed: bool,
    intern_calc: &mut dyn FnMut(CalcValue) -> CalcId,
) -> Option<LengthValue> {
    resolve_at(id, env.into(), signed, intern_calc)
}

fn resolve_at(
    id: u32,
    env: exact_core_layout::math::MathEnv<'_>,
    signed: bool,
    intern_calc: &mut dyn FnMut(CalcValue) -> CalcId,
) -> Option<LengthValue> {
    let dim = dimension(id)?;
    let mut ops = Vec::new();
    if let Some(root) = lower_dimension(&dim, &mut ops) {
        return exact_core_layout::math::eval_ops(&ops, root, env, signed, intern_calc);
    }
    // Dynamic-only fallback text (`env(var, fallback)`): substitute once and evaluate
    // through the same `lower_dimension` + `eval_ops` path.
    let Dimension::Compare(comp) = &dim else {
        return None;
    };
    if comp.node().is_some() {
        return None;
    }
    let kenv = to_kernel_env(&env);
    let sub = comp.resolve_substituted(&kenv)?;
    ops.clear();
    let root = lower_dimension(&sub, &mut ops)?;
    exact_core_layout::math::eval_ops(&ops, root, env, signed, intern_calc)
}

#[allow(dead_code)]
pub fn driver_all() -> Box<dyn LayoutDriver> {
    attach(exact_core_layout::driver_all_without_inline())
        .expect("CoreLayoutDriver accepts math resolver")
}

#[allow(dead_code)]
pub fn driver_terminal() -> Box<dyn LayoutDriver> {
    attach(exact_core_layout::driver_terminal()).expect("CoreLayoutDriver accepts math resolver")
}

#[allow(dead_code)]
fn lower_viewport_unit(
    u: exact_kernel_style::style::ViewportUnit,
) -> exact_core_layout::math::ViewportAxis {
    use exact_core_layout::math::ViewportAxis as A;
    use exact_kernel_style::style::ViewportUnit as V;
    match u {
        V::Vw | V::Svw | V::Lvw | V::Dvw => A::Width,
        V::Vh | V::Svh | V::Lvh | V::Dvh => A::Height,
        V::Vmin => A::Min,
        V::Vmax => A::Max,
    }
}

#[allow(dead_code)]
fn lower_node(node: &Node, ops: &mut Vec<MathOp>) -> Option<u16> {
    use exact_core_layout::math::MathOp as Op;
    let push = |ops: &mut Vec<Op>, op: Op| -> Option<u16> {
        let idx = u16::try_from(ops.len()).ok()?;
        ops.push(op);
        Some(idx)
    };
    match node {
        Node::Value(v, Unit::Px) => push(ops, Op::Px(*v)),
        Node::Value(v, Unit::Percent) => push(ops, Op::PercentF64(*v)),
        Node::Value(v, Unit::Number) => push(ops, Op::Number(*v)),
        Node::Value(v, Unit::Container(u)) => {
            use exact_core_layout::math::ViewportAxis as A;
            use exact_kernel_style::style::calc::ContainerUnit as C;
            let axis = match u {
                C::Cqw | C::Cqi => A::Width,
                C::Cqh | C::Cqb => A::Height,
                C::Cqmin => A::Min,
                C::Cqmax => A::Max,
            };
            push(ops, Op::Container(axis, *v))
        }
        Node::Value(v, Unit::Viewport(u)) => {
            push(ops, Op::ViewportF64(lower_viewport_unit(*u), *v))
        }
        Node::Value(v, Unit::Rem) => push(ops, Op::Rem(*v)),
        Node::Env(EnvTerm::Inset(edge)) => push(ops, Op::EnvInset(*edge as u8)),
        Node::Env(EnvTerm::Region(region, edge)) => {
            push(ops, Op::Region(*region as u8, *edge as u8))
        }
        Node::Env(EnvTerm::Segment(var, x, y)) => push(ops, Op::Segment(*var as u8, *x, *y)),
        Node::Env(EnvTerm::Local(edge)) => push(ops, Op::LocalInset(*edge as u8)),
        Node::Env(EnvTerm::LocalRegion(region, edge)) => {
            push(ops, Op::LocalRegion(*region as u8, *edge as u8))
        }
        Node::Env(EnvTerm::WindowInset(screen, edge, fallback)) => push(
            ops,
            Op::WindowInset(*screen, *edge as u8, fallback.map(f32::from_bits)),
        ),
        Node::Env(EnvTerm::KeyboardBottom) => push(ops, Op::KeyboardBottom),
        Node::Env(EnvTerm::TitleBar(_)) => None,
        Node::Negate(inner) => {
            let child = lower_node(inner, ops)?;
            push(ops, Op::Negate(child))
        }
        Node::Invert(inner) => {
            let child = lower_node(inner, ops)?;
            push(ops, Op::Invert(child))
        }
        Node::Sum(children)
        | Node::Product(children)
        | Node::Min(children)
        | Node::Max(children) => {
            if children.is_empty() {
                return None;
            }
            let len = u16::try_from(children.len()).ok()?;
            let mut lowered = Vec::with_capacity(children.len());
            for child in children {
                let mut child_ops = Vec::new();
                let child_root = lower_node(child, &mut child_ops)?;
                lowered.push((child_ops, child_root));
            }
            let mut direct_ops = Vec::with_capacity(children.len());
            for (sub_ops, sub_root) in lowered {
                let root_op = emit_sub_into(ops, &sub_ops, sub_root)?;
                direct_ops.push(root_op);
            }
            let start = u16::try_from(ops.len()).ok()?;
            ops.extend(direct_ops);
            let op = match node {
                Node::Sum(_) => Op::Sum(start, len),
                Node::Product(_) => Op::Product(start, len),
                Node::Min(_) => Op::Min(start, len),
                Node::Max(_) => Op::Max(start, len),
                _ => unreachable!(),
            };
            push(ops, op)
        }
        Node::Clamp(c) => {
            let val = lower_node(c[1].as_ref()?, ops)?;
            let lo = match c[0].as_ref() {
                Some(n) => lower_node(n, ops)?,
                None => u16::MAX,
            };
            let hi = match c[2].as_ref() {
                Some(n) => lower_node(n, ops)?,
                None => u16::MAX,
            };
            push(ops, Op::Clamp(lo, val, hi))
        }
    }
}

/// Copy a child subtree rooted at `sub_root` in `sub_ops` into `ops`, returning the
/// relocated root `MathOp` (without pushing the root itself so callers can place
/// sibling roots contiguously).
#[allow(dead_code)]
fn emit_sub_into(ops: &mut Vec<MathOp>, sub_ops: &[MathOp], sub_root: u16) -> Option<MathOp> {
    use exact_core_layout::math::MathOp as Op;
    let op = *sub_ops.get(usize::from(sub_root))?;
    match op {
        Op::Auto
        | Op::InputPx
        | Op::Points(_)
        | Op::Percent(_)
        | Op::Number(_)
        | Op::Calc(..)
        | Op::Env(..)
        | Op::Viewport(..)
        | Op::Rem(_)
        | Op::Px(_)
        | Op::PercentF64(_)
        | Op::ViewportF64(..)
        | Op::Container(..)
        | Op::EnvInset(_)
        | Op::KeyboardBottom
        | Op::LocalInset(_)
        | Op::WindowInset(..)
        | Op::LocalRegion(..)
        | Op::Region(..)
        | Op::RegionPlus(..)
        | Op::Segment(..)
        | Op::SegmentPlus(..) => Some(op),
        Op::Negate(c) => {
            let child = emit_sub_into(ops, sub_ops, c)?;
            let idx = u16::try_from(ops.len()).ok()?;
            ops.push(child);
            Some(Op::Negate(idx))
        }
        Op::Invert(c) => {
            let child = emit_sub_into(ops, sub_ops, c)?;
            let idx = u16::try_from(ops.len()).ok()?;
            ops.push(child);
            Some(Op::Invert(idx))
        }
        Op::Sum(start, len)
        | Op::Product(start, len)
        | Op::Min(start, len)
        | Op::Max(start, len) => {
            let mut relocated = Vec::with_capacity(usize::from(len));
            for i in start..start.checked_add(len)? {
                relocated.push(emit_sub_into(ops, sub_ops, i)?);
            }
            let new_start = u16::try_from(ops.len()).ok()?;
            ops.extend(relocated);
            Some(match op {
                Op::Sum(..) => Op::Sum(new_start, len),
                Op::Product(..) => Op::Product(new_start, len),
                Op::Min(..) => Op::Min(new_start, len),
                Op::Max(..) => Op::Max(new_start, len),
                _ => unreachable!(),
            })
        }
        Op::Clamp(lo, val, hi) => {
            let new_val_op = emit_sub_into(ops, sub_ops, val)?;
            let new_val = u16::try_from(ops.len()).ok()?;
            ops.push(new_val_op);
            let new_lo = if lo == u16::MAX {
                u16::MAX
            } else {
                let lo_op = emit_sub_into(ops, sub_ops, lo)?;
                let idx = u16::try_from(ops.len()).ok()?;
                ops.push(lo_op);
                idx
            };
            let new_hi = if hi == u16::MAX {
                u16::MAX
            } else {
                let hi_op = emit_sub_into(ops, sub_ops, hi)?;
                let idx = u16::try_from(ops.len()).ok()?;
                ops.push(hi_op);
                idx
            };
            Some(Op::Clamp(new_lo, new_val, new_hi))
        }
    }
}

/// Lower a `Dimension` into `ops`, returning its root index, or `None` when not representable.
#[allow(dead_code)]
pub fn lower_dimension(dim: &Dimension, ops: &mut Vec<MathOp>) -> Option<u16> {
    use exact_core_layout::math::MathOp as Op;
    let push = |ops: &mut Vec<Op>, op: Op| -> Option<u16> {
        let idx = u16::try_from(ops.len()).ok()?;
        ops.push(op);
        Some(idx)
    };
    match dim {
        Dimension::Auto => push(ops, Op::Auto),
        Dimension::Intrinsic(_) => None,
        Dimension::Points(v) => push(ops, Op::Points(*v)),
        Dimension::Percent(p) => push(ops, Op::Percent(*p)),
        Dimension::Calc(p, v) => push(ops, Op::Calc(*p, *v)),
        Dimension::Env(edge, plus) => push(ops, Op::Env(*edge as u8, *plus)),
        Dimension::Region(region, edge, plus) => {
            if *plus == 0.0 {
                push(ops, Op::Region(*region as u8, *edge as u8))
            } else {
                push(ops, Op::RegionPlus(*region as u8, *edge as u8, *plus))
            }
        }
        Dimension::Segment(var, x, y, plus) => {
            if *plus == 0.0 {
                push(ops, Op::Segment(*var as u8, *x, *y))
            } else {
                push(ops, Op::SegmentPlus(*var as u8, *x, *y, *plus))
            }
        }
        Dimension::Viewport(unit, n) => push(ops, Op::Viewport(lower_viewport_unit(*unit), *n)),
        Dimension::Compare(comp) => match comp.node() {
            Some(node) => lower_node(node, ops),
            None => lower_node(&comp.owner_expression()?, ops),
        },
    }
}

/// Whether a lowered slice of `MathOp`s reads any environment-dependent term (safe area,
/// layout region, or viewport segment) that must arm `StyleUnit::insets` invalidation.
#[allow(dead_code)]
pub(crate) fn reads_env(ops: &[MathOp]) -> bool {
    ops.iter().any(|op| {
        matches!(
            op,
            MathOp::Env(..)
                | MathOp::EnvInset(_)
                | MathOp::KeyboardBottom
                | MathOp::LocalInset(_)
                | MathOp::WindowInset(..)
                | MathOp::LocalRegion(..)
                | MathOp::Region(..)
                | MathOp::RegionPlus(..)
                | MathOp::Segment(..)
                | MathOp::SegmentPlus(..)
        )
    })
}

/// Format one `MathOp` as a valid Rust expression assuming `exact_core_layout::math::{MathOp as Op, ViewportAxis as Axis}` are in scope.
#[allow(dead_code)]
pub(crate) fn format_op(op: MathOp) -> String {
    use exact_core_layout::math::{MathOp as Op, ViewportAxis as A};
    let axis = |a: A| match a {
        A::Width => "Axis::Width",
        A::Height => "Axis::Height",
        A::Min => "Axis::Min",
        A::Max => "Axis::Max",
    };
    let f32_lit = |v: f32| format!("f32::from_bits(0x{:08x})", v.to_bits());
    let f64_lit = |v: f64| format!("f64::from_bits(0x{:016x})", v.to_bits());
    match op {
        Op::Auto => "Op::Auto".into(),
        Op::InputPx => "Op::InputPx".into(),
        Op::Points(v) => format!("Op::Points({})", f32_lit(v)),
        Op::Percent(v) => format!("Op::Percent({})", f32_lit(v)),
        Op::Number(v) => format!("Op::Number({})", f64_lit(v)),
        Op::Calc(p, v) => format!("Op::Calc({}, {})", f32_lit(p), f32_lit(v)),
        Op::Env(e, v) => format!("Op::Env({e}, {})", f32_lit(v)),
        Op::Viewport(a, v) => format!("Op::Viewport({}, {})", axis(a), f32_lit(v)),
        Op::Rem(v) => format!("Op::Rem({})", f64_lit(v)),
        Op::Px(v) => format!("Op::Px({})", f64_lit(v)),
        Op::PercentF64(v) => format!("Op::PercentF64({})", f64_lit(v)),
        Op::Container(a, v) => format!("Op::Container({}, {})", axis(a), f64_lit(v)),
        Op::ViewportF64(a, v) => format!("Op::ViewportF64({}, {})", axis(a), f64_lit(v)),
        Op::KeyboardBottom => "Op::KeyboardBottom".into(),
        Op::LocalInset(e) => format!("Op::LocalInset({e})"),
        Op::WindowInset(screen, edge, fallback) => {
            format!("Op::WindowInset({screen}, {edge}, {fallback:?})")
        }
        Op::LocalRegion(r, e) => format!("Op::LocalRegion({r}, {e})"),
        Op::EnvInset(e) => format!("Op::EnvInset({e})"),
        Op::Region(r, e) => format!("Op::Region({r}, {e})"),
        Op::RegionPlus(r, e, v) => format!("Op::RegionPlus({r}, {e}, {})", f32_lit(v)),
        Op::Segment(var, x, y) => format!("Op::Segment({var}, {x}, {y})"),
        Op::SegmentPlus(var, x, y, v) => {
            format!("Op::SegmentPlus({var}, {x}, {y}, {})", f32_lit(v))
        }
        Op::Sum(s, l) => format!("Op::Sum({s}, {l})"),
        Op::Product(s, l) => format!("Op::Product({s}, {l})"),
        Op::Negate(i) => format!("Op::Negate({i})"),
        Op::Invert(i) => format!("Op::Invert({i})"),
        Op::Min(s, l) => format!("Op::Min({s}, {l})"),
        Op::Max(s, l) => format!("Op::Max({s}, {l})"),
        Op::Clamp(lo, val, hi) => format!("Op::Clamp({lo}, {val}, {hi})"),
    }
}

/// Build an immutable `#![no_std]` `MathTable` representation for a sequence of
/// interned `StyleValue::Math(id)` values, returning `(roots, ops)`.
#[allow(dead_code)]
pub fn build_table(ids: &[u32]) -> Option<(Vec<u16>, Vec<MathOp>)> {
    let mut roots = Vec::with_capacity(ids.len());
    let mut ops = Vec::new();
    for &id in ids {
        let dim = dimension(id)?;
        let root = lower_dimension(&dim, &mut ops)?;
        roots.push(root);
    }
    Some((roots, ops))
}
