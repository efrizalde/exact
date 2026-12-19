//! Length resolution from computed style values into layout units.
use super::*;
use crate::MinMaxSizes;

impl BoxStyle {
    /// Transfer a border-box size through the preferred ratio in the
    /// authored sizing box. A posted gutter lies inside that box.
    pub fn transfer_border_size(
        &self,
        ratio: AspectRatio,
        edges: [LayoutUnit; 2],
        to: usize,
        from: LayoutUnit,
    ) -> LayoutUnit {
        let e = if self.ratio_box_sizing() == BoxSizing::ContentBox {
            [0, 1].map(|a| edges[a] - self.gutter_extent(a))
        } else {
            [LayoutUnit::ZERO; 2]
        };
        let width = (to == 0) ^ self.writing.mode.is_vertical();
        ratio.transfer(from - e[1 - to], width) + e[to]
    }

    /// A non-scrollable axis can use its content for an automatic minimum.
    /// The formatting context decides when that minimum applies.
    pub fn automatic_content_minimum(&self, axis: usize) -> bool {
        self.min_size[axis] == LengthValue::Auto && !self.overflow[axis].is_scrollable()
    }

    /// An intrinsic maximum caps the automatic minimum at the size
    /// transferred through the preferred ratio.
    pub fn ratio_can_grow_to_content(&self, axis: usize) -> bool {
        self.automatic_content_minimum(axis) && !self.max_size[axis].is_intrinsic_keyword()
    }

    pub fn uses_intrinsic_keyword(&self, axis: usize) -> bool {
        self.size[axis].is_intrinsic_keyword() || self.has_intrinsic_bounds(axis)
    }

    pub fn has_intrinsic_bounds(&self, axis: usize) -> bool {
        self.min_size[axis].is_intrinsic_keyword() || self.max_size[axis].is_intrinsic_keyword()
    }

    pub fn has_content_block_limits(&self) -> bool {
        self.has_intrinsic_bounds(1)
            && !self.leaf_sizing.is_replaced()
            && matches!(AspectRatio::preferred(self.aspect_ratio), Ok(None))
    }

    pub fn has_stretch_size(&self) -> bool {
        self.uses_stretch(0) || self.uses_stretch(1)
    }

    pub fn uses_stretch(&self, axis: usize) -> bool {
        self.size[axis].is_stretch()
            || self.min_size[axis].is_stretch()
            || self.max_size[axis].is_stretch()
    }
}

pub fn min_block_is_zero_or_unresolved(style: &BoxStyle, calc: &CalcTable) -> bool {
    matches!(
        resolve_length(style.min_size[1], None, calc),
        Ok(None) | Ok(Some(LayoutUnit::ZERO))
    )
}

/// Overflow cannot add a scrollbar or reserve a gutter on either axis.
#[inline]
pub fn non_scrolling_overflow(style: &BoxStyle) -> bool {
    style
        .overflow
        .iter()
        .all(|value| matches!(value, Overflow::Visible | Overflow::Clip | Overflow::Hidden))
        && style.gutter_extent(0) == LayoutUnit::ZERO
        && style.gutter_extent(1) == LayoutUnit::ZERO
}

impl MinMaxSizes {
    pub fn fixed(size: LayoutUnit) -> Self {
        Self {
            min_content: size,
            max_content: size,
        }
    }

    /// Intrinsic bounds and numeric limits meet at the border box. During
    /// intrinsic measurement no definite offer constrains fit-content.
    pub fn inline_limits(
        self,
        style: &BoxStyle,
        [min, max]: [LayoutUnit; 2],
        offer: Option<LayoutUnit>,
        ignore_bounds: bool,
    ) -> [LayoutUnit; 2] {
        if ignore_bounds {
            return [min, max];
        }
        let bound = |v: LengthValue| v.intrinsic_keyword()?.evaluate(self, offer);
        [
            min.max(bound(style.min_size[0]).unwrap_or(min)),
            max.min(bound(style.max_size[0]).unwrap_or(max)),
        ]
    }

    /// A preferred min-content or max-content collapses the range to one
    /// size. Fit-content keeps both endpoints until the offer is known.
    pub fn constrained(
        self,
        [min, max]: [LayoutUnit; 2],
        preferred: Option<SizeKeyword>,
        specified: Option<LayoutUnit>,
    ) -> Self {
        let fixed = match preferred {
            Some(SizeKeyword::MinContent) => Some(self.min_content),
            Some(SizeKeyword::MaxContent) => Some(self.max_content),
            Some(_) => None,
            None => specified,
        };
        let clamp = |v| fixed.unwrap_or(v).min(max).max(min);
        Self {
            min_content: clamp(self.min_content),
            max_content: clamp(self.max_content),
        }
    }
}

