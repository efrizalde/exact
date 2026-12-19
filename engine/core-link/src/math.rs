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
use std::sync::{Arc, Mutex, Once, OnceLock};

#[derive(PartialEq)]
pub(crate) enum Source {
    Dimension(u32, Option<Combine>),
    FontTemplate(Node),
}

impl Source {
    pub(crate) fn lower(&self, ops: &mut Vec<MathOp>) -> Option<u16> {
        match self {
            Self::FontTemplate(tree) => lower_node(tree, ops),
            Self::Dimension(id, combine) => {
                let root = lower_dimension(&entry(*id)?.dim, ops)?;
                match combine {
                    Some(op) => op.apply(ops, root),
                    None => Some(root),
                }
            }
        }
    }
}

/// Combine the statically linked reading with one live length. Operand roots
/// are adjacent in the math table, including when the first one has children.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Combine {
    Sum,
    Min,
    Max,
}

impl Combine {
    fn apply(self, ops: &mut Vec<MathOp>, fixed: u16) -> Option<u16> {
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

struct Entry {
    dim: Dimension,
    lowered: OnceLock<Option<(u16, Box<[MathOp]>)>>,
}

impl Entry {
    // Static emission writes into its own table with different indices.
    // Only a dynamic read needs a standalone copy of the instructions.
    fn ops(&self) -> Option<&(u16, Box<[MathOp]>)> {
        self.lowered
            .get_or_init(|| {
                let mut ops = Vec::new();
                let root = lower_dimension(&self.dim, &mut ops)?;
                Some((root, ops.into_boxed_slice()))
            })
            .as_ref()
    }
}

static TABLE: Mutex<Vec<Arc<Entry>>> = Mutex::new(Vec::new());

pub(super) fn intern(dim: Dimension) -> u32 {
    let mut table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pos) = table.iter().position(|existing| existing.dim == dim) {
        return (pos + 1) as u32;
    }
    table.push(Arc::new(Entry {
        dim,
        lowered: OnceLock::new(),
    }));
    table.len() as u32
}

fn entry(id: u32) -> Option<Arc<Entry>> {
    let table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    table.get(id.checked_sub(1)? as usize).cloned()
}

pub fn dimension(id: u32) -> Option<Dimension> {
    Some(entry(id)?.dim.clone())
}

pub(crate) fn resolve_font(
    id: u32,
    input_px: f64,
    viewport: [f32; 2],
    root_font: f32,
    parent: f32,
) -> Option<exact_core::layout_seam::FontCalculation> {
    let entry = entry(id)?;
    let (root, ops) = entry.ops()?;
    exact_core_layout::math::eval_font_ops(ops, *root, input_px, viewport, root_font, parent)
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
    k.titlebar_area = env.titlebar_area.map(|[x, y, w, h]| Rect::new(x, y, w, h));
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
    let entry = entry(id)?;
    if let Some((root, ops)) = entry.ops() {
        return exact_core_layout::math::eval_ops(ops, *root, env, signed, intern_calc);
    }
    // Dynamic-only fallback text (`env(var, fallback)`): substitute once and evaluate
    // through the same `lower_dimension` + `eval_ops` path.
    let Dimension::Compare(comp) = &entry.dim else {
        return None;
    };
    if comp.node().is_some() {
        return None;
    }
    let kenv = to_kernel_env(&env);
    let sub = comp.resolve_substituted(&kenv)?;
    let mut ops = Vec::new();
    let root = lower_dimension(&sub, &mut ops)?;
    exact_core_layout::math::eval_ops(&ops, root, env, signed, intern_calc)
}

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

fn push(ops: &mut Vec<MathOp>, op: MathOp) -> Option<u16> {
    let idx = u16::try_from(ops.len()).ok()?;
    ops.push(op);
    Some(idx)
}

fn lower_node(node: &Node, ops: &mut Vec<MathOp>) -> Option<u16> {
    let root = lower_node_op(node, ops)?;
    push(ops, root)
}

/// Emit `node`'s descendants directly into `ops` and return `node`'s own `MathOp`
/// without pushing it, so composite parents can place direct sibling ops contiguously
/// in a single pass with zero intermediate subtree vectors.
fn lower_node_op(node: &Node, ops: &mut Vec<MathOp>) -> Option<MathOp> {
    use exact_core_layout::math::MathOp as Op;
    match node {
        Node::Value(v, Unit::Px) => Some(Op::Px(*v)),
        Node::Value(v, Unit::Percent) => Some(Op::PercentF64(*v)),
        Node::Value(v, Unit::Number) => Some(Op::Number(*v)),
        Node::Value(v, Unit::Container(u)) => {
            use exact_core_layout::math::ViewportAxis as A;
            use exact_kernel_style::style::calc::ContainerUnit as C;
            let axis = match u {
                C::Cqw | C::Cqi => A::Width,
                C::Cqh | C::Cqb => A::Height,
                C::Cqmin => A::Min,
                C::Cqmax => A::Max,
            };
            Some(Op::Container(axis, *v))
        }
        Node::Value(v, Unit::Viewport(u)) => Some(Op::ViewportF64(lower_viewport_unit(*u), *v)),
        Node::Value(v, Unit::Rem) => Some(Op::Rem(*v)),
        Node::Env(EnvTerm::InputPx) => Some(Op::InputPx),
        Node::Env(EnvTerm::Inset(edge)) => Some(Op::EnvInset(*edge as u8)),
        Node::Env(EnvTerm::Region(region, edge)) => Some(Op::Region(*region as u8, *edge as u8)),
        Node::Env(EnvTerm::Segment(var, x, y)) => Some(Op::Segment(*var as u8, *x, *y)),
        Node::Env(EnvTerm::Local(edge)) => Some(Op::LocalInset(*edge as u8)),
        Node::Env(EnvTerm::LocalRegion(region, edge)) => {
            Some(Op::LocalRegion(*region as u8, *edge as u8))
        }
        Node::Env(EnvTerm::WindowInset(screen, edge, fallback)) => Some(Op::WindowInset(
            *screen,
            *edge as u8,
            fallback.map(f32::from_bits),
        )),
        Node::Env(EnvTerm::KeyboardBottom) => Some(Op::KeyboardBottom),
        Node::Env(EnvTerm::TitleBar(var)) => Some(Op::TitleBar(*var as u8, None)),
        Node::Env(EnvTerm::TitleBarOr(var, p, px)) => {
            let fallback = (f32::from_bits(*p), f32::from_bits(*px));
            Some(Op::TitleBar(*var as u8, Some(fallback)))
        }
        Node::Negate(inner) => lower_node(inner, ops).map(Op::Negate),
        Node::Invert(inner) => lower_node(inner, ops).map(Op::Invert),
        Node::Sum(children)
        | Node::Product(children)
        | Node::Min(children)
        | Node::Max(children) => {
            if children.is_empty() {
                return None;
            }
            let len = u16::try_from(children.len()).ok()?;
            let mut direct_inline = [Op::Auto; 8];
            let mut direct_heap = Vec::new();
            let direct: &mut [MathOp] = if children.len() <= direct_inline.len() {
                &mut direct_inline[..children.len()]
            } else {
                direct_heap.resize(children.len(), Op::Auto);
                &mut direct_heap
            };
            for (slot, child) in direct.iter_mut().zip(children.iter()) {
                *slot = lower_node_op(child, ops)?;
            }
            let start = u16::try_from(ops.len()).ok()?;
            ops.extend_from_slice(direct);
            Some(match node {
                Node::Sum(_) => Op::Sum(start, len),
                Node::Product(_) => Op::Product(start, len),
                Node::Min(_) => Op::Min(start, len),
                Node::Max(_) => Op::Max(start, len),
                _ => unreachable!(),
            })
        }
        Node::Clamp(c) => {
            let val = lower_node(c[1].as_ref()?, ops)?;
            let lo = c[0]
                .as_ref()
                .map_or(Some(u16::MAX), |n| lower_node(n, ops))?;
            let hi = c[2]
                .as_ref()
                .map_or(Some(u16::MAX), |n| lower_node(n, ops))?;
            Some(Op::Clamp(lo, val, hi))
        }
    }
}

/// Lower a `Dimension` into `ops`, returning its root index, or `None` when not representable.
pub fn lower_dimension(dim: &Dimension, ops: &mut Vec<MathOp>) -> Option<u16> {
    use exact_core_layout::math::MathOp as Op;
    match dim {
        Dimension::Auto => push(ops, Op::Auto),
        Dimension::Intrinsic(_) => None,
        Dimension::Points(v) => push(ops, Op::Points(*v)),
        Dimension::Percent(p) => push(ops, Op::Percent(*p)),
        Dimension::Calc(p, v) => push(ops, Op::Calc(*p, *v)),
        Dimension::Env(edge, plus) => push(ops, Op::Env(*edge as u8, *plus)),
        Dimension::Region(region, edge, plus) => push(
            ops,
            if *plus == 0.0 {
                Op::Region(*region as u8, *edge as u8)
            } else {
                Op::RegionPlus(*region as u8, *edge as u8, *plus)
            },
        ),
        Dimension::Segment(var, x, y, plus) => push(
            ops,
            if *plus == 0.0 {
                Op::Segment(*var as u8, *x, *y)
            } else {
                Op::SegmentPlus(*var as u8, *x, *y, *plus)
            },
        ),
        Dimension::Viewport(unit, n) => push(ops, Op::Viewport(lower_viewport_unit(*unit), *n)),
        Dimension::Compare(comp) => match comp.node() {
            Some(node) => lower_node(node, ops),
            None => lower_node(&comp.owner_expression()?, ops),
        },
    }
}

/// Whether a change to the layout environment can invalidate this expression.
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
                | MathOp::TitleBar(..)
        )
    })
}

/// Format one `MathOp` as a valid Rust expression assuming `exact_core_layout::math::{MathOp as Op, ViewportAxis as Axis}` are in scope.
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
        Op::TitleBar(var, fallback) => format!("Op::TitleBar({var}, {fallback:?})"),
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
pub fn build_table(ids: &[u32]) -> Option<(Vec<u16>, Vec<MathOp>)> {
    let table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let mut roots = Vec::with_capacity(ids.len());
    let mut ops = Vec::with_capacity(ids.len());
    for &id in ids {
        let entry = table.get(id.checked_sub(1)? as usize)?;
        let root = lower_dimension(&entry.dim, &mut ops)?;
        roots.push(root);
    }
    Some((roots, ops))
}
