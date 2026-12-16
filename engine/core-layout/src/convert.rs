//! A computed style as the solvers' box style.
use super::CoreLayoutDriver;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::rc::Rc;
use exact_core::{
    layout_seam::LayoutKind,
    style_ir::{
        Align, ComputedStyle, Direction as CoreDir, Display as CoreDisplay,
        FlexDirection as CoreFlexDir, StylePropId, StyleValue,
    },
    CoreFault,
};
use exact_layout::*;

impl CoreLayoutDriver {
    #[inline(always)]
    fn box_length(
        &mut self,
        value: StyleValue,
        signed: bool,
        initial: LengthValue,
    ) -> Result<LengthValue, CoreFault> {
        Ok(match value {
            StyleValue::Auto => LengthValue::Auto,
            StyleValue::Length(n) => LengthValue::Px(n as f32 / 64.),
            StyleValue::Points(bits) => LengthValue::Px(f32::from_bits(bits)),
            StyleValue::Percent(bp) => {
                LengthValue::AuthoredPercent(AuthoredPercentage::from_basis_points(bp))
            }
            StyleValue::Calc(c) => LengthValue::Calc(self.job.intern_calc(CalcExpression {
                px: f64::from(c.length) / 64.,
                fraction: 0.,
                percent: AuthoredPercentage::from_basis_points(c.basis_points),
            })),
            StyleValue::Math(id) => self.resolve_math(id, signed, initial, None)?.0,
            StyleValue::MathPx(id, bits) => {
                self.resolve_before_extension(
                    (u32::from(id), f64::from_le_bytes(bits)),
                    signed,
                    initial,
                    None,
                    [0; 4],
                )?
                .0
            }
            _ => return Err(CoreFault::MalformedStyle),
        })
    }

    /// An absolute container can keep its own solver inputs instead of
    /// replacing a shared cache entry at each position. Tables and
    /// observations can adjust solver inputs after conversion.
    pub(super) fn repositioned(
        &mut self,
        id: exact_core::SlotId,
        style: &ComputedStyle,
    ) -> Result<Option<(Rc<ComputedStyle>, Rc<BoxStyle>)>, CoreFault> {
        if self.tables.is_some() || self.observations.is_some() {
            return Ok(None);
        }
        let Some(meta) = self.nodes.find(&super::slot_key(id)) else {
            return Ok(None);
        };
        let Some(key) = meta.key else {
            return Ok(None);
        };
        if meta.kind != LayoutKind::Container || meta.style.insets == style.insets {
            return Ok(None);
        }
        let old = meta.style.insets;
        let mut next = (*meta.style).clone();
        next.insets = style.insets;
        if next != *style {
            return Ok(None);
        }
        let mut solved = self.job.tree().style(key).clone();
        for (i, from) in old.into_iter().enumerate() {
            let to = style.insets[i];
            if from != to {
                if !matches!((from, to), (StyleValue::Length(_), StyleValue::Length(_))) {
                    return Ok(None);
                }
                solved.inset[i] = self.box_length(to, true, LengthValue::Auto)?;
            }
        }
        Ok(Some((Rc::new(next), Rc::new(solved))))
    }

    fn grouped_length(
        &mut self,
        value: StyleValue,
        mounted: impl FnOnce([i32; 2]) -> i32,
    ) -> Result<LengthValue, CoreFault> {
        let (fallback, inset) = match value {
            StyleValue::ControllerMargin(x) => (x, 0),
            StyleValue::ControllerPadding(x, y) => (x, y),
            _ => return self.box_length(value, true, LengthValue::Px(0.)),
        };
        let slot = self.math_slot.ok_or(CoreFault::MalformedStyle)?;
        self.observe_query(slot);
        let minimum = self.observations.as_ref().unwrap().queries[&slot].minimum_margins;
        let units = minimum
            .map_or(fallback, mounted)
            .checked_add(inset)
            .ok_or(CoreFault::IntegerOverflow)?;
        Ok(LengthValue::Px(units as f32 / 64.))
    }