impl crate::IntrinsicInput {
    pub fn inline_contribution(
        &self,
        style: &BoxStyle,
        sizes: MinMaxSizes,
        limits: [LayoutUnit; 2],
        specified: Option<LayoutUnit>,
    ) -> MinMaxSizes {
        let limits = sizes.inline_limits(style, limits, None, self.ignore_inline_bounds);
        if self.ignore_preferred_inline_size {
            sizes.constrained(limits, None, None)
        } else {
            sizes.constrained(limits, style.size[0].intrinsic_keyword(), specified)
        }
    }
}

/// Total padding, border and gutter on the logical inline and block axes.
pub fn box_edges(
    style: &BoxStyle,
    inline: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 2], UnitDiagnostic> {
    let padding = resolve_nonneg_edges(&style.padding, inline, calc)?;
    Ok(edge_extents(
        style.writing,
        padding,
        style.padding_edge_inset(),
    ))
}

/// The inset includes any gutter already reserved by this formatting context.
pub fn edge_extents(
    writing: Writing,
    [top, right, bottom, left]: [LayoutUnit; 4],
    inset: LayoutSides,
) -> [LayoutUnit; 2] {
    logical_size(
        writing,
        LayoutSize {
            width: left + right + inset.left + inset.right,
            height: top + bottom + inset.top + inset.bottom,
        },
    )
}

/// A definite block size supplies both intrinsic inline sizes. Otherwise
/// the transferred block limits constrain each content contribution.
pub struct InlineTransfer {
    pub size: Option<LayoutUnit>,
    pub limits: [LayoutUnit; 2],
    pub content_minimum: bool,
}

impl InlineTransfer {
    pub fn new(
        style: &BoxStyle,
        ratio: AspectRatio,
        edges: [LayoutUnit; 2],
        block: Option<LayoutUnit>,
        [lo, hi]: [LayoutUnit; 2],
    ) -> Self {
        let transfer = |v| style.transfer_border_size(ratio, edges, 0, v).max(edges[0]);
        let upper = if hi == LayoutUnit::MAX {
            hi
        } else {
            transfer(hi)
        };
        Self {
            size: block.map(transfer),
            limits: [transfer(lo), upper],
            content_minimum: style.ratio_can_grow_to_content(0),
        }
    }

    pub fn apply(&self, content: MinMaxSizes) -> MinMaxSizes {
        if let Some(mut size) = self.size {
            if self.content_minimum {
                size = size.max(content.min_content);
            }
            MinMaxSizes::fixed(size)
        } else {
            content.constrained(self.limits, None, None)
        }
    }
}

/// Block limits that depend on the fitted inline size. With an automatic
/// target the preferred ratio supplies the block size as well.
pub struct BlockFit {
    pub target: Option<LayoutUnit>,
    pub limits: [LayoutUnit; 2],
}

impl BlockFit {
    /// The size transferred through the ratio supplies the intrinsic limits.
    pub fn resolve(self, style: &BoxStyle, content: LayoutUnit) -> LayoutUnit {
        let [min, max] = self.limits;
        let target = self.target.unwrap_or(content).min(max).max(min);
        ContentBlockLimits::from_style(style).apply(target, content, min)
    }

    pub fn apply(self, space: &mut crate::ConstraintSpace, style: &BoxStyle, content: LayoutUnit) {
        space.fixed[1] = Some((self.resolve(style, content), Definite(true)));
        space.ignore_own_bounds[1] = true;
    }
}

/// Clamp the assigned block size after laying out the contents. The
/// original offer remains the percentage basis for the children.
#[derive(Clone, Copy, Default)]
pub struct ContentBlockLimits {
    pub minimum: bool,
    pub maximum: bool,
}

impl ContentBlockLimits {
    fn from_style(style: &BoxStyle) -> Self {
        Self {
            minimum: style.min_size[1].is_intrinsic_keyword(),
            maximum: style.max_size[1].is_intrinsic_keyword(),
        }
    }

    pub fn any(self) -> bool {
        self.minimum || self.maximum
    }

    /// Supply the target, measured extent and resolved minimum in the
    /// same sizing box. An intrinsic maximum cannot lower that minimum.
    pub fn apply(self, target: LayoutUnit, content: LayoutUnit, minimum: LayoutUnit) -> LayoutUnit {
        let content = content.max(minimum);
        match (self.minimum, self.maximum) {
            (true, true) => content,
            (true, false) => target.max(content),
            (false, true) => target.min(content),
            (false, false) => target,
        }
    }
}

impl crate::ConstraintSpace {
    /// Apply intrinsic block limits after fitting the inline axis. The parent
    /// owns fixed assignments and can request the unconstrained contribution.
    pub fn fit_ratio_block(
        &self,
        style: &BoxStyle,
        target: Option<LayoutUnit>,
        limits: [LayoutUnit; 2],
        transferred: impl FnOnce() -> Option<LayoutUnit>,
    ) -> Option<LayoutUnit> {
        if self.fixed[1].is_some()
            || self.ignore_own_size[1]
            || self.ignore_own_bounds[1]
            || !style.has_intrinsic_bounds(1)
        {
            return None;
        }
        Some(BlockFit { target, limits }.resolve(style, transferred()?))
    }

    pub fn needs_intrinsic_inline(&self, style: &BoxStyle) -> bool {
        (!self.ignore_own_size[0] && style.size[0].is_intrinsic_keyword())
            || (!self.ignore_own_bounds[0] && style.has_intrinsic_bounds(0))
    }

    pub fn inline_offer(&self) -> Option<LayoutUnit> {
        match self.available[0] {
            Available::Definite(width) => Some(width),
            _ => None,
        }
    }

    /// The content range supplies intrinsic keywords. Alignment can still
    /// require a different automatic size even at the same definite offer.
    pub fn fit_intrinsic_inline(
        &self,
        style: &BoxStyle,
        sizes: MinMaxSizes,
        transfer: Option<InlineTransfer>,
    ) -> (MinMaxSizes, LayoutUnit) {
        let fit_content = self.auto_inline == crate::AutoInline::FitContent
            || self.orthogonal_flow
            || matches!(
                style.display,
                Display::InlineGrid | Display::InlineFlex | Display::InlineBlock | Display::Table
            );
        let automatic = match self.available[0] {
            Available::MinContent => sizes.min_content,
            Available::MaxContent => sizes.max_content,
            Available::Definite(width) if fit_content => {
                width.min(sizes.max_content).max(sizes.min_content)
            }
            Available::Definite(width) => width,
        };
        let Some(fit) = transfer.filter(|_| !self.ignore_own_size[0]) else {
            return (sizes, automatic);
        };
        let preferred = if self.auto_inline == crate::AutoInline::Stretch {
            automatic
        } else {
            fit.size
                .unwrap_or(automatic.min(fit.limits[1]).max(fit.limits[0]))
        };
        (fit.apply(sizes), preferred)
    }

    pub fn content_block_limits(&self, style: &BoxStyle) -> ContentBlockLimits {
        if self.ignore_own_bounds[1] || !style.has_content_block_limits() {
            return ContentBlockLimits::default();
        }
        ContentBlockLimits::from_style(style)
    }

    /// Numeric and stretch bounds before resolving intrinsic keywords.
    pub fn border_limits(
        &self,
        style: &BoxStyle,
        axis: usize,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<[LayoutUnit; 2], UnitDiagnostic> {
        let limit = |v| self.border_size(style, axis, v, edges, calc);
        Ok([
            limit(style.min_size[axis])?.unwrap_or(edges),
            limit(style.max_size[axis])?.unwrap_or(LayoutUnit::MAX),
        ])
    }

    /// Resolve a preferred size or limit to the border box (CSS Sizing 4 §3.2).
    pub fn border_size(
        &self,
        style: &BoxStyle,
        axis: usize,
        value: LengthValue,
        edges: LayoutUnit,
        calc: &CalcTable,
    ) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
        let basis = self.percent_basis[axis];
        if value.is_stretch() {
            if let Some(room) = self.stretch_fit[axis] {
                return Ok(Some(room.max(edges)));
            }
            return resolve_stretch(style, axis, basis, self.padding_basis(), edges, calc);
        }
        let size = resolve_length(value, basis, calc)?;
        Ok(size.map(|v| style.specified_border_size(v, axis, edges)))
    }
}

/// Fit the margin box to a definite size. Automatic margins count as
/// zero and the content box cannot be negative.
#[inline]
pub fn resolve_stretch(
    style: &BoxStyle,
    axis: usize,
    basis: Option<LayoutUnit>,
    inline_basis: Option<LayoutUnit>,
    edges: LayoutUnit,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    let Some(avail) = basis else {
        return Ok(None);
    };
    let m = resolve_margins(style, inline_basis, calc)?;
    let [a, b] = style.writing.axis_sides(axis);
    Ok(Some((avail - m[a] - m[b]).max(edges)))
}