    fn padding_lengths(
        &mut self,
        values: [StyleValue; 4],
        limits: &mut [Option<i32>; 4],
    ) -> Result<[LengthValue; 4], CoreFault> {
        let initial = LengthValue::Px(0.);
        let mut padding = [initial; 4];
        for (edge, value) in values.into_iter().enumerate() {
            if let StyleValue::Math(id) = value {
                (padding[edge], limits[edge]) =
                    self.resolve_math(id, false, initial, Some(edge))?;
            } else if matches!(value, StyleValue::ControllerPadding(..)) {
                padding[edge] = self.grouped_length(value, |m| m[usize::from(edge == 1)])?;
            } else {
                padding[edge] = self.box_length(value, false, initial)?;
            }
        }
        Ok(padding)
    }

    pub(crate) fn box_style(
        &mut self,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) -> Result<BoxStyle, CoreFault> {
        let uniform_border = style.border.length(0)?.unwrap_or(0).max(0);
        let painted = style.painted_border();
        let border_side = |i: usize| -> Result<LayoutUnit, CoreFault> {
            let sum = uniform_border
                .checked_add(exact_core::layout_seam::point_units(painted[i])?)
                .ok_or(CoreFault::IntegerOverflow)?;
            Ok(LayoutUnit::from_raw(sum))
        };
        if kind == LayoutKind::Scroll && style.flex_direction.reversed() {
            return Err(CoreFault::LayoutRefused(
                exact_core::layout_seam::LayoutRefusalKey::ReverseScroll,
            ));
        }
        let mut ov = style.overflow;
        if kind == LayoutKind::Scroll && !style.written(StylePropId::OVERFLOW_Y) {
            ov[1] = 3;
        }
        let overflow_axis = |code: u16| -> Result<Overflow, CoreFault> {
            match code {
                0 => Ok(Overflow::Visible),
                1 => Ok(Overflow::Hidden),
                2 => Ok(Overflow::Scroll),
                3 => Ok(Overflow::Auto),
                4 => Ok(Overflow::Clip),
                _ => Err(CoreFault::MalformedStyle),
            }
        };
        let display = match style.display {
            CoreDisplay::Block => Display::Block,
            CoreDisplay::Flex => Display::Flex,
            CoreDisplay::None => Display::None,
            CoreDisplay::Grid => Display::Grid,
        };
        let position = match style.position {
            0 => Position::Static,
            1 => Position::Relative,
            2 => Position::Absolute,
            3 => Position::Sticky,
            _ => return Err(CoreFault::MalformedStyle),
        };
        let writing = Writing {
            direction: match style.direction {
                CoreDir::Ltr => Direction::Ltr,
                CoreDir::Rtl => Direction::Rtl,
            },
            mode: WritingMode::HorizontalTb,
        };
        let (ar_auto, ar_pair) = style.aspect_ratio();
        let mut aspect_ratio = ar_pair.and_then(|[w, h]| {
            let r = w / h;
            (w > 0. && h > 0. && r.is_finite() && r > 0.).then(|| AspectRatio::new(w, h))
        });
        let aspect_ratio_content_box = ar_auto && aspect_ratio.is_some();
        let leaf_sizing = match kind {
            LayoutKind::Text | LayoutKind::AbsentText | LayoutKind::ProgressBar => {
                LeafSizing::BlockText
            }
            LayoutKind::TextArea if style.content_sized_field() => LeafSizing::BlockText,
            LayoutKind::NativeView if position == Position::Absolute => LeafSizing::Intrinsic,
            LayoutKind::Image
            | LayoutKind::Svg
            | LayoutKind::WebView
            | LayoutKind::Video
            | LayoutKind::NativeView => LeafSizing::Replaced {
                ratio_from_host: ar_auto || aspect_ratio.is_none(),
            },
            _ => LeafSizing::Intrinsic,
        };
        let mut flex_item_keywords = FlexItemKeywords::default();
        let intrinsic_kw = |v: StyleValue| match v {
            StyleValue::Keyword(0) => Some(IntrinsicSizeKeyword::MinContent),
            StyleValue::Keyword(1) => Some(IntrinsicSizeKeyword::MaxContent),
            StyleValue::Keyword(2) => Some(IntrinsicSizeKeyword::FitContent),
            _ => None,
        };
        let width_kw = intrinsic_kw(style.width);
        let height_kw = intrinsic_kw(style.height);
        let basis_kw = intrinsic_kw(style.flex_basis);
        if width_kw.is_some() {
            flex_item_keywords.set_preferred(0, width_kw);
        }
        if height_kw.is_some() {
            flex_item_keywords.set_preferred(1, height_kw);
        }
        if basis_kw.is_some() {
            flex_item_keywords.set_basis(basis_kw);
        }
        let mut size = [
            if width_kw.is_some() {
                LengthValue::Auto
            } else {
                self.box_length(style.width, false, LengthValue::Auto)?
            },
            if height_kw.is_some() {
                LengthValue::Auto
            } else {
                self.box_length(style.height, false, LengthValue::Auto)?
            },
        ];
        if kind == LayoutKind::Canvas {
            let auto_w = matches!(size[0], LengthValue::Auto);
            let auto_h = matches!(size[1], LengthValue::Auto);
            if auto_w && auto_h {
                size = [LengthValue::Px(300.0), LengthValue::Px(150.0)];
            } else if (auto_w || auto_h) && aspect_ratio.is_none() {
                aspect_ratio = Some(AspectRatio::new(2.0, 1.0));
            }
        }
        let mut limits = [None; 4];
        let mut out = BoxStyle {
            display,
            position,
            inset: [
                self.box_length(style.insets[0], true, LengthValue::Auto)?,
                self.box_length(style.insets[1], true, LengthValue::Auto)?,
                self.box_length(style.insets[2], true, LengthValue::Auto)?,
                self.box_length(style.insets[3], true, LengthValue::Auto)?,
            ],
            size,
            min_size: [
                self.box_length(style.limits[0][0], false, LengthValue::Auto)?,
                self.box_length(style.limits[0][1], false, LengthValue::Auto)?,
            ],
            max_size: [
                self.box_length(style.limits[1][0], false, LengthValue::Auto)?,
                self.box_length(style.limits[1][1], false, LengthValue::Auto)?,
            ],
            box_sizing: if style.border_box {
                BoxSizing::BorderBox
            } else {
                BoxSizing::ContentBox
            },
            padding: self.padding_lengths(style.padding, &mut limits)?,
            margin: [
                // A headerless first section starts at the controller’s list origin.
                self.grouped_length(style.margin[0], |_| 0)?,
                self.grouped_length(style.margin[1], |m| m[1])?,
                self.box_length(style.margin[2], true, LengthValue::Px(0.))?,
                self.grouped_length(style.margin[3], |m| m[0])?,
            ],
            border: LayoutSides {
                top: border_side(0)?,
                right: border_side(1)?,
                bottom: border_side(2)?,
                left: border_side(3)?,
            },
            overflow: [overflow_axis(ov[0])?, overflow_axis(ov[1])?],
            flex_direction: match style.flex_direction {
                CoreFlexDir::Row => FlexDirection::Row,
                CoreFlexDir::Column => FlexDirection::Column,
                CoreFlexDir::RowReverse => FlexDirection::RowReverse,
                CoreFlexDir::ColumnReverse => FlexDirection::ColumnReverse,
            },
            flex_wrap: match style.wrap {
                0 => FlexWrap::Nowrap,
                1 => FlexWrap::Wrap,
                2 => FlexWrap::WrapReverse,
                _ => return Err(CoreFault::MalformedStyle),
            },
            flex_grow: style.grow(),
            flex_shrink: style.shrink(),
            flex_basis: if basis_kw.is_some() {
                LengthValue::Auto
            } else {
                self.box_length(style.flex_basis, false, LengthValue::Auto)?
            },
            flex_item_keywords,
            gap: [
                self.box_length(style.gap[1], false, LengthValue::Px(0.))?,
                self.box_length(style.gap[0], false, LengthValue::Px(0.))?,
            ],
            align_items: match style.align {
                Align::Start => AlignItems::Start,
                Align::Center => AlignItems::Center,
                Align::End => AlignItems::End,
                Align::Stretch => AlignItems::Stretch,
                Align::FlexStart => AlignItems::FlexStart,
                Align::FlexEnd => AlignItems::FlexEnd,
                Align::Baseline => AlignItems::Baseline,
            },
            align_self: pick(&SELF_ALIGNMENT, style.align_self)?,
            justify_content: pick(&CONTENT, style.justify)?.0,
            align_content: pick(&CONTENT, style.align_content)?.1,
            writing,
            leaf_sizing,
            aspect_ratio,
            aspect_ratio_content_box,
            ..Default::default()
        };
        // A declared template with no linked resolver is refused, never laid out as none.
        if let Some(code) = style.justify_items() {
            out.grid_container.justify_items =
                GridAlignment::Standard(pick(&SELF_ALIGNMENT, code)?);
        }
        if let Some(id) = style.grid_columns() {
            let columns = self.columns.as_ref().ok_or(CoreFault::MalformedStyle)?;
            let (fixed, auto_repeat) =
                columns(id, style.grid_rem()).ok_or(CoreFault::MalformedStyle)?;
            out.grid.columns = fixed;
            out.grid_container.auto_repeat[0] = auto_repeat;
        }
        // The block solver reads a positioned box's own alignment from the item's.
        out.grid_item.align_self = GridAlignment::Standard(out.align_self);
        let decode_grid_line = |code: u32| -> GridLine {
            match code >> 30 {
                1 => GridLine::Line(i32::from((code & 0xffff) as i16)),
                2 => GridLine::Span(u32::from((code & 0xffff) as u16)),
                _ => GridLine::Auto,
            }
        };
        if let Some([s, e]) = style.grid_column() {
            out.grid_item.placement[0] = [decode_grid_line(s), decode_grid_line(e)];
        }
        if let Some([s, e]) = style.grid_row() {
            out.grid_item.placement[1] = [decode_grid_line(s), decode_grid_line(e)];
        }
        if kind == LayoutKind::ButtonBox && self.buttons.is_some() {
            exact_layout_block::configure_button_content(&mut out)
                .map_err(|_| CoreFault::MalformedStyle)?;
        }
        if kind == LayoutKind::ProgressBar {
            let em = style.text.size(style.font_size).max(0.);
            if !style.written(StylePropId::WIDTH) && matches!(out.size[0], LengthValue::Auto) {
                out.size[0] = LengthValue::Px(10. * em);
            }
            if !style.written(StylePropId::HEIGHT) && matches!(out.size[1], LengthValue::Auto) {
                out.size[1] = LengthValue::Px(em);
            }
            if !style.written(StylePropId::BOX_SIZING) {
                out.box_sizing = BoxSizing::BorderBox;
            }
            if matches!(out.min_size[0], LengthValue::Auto) {
                out.min_size[0] = LengthValue::Px(0.);
            }
        }
        if kind.is_form_control() {
            let native = style.appearance != 1;
            match kind {
                LayoutKind::Checkbox | LayoutKind::Switch => {
                    out.box_sizing = BoxSizing::BorderBox;
                    if native {
                        out.padding = [LengthValue::Px(0.); 4];
                    }
                }
                LayoutKind::Select
                | LayoutKind::Time
                | LayoutKind::Date
                | LayoutKind::DateTimeLocal
                    if native && !style.written(StylePropId::BOX_SIZING) =>
                {
                    out.box_sizing = BoxSizing::BorderBox;
                }
                LayoutKind::Range
                    if out.size[0].is_percentage()
                        && matches!(out.min_size[0], LengthValue::Auto) =>
                {
                    out.min_size[0] = LengthValue::Px(0.);
                }
                _ => {}
            }
        }
        if kind == LayoutKind::TableCell {
            crate::table::apply_cell_padding(style, self.terminal_tables, &mut out);
        }
        if out.is_scroll_container() && self.math.is_some() {
            if let Some(slot) = self.math_slot {
                self.record_padding(slot, limits);
            }
        }
        Ok(out)
    }
}

fn pick<T: Copy>(table: &[T], index: u16) -> Result<T, CoreFault> {
    table
        .get(usize::from(index))
        .copied()
        .ok_or(CoreFault::MalformedStyle)
}

const SELF_ALIGNMENT: [AlignSelf; 9] = [
    AlignSelf::Auto,
    AlignSelf::Normal,
    AlignSelf::Start,
    AlignSelf::End,
    AlignSelf::Center,
    AlignSelf::FlexStart,
    AlignSelf::FlexEnd,
    AlignSelf::Stretch,
    AlignSelf::Baseline,
];

const CONTENT: [(JustifyContent, AlignContent); 10] = {
    use AlignContent as A;
    use JustifyContent as J;
    [
        (J::Normal, A::Normal),
        (J::Start, A::Start),
        (J::End, A::End),
        (J::Center, A::Center),
        (J::FlexStart, A::FlexStart),
        (J::FlexEnd, A::FlexEnd),
        (J::SpaceBetween, A::SpaceBetween),
        (J::SpaceAround, A::SpaceAround),
        (J::SpaceEvenly, A::SpaceEvenly),
        (J::Stretch, A::Stretch),
    ]
};

#[cfg(test)]
mod tests;