/// Resolve an authored length once. Indefiniteness is separate from an invalid value.
#[inline]
pub fn resolve_length(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    match value {
        LengthValue::Auto => Ok(None),
        LengthValue::Keyword(k) if k.is_intrinsic() || k == SizeKeyword::Stretch => Ok(None),
        LengthValue::Px(px) if (px.to_bits() & 0x7fff_ffff) == 0 => Ok(Some(LayoutUnit::ZERO)),
        LengthValue::Px(px) => {
            LayoutUnit::saturating_from_f64(f64::from(px), Rounding::Trunc).map(Some)
        }
        other => resolve_length_slow(other, basis, calc),
    }
}

#[inline(never)]
fn resolve_length_slow(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<Option<LayoutUnit>, UnitDiagnostic> {
    let px = match value {
        LengthValue::Auto => return Ok(None),
        LengthValue::Keyword(k) if k.is_intrinsic() || k == SizeKeyword::Stretch => {
            return Ok(None)
        }
        LengthValue::Keyword(_) => return Err(UnitDiagnostic::NeedsIntrinsicSize),
        LengthValue::Px(px) => f64::from(px),
        // A programmatic fraction that is not finite is refused whether or
        // not the basis is definite, in either representation.
        LengthValue::Percent(p) => {
            if !p.is_finite() {
                return Err(UnitDiagnostic::NanInput);
            }
            let Some(basis) = basis else { return Ok(None) };
            percent_px(basis, p)
        }
        LengthValue::AuthoredPercent(p) => return Ok(basis.map(|basis| p.against(basis))),
        LengthValue::Calc(id) => {
            let expr = calc.get(id);
            if expr.has_nan() || expr.fraction.is_infinite() {
                // A comparison's entry is marked by an infinite fraction;
                // every comparison the table holds reads its basis.
                let Some(compare) = calc.compare else {
                    return Err(UnitDiagnostic::NanInput);
                };
                let Some(basis) = basis else { return Ok(None) };
                compare(calc, id, basis)
            } else {
                let basis = if !expr.reads_basis() {
                    LayoutUnit::ZERO
                } else {
                    let Some(basis) = basis else { return Ok(None) };
                    basis
                };
                expr.at(basis)
            }
        }
    };
    LayoutUnit::saturating_from_f64(px, Rounding::Trunc).map(Some)
}

/// Resolve each length against its own axis basis.
#[inline]
pub fn resolve_lengths<const N: usize>(
    values: [LengthValue; N],
    bases: [Option<LayoutUnit>; N],
    calc: &CalcTable,
) -> Result<[Option<LayoutUnit>; N], UnitDiagnostic> {
    let mut resolved = [None; N];
    for i in 0..N {
        if values[i] != LengthValue::Auto {
            resolved[i] = resolve_length(values[i], bases[i], calc)?;
        }
    }
    Ok(resolved)
}

#[inline]
fn resolve_nonneg_one(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    match value {
        LengthValue::Auto => Ok(LayoutUnit::ZERO),
        LengthValue::Px(px) if (px.to_bits() & 0x7fff_ffff) == 0 => Ok(LayoutUnit::ZERO),
        LengthValue::Px(px) => Ok(
            LayoutUnit::saturating_from_f64(f64::from(px), Rounding::Trunc)?.max(LayoutUnit::ZERO),
        ),
        // CSS Box Sizing 3 §5.2.1: a cyclic percentage in an edge resolves against 0
        // during intrinsic sizing, so `calc()` keeps its fixed length terms.
        LengthValue::Calc(_) if basis.is_none() => {
            Ok(resolve_length_slow(value, Some(LayoutUnit::ZERO), calc)?
                .unwrap_or(LayoutUnit::ZERO)
                .max(LayoutUnit::ZERO))
        }
        other => Ok(resolve_length_slow(other, basis, calc)?
            .unwrap_or(LayoutUnit::ZERO)
            .max(LayoutUnit::ZERO)),
    }
}

/// Resolve four non-negative edge lengths (such as padding) against a shared basis.
#[inline]
pub fn resolve_nonneg_edges(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    if let [LengthValue::Px(t), LengthValue::Px(r), LengthValue::Px(b), LengthValue::Px(l)] =
        *values
    {
        let tb = t.to_bits();
        let rb = r.to_bits();
        let bb = b.to_bits();
        let lb = l.to_bits();
        if ((tb | rb | bb | lb) & 0x7fff_ffff) == 0 {
            return Ok([LayoutUnit::ZERO; 4]);
        }
        let top =
            LayoutUnit::saturating_from_f64(f64::from(t), Rounding::Trunc)?.max(LayoutUnit::ZERO);
        if tb == bb {
            if tb == rb && tb == lb {
                return Ok([top, top, top, top]);
            }
            if rb == lb {
                let side = LayoutUnit::saturating_from_f64(f64::from(r), Rounding::Trunc)?
                    .max(LayoutUnit::ZERO);
                return Ok([top, side, top, side]);
            }
        }
        return Ok([
            top,
            LayoutUnit::saturating_from_f64(f64::from(r), Rounding::Trunc)?.max(LayoutUnit::ZERO),
            LayoutUnit::saturating_from_f64(f64::from(b), Rounding::Trunc)?.max(LayoutUnit::ZERO),
            LayoutUnit::saturating_from_f64(f64::from(l), Rounding::Trunc)?.max(LayoutUnit::ZERO),
        ]);
    }
    resolve_nonneg_edges_slow(values, basis, calc)
}

#[cold]
#[inline(never)]
fn resolve_nonneg_edges_slow(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    Ok([
        resolve_nonneg_one(values[0], basis, calc)?,
        resolve_nonneg_one(values[1], basis, calc)?,
        resolve_nonneg_one(values[2], basis, calc)?,
        resolve_nonneg_one(values[3], basis, calc)?,
    ])
}

#[inline]
fn resolve_signed_one(
    value: LengthValue,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<LayoutUnit, UnitDiagnostic> {
    match value {
        LengthValue::Auto => Ok(LayoutUnit::ZERO),
        LengthValue::Px(px) if (px.to_bits() & 0x7fff_ffff) == 0 => Ok(LayoutUnit::ZERO),
        LengthValue::Px(px) => LayoutUnit::saturating_from_f64(f64::from(px), Rounding::Trunc),
        // CSS Box Sizing 3 §5.2.1: a cyclic percentage in an edge resolves against 0
        // during intrinsic sizing, so `calc()` keeps its fixed length terms.
        LengthValue::Calc(_) if basis.is_none() => {
            Ok(resolve_length_slow(value, Some(LayoutUnit::ZERO), calc)?
                .unwrap_or(LayoutUnit::ZERO))
        }
        other => Ok(resolve_length_slow(other, basis, calc)?.unwrap_or(LayoutUnit::ZERO)),
    }
}

/// Used physical margins. CSS Box 4 §3.3 truncates adjoining margins before
/// sizing and placement, while leaving their computed values intact.
#[inline]
pub fn resolve_margins(
    style: &BoxStyle,
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    let mut margins = resolve_signed_edges(&style.margin, basis, calc)?;
    if style.trimmed_margins != [false; 4] {
        for (value, trim) in margins.iter_mut().zip(style.trimmed_margins) {
            if trim {
                *value = LayoutUnit::ZERO;
            }
        }
    }
    Ok(margins)
}

/// Resolve four signed edge lengths (such as margin, with `auto` mapped to zero) against a shared basis.
#[inline]
pub fn resolve_signed_edges(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    if let [LengthValue::Px(t), LengthValue::Px(r), LengthValue::Px(b), LengthValue::Px(l)] =
        *values
    {
        let tb = t.to_bits();
        let rb = r.to_bits();
        let bb = b.to_bits();
        let lb = l.to_bits();
        if ((tb | rb | bb | lb) & 0x7fff_ffff) == 0 {
            return Ok([LayoutUnit::ZERO; 4]);
        }
        let top = LayoutUnit::saturating_from_f64(f64::from(t), Rounding::Trunc)?;
        if tb == bb {
            if tb == rb && tb == lb {
                return Ok([top, top, top, top]);
            }
            if rb == lb {
                let side = LayoutUnit::saturating_from_f64(f64::from(r), Rounding::Trunc)?;
                return Ok([top, side, top, side]);
            }
        }
        return Ok([
            top,
            LayoutUnit::saturating_from_f64(f64::from(r), Rounding::Trunc)?,
            LayoutUnit::saturating_from_f64(f64::from(b), Rounding::Trunc)?,
            LayoutUnit::saturating_from_f64(f64::from(l), Rounding::Trunc)?,
        ]);
    }
    resolve_signed_edges_slow(values, basis, calc)
}

#[cold]
#[inline(never)]
fn resolve_signed_edges_slow(
    values: &[LengthValue; 4],
    basis: Option<LayoutUnit>,
    calc: &CalcTable,
) -> Result<[LayoutUnit; 4], UnitDiagnostic> {
    Ok([
        resolve_signed_one(values[0], basis, calc)?,
        resolve_signed_one(values[1], basis, calc)?,
        resolve_signed_one(values[2], basis, calc)?,
        resolve_signed_one(values[3], basis, calc)?,
    ])
}
