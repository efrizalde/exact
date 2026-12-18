//! A text, field or native button as the solvers' measured leaf: the host is asked
//! through the session's text source, and each answer is kept until the leaf is replaced.
use super::{flush::ButtonChrome, DriverText};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};
use exact_core::{
    layout_seam::{
        font_size, form_control_size, native_button_size, FontSize, LayoutDriver, LayoutKind,
        MeasureFont, Measurement, OwnedTextRun, TextSource,
    },
    style_ir::{ComputedStyle, TypographyRows},
    CoreFault, SlotId,
};
use exact_layout::*;

#[cfg(exact_button_metrics)]
pub(super) mod button;
mod reservation;
#[cfg(exact_select_control)]
mod select;

pub(crate) struct CoreLeaf {
    kind: LayoutKind,
    text: DriverText,
    extras: Option<Box<reservation::LeafExtras>>,
    font: FontSize,
    measurer: Rc<RefCell<TextSource>>,
    asked: Rc<Cell<u64>>,
    at_width: Cell<Option<(i32, Measurement)>>,
    multiple_widths: Cell<bool>,
    intrinsic: Cell<Option<(Measurement, Measurement)>>,
    /// The first line's baseline from the content top as the host last measured it,
    /// which the box's own baseline (held inside its height) does not state.
    pub(crate) first_line: Cell<i32>,
}

impl CoreLeaf {
    #[cfg(test)]
    pub(crate) fn new(
        kind: LayoutKind,
        text: DriverText,
        font: FontSize,
        measurer: Rc<RefCell<TextSource>>,
        asked: Rc<Cell<u64>>,
    ) -> Self {
        Self::with_natural(kind, text, None, font, None, None, measurer, asked)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_natural(
        kind: LayoutKind,
        text: DriverText,
        reservation: Option<Rc<str>>,
        font: FontSize,
        natural: Option<(f32, f32)>,
        button_chrome: Option<ButtonChrome>,
        measurer: Rc<RefCell<TextSource>>,
        asked: Rc<Cell<u64>>,
    ) -> Self {
        let extras =
            (reservation.is_some() || natural.is_some() || button_chrome.is_some()).then(|| {
                Box::new(reservation::LeafExtras {
                    reservation,
                    natural,
                    button_chrome,
                })
            });
        Self {
            kind,
            text,
            extras,
            font,
            measurer,
            asked,
            at_width: Cell::new(None),
            multiple_widths: Cell::new(false),
            intrinsic: Cell::new(None),
            first_line: Cell::default(),
        }
    }

    fn measure_with(
        &self,
        known: [Option<LayoutUnit>; 2],
        typography: Option<&TypographyRows>,
        runs: Option<&[OwnedTextRun]>,
    ) -> Result<LeafMetrics, LeafFailure> {
        let font = MeasureFont {
            size: self.font,
            typography,
            runs,
        };
        let u = LayoutUnit::from_raw;
        match self.kind {
            LayoutKind::Button => {
                let [def_w, def_h] = native_button_size();
                // A symbol caption has no independent box. The platform measures
                // the whole face, including spacing between the symbol and title.
                let points = |p: f32| {
                    LayoutUnit::from_f64(f64::from(p), Rounding::Ceil).map_or(0, |u| u.raw())
                };
                let (face_w, face_h) = self
                    .natural()
                    .map(|(w, h)| (points(w), points(h)))
                    .unwrap_or_default();
                if let Some(chrome) = self.button_chrome() {
                    let label = self.text.trim();
                    if !label.is_empty() {
                        let measurer = self.measurer.borrow();
                        if let Ok((measured, pts)) = measurer.unwrapped(label, font, i32::MAX) {
                            let mut text_w = measured.width.max(0);
                            let mut text_h = measured.height.max(0);
                            if let Some(p) = pts {
                                if p[0] >= 0.0 {
                                    if let Ok(rw) =
                                        LayoutUnit::from_f64(f64::from(p[0]), Rounding::Ceil)
                                    {
                                        text_w = text_w.max(rw.raw());
                                    }
                                }
                                if p[1] >= 0.0 {
                                    if let Ok(rh) =
                                        LayoutUnit::from_f64(f64::from(p[1]), Rounding::Ceil)
                                    {
                                        text_h = text_h.max(rh.raw());
                                    }
                                }
                            }
                            // Native titles round outward. A fractional button can round
                            // inward on the pixel grid and wrap even a single short word.
                            let [chrome_x, chrome_y, floor] = chrome.dimensions(def_h);
                            if chrome.standard && pts.is_some() {
                                text_w = text_w.saturating_add(63) / 64 * 64;
                            }
                            let max_w = text_w.saturating_add(chrome_x).max(face_w);
                            let min_w = max_w.min(def_w);
                            let h = text_h.saturating_add(chrome_y).max(floor).max(face_h);
                            let mut m = LeafMetrics::fixed([
                                known[0].unwrap_or(u(max_w)),
                                known[1].unwrap_or(u(h)),
                            ]);
                            m.baseline = Some(u(h).min(m.size[1]));
                            m.contributions[0] = MinMaxSizes {
                                min_content: u(min_w),
                                max_content: u(max_w),
                            };
                            m.contributions[1] = MinMaxSizes {
                                min_content: u(h),
                                max_content: u(h),
                            };
                            return Ok(m);
                        }
                    }
                }
                let [w, h] = [def_w.max(face_w), def_h.max(face_h)];
                let mut m =
                    LeafMetrics::fixed([known[0].unwrap_or(u(w)), known[1].unwrap_or(u(h))]);
                m.baseline = Some(u(h).min(m.size[1]));
                m.contributions[0] = MinMaxSizes {
                    min_content: u(w.min(def_w)),
                    max_content: u(w),
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: u(h),
                    max_content: u(h),
                };
                return Ok(m);
            }
            k if k.is_form_control() => {
                let [w, h] = form_control_size(k).unwrap_or([0, 0]);
                #[cfg(exact_select_control)]
                let [w, h] = self.select_size([w, h], font)?;
                let mut m = LeafMetrics::fixed([u(w), u(h)]);
                m.size = [known[0].unwrap_or(u(w)), known[1].unwrap_or(u(h))];
                m.baseline = Some(u(h).min(m.size[1]));
                return Ok(m);
            }
            LayoutKind::Progress => {
                // Indeterminate progress indicator: 20 × 20 points in every column.
                let [w, h] = [20 * 64, 20 * 64];
                let mut m =
                    LeafMetrics::fixed([known[0].unwrap_or(u(w)), known[1].unwrap_or(u(h))]);
                m.baseline = Some(u(h).min(m.size[1]));
                m.contributions[0] = MinMaxSizes {
                    min_content: u(w),
                    max_content: u(w),
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: u(h),
                    max_content: u(h),
                };
                return Ok(m);
            }
            LayoutKind::ProgressBar => {
                // Determinate progress bar: 10em × 1em of the node's own font size.
                let h = self.font.units.max(0);
                let w = h.saturating_mul(10);
                let mut m =
                    LeafMetrics::fixed([known[0].unwrap_or(u(w)), known[1].unwrap_or(u(h))]);
                m.baseline = Some(u(h).min(m.size[1]));
                m.contributions[0] = MinMaxSizes {
                    min_content: u(w),
                    max_content: u(w),
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: u(h),
                    max_content: u(h),
                };
                return Ok(m);
            }
            LayoutKind::Svg | LayoutKind::Video => {
                let iw = u(300 * 64);
                let ih = u(150 * 64);
                let mut m = LeafMetrics::fixed([known[0].unwrap_or(iw), known[1].unwrap_or(ih)]);
                m.has_natural_size = false;
                m.contributions[0] = MinMaxSizes {
                    min_content: LayoutUnit::ZERO,
                    max_content: iw,
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: ih,
                    max_content: ih,
                };
                m.ratio = self.natural().map(|(w, h)| f64::from(w) / f64::from(h));
                return Ok(m);
            }
            LayoutKind::NativeView => {
                let (iw, ih, has_natural) = if let Some((w, h)) = self.natural() {
                    (
                        LayoutUnit::saturating_from_f64(f64::from(w), Rounding::NearestAway)
                            .map_err(|_| LeafFailure::InvalidReply)?,
                        LayoutUnit::saturating_from_f64(f64::from(h), Rounding::NearestAway)
                            .map_err(|_| LeafFailure::InvalidReply)?,
                        true,
                    )
                } else {
                    (LayoutUnit::ZERO, LayoutUnit::ZERO, false)
                };
                let mut m = LeafMetrics::fixed([known[0].unwrap_or(iw), known[1].unwrap_or(ih)]);
                m.has_natural_size = has_natural;
                m.contributions[0] = MinMaxSizes {
                    min_content: LayoutUnit::ZERO,
                    max_content: iw,
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: ih,
                    max_content: ih,
                };
                m.ratio = self
                    .natural()
                    .filter(|&(w, h)| w > 0.0 && h > 0.0)
                    .map(|(w, h)| f64::from(w) / f64::from(h));
                return Ok(m);
            }
            LayoutKind::WebView => {
                if let Some((w, h)) = self.natural() {
                    let iw = LayoutUnit::saturating_from_f64(f64::from(w), Rounding::NearestAway)
                        .map_err(|_| LeafFailure::InvalidReply)?;
                    let ih = LayoutUnit::saturating_from_f64(f64::from(h), Rounding::NearestAway)
                        .map_err(|_| LeafFailure::InvalidReply)?;
                    let mut m =
                        LeafMetrics::fixed([known[0].unwrap_or(iw), known[1].unwrap_or(ih)]);
                    m.has_natural_size = true;
                    m.contributions[0] = MinMaxSizes {
                        min_content: LayoutUnit::ZERO,
                        max_content: iw,
                    };
                    m.contributions[1] = MinMaxSizes {
                        min_content: ih,
                        max_content: ih,
                    };
                    m.ratio = Some(f64::from(w) / f64::from(h));
                    return Ok(m);
                }
                let iw = u(300 * 64);
                let ih = u(150 * 64);
                let mut m = LeafMetrics::fixed([known[0].unwrap_or(iw), known[1].unwrap_or(ih)]);
                m.has_natural_size = false;
                m.contributions[0] = MinMaxSizes {
                    min_content: LayoutUnit::ZERO,
                    max_content: iw,
                };
                m.contributions[1] = MinMaxSizes {
                    min_content: ih,
                    max_content: ih,
                };
                return Ok(m);
            }
            LayoutKind::Image => {
                let Some((w, h)) = self.natural() else {
                    let mut m = LeafMetrics::fixed([
                        known[0].unwrap_or(LayoutUnit::ZERO),
                        known[1].unwrap_or(LayoutUnit::ZERO),
                    ]);
                    m.has_natural_size = false;
                    m.contributions = [MinMaxSizes {
                        min_content: LayoutUnit::ZERO,
                        max_content: LayoutUnit::ZERO,
                    }; 2];
                    return Ok(m);
                };
                let iw = LayoutUnit::saturating_from_f64(f64::from(w), Rounding::NearestAway)
                    .map_err(|_| LeafFailure::InvalidReply)?;
                let ih = LayoutUnit::saturating_from_f64(f64::from(h), Rounding::NearestAway)
                    .map_err(|_| LeafFailure::InvalidReply)?;
                let mut m = LeafMetrics::fixed([iw, ih]);
                m.ratio = Some(f64::from(w) / f64::from(h));
                return m.measure(known);
            }
            LayoutKind::AbsentText if runs.is_none() => {
                let measurer = self.measurer.borrow();
                if measurer.point_geometry() {
                    let mut m = LeafMetrics::fixed([
                        known[0].unwrap_or(LayoutUnit::ZERO),
                        known[1].unwrap_or(LayoutUnit::ZERO),
                    ]);
                    m.baseline = Some(LayoutUnit::ZERO);
                    m.contributions[0] = MinMaxSizes {
                        min_content: LayoutUnit::ZERO,
                        max_content: LayoutUnit::ZERO,
                    };
                    m.contributions[1] = MinMaxSizes {
                        min_content: LayoutUnit::ZERO,
                        max_content: LayoutUnit::ZERO,
                    };
                    return Ok(m);
                }
            }
            LayoutKind::Field | LayoutKind::TextArea => {
                // The sample is measured at the width offered, and its answer kept
                // under that width: unoffered in the intrinsic slot, offered in the other.
                let multiline = self.kind == LayoutKind::TextArea;
                let w = known[0].map_or(i32::MAX, LayoutUnit::raw);
                let kept = match known[0] {
                    None => self.intrinsic.get().map(|(m, _)| m),
                    Some(_) => self
                        .at_width
                        .get()
                        .filter(|(at, _)| *at == w)
                        .map(|(_, m)| m),
                };
                let nat = if let Some(m) = kept {
                    m
                } else {
                    self.asked.set(self.asked.get() + 1);
                    let measurer = self.measurer.borrow();
                    let m = measurer
                        .field_receipt(multiline, font, w)
                        .map_err(|_| LeafFailure::InvalidReply)?
                        .0;
                    if m.width < 0 || m.height < 0 || m.baseline < 0 || m.baseline > m.height {
                        return Err(LeafFailure::InvalidReply);
                    }
                    match known[0] {
                        None => self.intrinsic.set(Some((m, m))),
                        Some(_) => self.at_width.set(Some((w, m))),
                    }
                    m
                };
                let nat_h = if multiline {
                    if let Some((rows, _)) = self.natural() {
                        if rows.is_finite() && rows >= 1.0 && (rows - 2.0).abs() > f32::EPSILON {
                            ((f64::from(nat.height) * f64::from(rows) / 2.0) + 0.5) as i32
                        } else {
                            nat.height
                        }
                    } else {
                        nat.height
                    }
                } else {
                    nat.height
                };
                let size = [
                    known[0].unwrap_or(u(nat.width)),
                    known[1].unwrap_or(u(nat_h)),
                ];
                let mut out = LeafMetrics::fixed(size);
                out.baseline = Some(u(nat.baseline).min(size[1]));
                self.first_line.set(nat.baseline);
                out.contributions[0] = MinMaxSizes {
                    min_content: u(nat.width),
                    max_content: u(nat.width),
                };
                out.contributions[1] = MinMaxSizes {
                    min_content: u(nat_h),
                    max_content: u(nat_h),
                };
                return Ok(out);
            }
            _ => {}
        }

        // Plain Text (or hostless AbsentText): fast path when inline width is already known.
        if let Some(w) = known[0] {
            let m = if let Some((_, cached)) = self.at_width.get().filter(|(cw, _)| *cw == w.raw())
            {
                cached
            } else {
                self.asked.set(self.asked.get() + 1);
                let measurer = self.measurer.borrow();
                let m = text_at_width(&self.text, &measurer, font, w.raw(), || {
                    self.reservation_bounds(&measurer, font)
                })?;
                if self.at_width.replace(Some((w.raw(), m))).is_some() {
                    self.multiple_widths.set(true);
                }
                m
            };
            let size = [w, known[1].unwrap_or(u(m.height))];
            let mut out = LeafMetrics::fixed(size);
            out.baseline = Some(u(m.baseline).min(size[1]));
            self.first_line.set(m.baseline);
            out.contributions[0] = MinMaxSizes {
                min_content: w,
                max_content: w,
            };
            out.contributions[1] = MinMaxSizes {
                min_content: u(m.height),
                max_content: u(m.height),
            };
            return Ok(out);
        }

        // Unconstrained / intrinsic query: measure unwrapped + min_content once and cache.
        let (nat, min) = if let Some(pair) = self.intrinsic.get() {
            pair
        } else {
            self.asked.set(self.asked.get() + 2);
            let measurer = self.measurer.borrow();
            let summary = |width| {
                runs.is_none()
                    .then(|| self.text.measure(&measurer, font, width))
                    .flatten()
            };
            let (mut nat, pts) = summary(i32::MAX)
                .map(|r| r.map(|m| (m, None)))
                .unwrap_or_else(|| measurer.unwrapped(&self.text, font, i32::MAX))
                .map_err(|_| LeafFailure::InvalidReply)?;
            if let Some(p) = pts {
                // Ceil float unwrapped width onto the 1/64 px grid so a fit-content
                // container never offers a rounded-down width that forces an extra wrap.
                if p[0] >= 0. {
                    if let Ok(u) = LayoutUnit::from_f64(f64::from(p[0]), Rounding::Ceil) {
                        nat.width = nat.width.max(u.raw());
                    }
                }
            }
            let mut min = summary(0)
                .unwrap_or_else(|| measurer.min_content(&self.text, font))
                .map_err(|_| LeafFailure::InvalidReply)?;
            if let Some((res_w, res_h)) = self.reservation_bounds(&measurer, font)? {
                nat.width = nat.width.max(res_w);
                nat.height = nat.height.max(res_h);
                min.width = min.width.max(res_w);
                min.height = min.height.max(res_h);
            }
            if nat.width < 0
                || nat.height < 0
                || nat.baseline < 0
                || nat.baseline > nat.height
                || min.width < 0
                || min.height < 0
            {
                return Err(LeafFailure::InvalidReply);
            }
            self.intrinsic.set(Some((nat, min)));
            (nat, min)
        };
        let min_w = min.width.min(nat.width);
        let size = [u(nat.width), known[1].unwrap_or(u(nat.height))];
        let mut out = LeafMetrics::fixed(size);
        out.baseline = Some(u(nat.baseline).min(size[1]));
        self.first_line.set(nat.baseline);
        out.contributions[0] = MinMaxSizes {
            min_content: u(min_w),
            max_content: u(nat.width),
        };
        out.contributions[1] = MinMaxSizes {
            min_content: u(nat.height),
            max_content: u(nat.height),
        };
        Ok(out)
    }
}

/// A line within one layout unit of its offer fits (LLP 1186). Ask the host
/// at that allowance while keeping the offered width for the box.
pub(super) fn text_at_width(
    text: &DriverText,
    measurer: &TextSource,
    font: MeasureFont<'_>,
    width: i32,
    reservation: impl FnOnce() -> Result<Option<(i32, i32)>, LeafFailure>,
) -> Result<Measurement, LeafFailure> {
    let offer = width.saturating_add(1);
    let mut m = if font.runs.is_none() {
        text.measure(measurer, font, offer)
            .unwrap_or_else(|| measurer.receipt(text, font, offer).map(|r| r.0))
    } else {
        measurer.receipt(text, font, offer).map(|r| r.0)
    }
    .map_err(|_| LeafFailure::InvalidReply)?;
    if let Some((_, height)) = reservation()? {
        m.height = m.height.max(height);
    }
    if m.width < 0 || m.height < 0 || m.baseline < 0 || m.baseline > m.height {
        return Err(LeafFailure::InvalidReply);
    }
    Ok(m)
}

impl MeasureLeaf for CoreLeaf {
    fn text_offer(
        &self,
        width: Option<LayoutUnit>,
    ) -> Result<Option<[LayoutUnit; 3]>, LeafFailure> {
        if self.kind != LayoutKind::Text
            || self.multiple_widths.get()
            || self.intrinsic.get().is_some()
            || self.extras.is_some()
            || !self.natural_block_is_final()
        {
            return Ok(None);
        }
        // At a known width only the natural height and unclamped baseline can
        // vary with the label. They determine the answer at every block cap.
        if let Some(w) = width {
            self.measure([Some(w), None])?;
        }
        Ok(self
            .at_width
            .get()
            .map(|(w, m)| [w, m.height, m.baseline].map(LayoutUnit::from_raw)))
    }

    fn first_line(&self) -> i32 {
        self.first_line.get()
    }

    fn natural_block_is_final(&self) -> bool {
        !matches!(
            self.kind,
            LayoutKind::Image
                | LayoutKind::Svg
                | LayoutKind::WebView
                | LayoutKind::Video
                | LayoutKind::NativeView
        ) && !self.measurer.borrow().uses_custom_measurer()
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.measure_with(known, None, None)
    }
}

impl super::NodeMeta {
    pub(crate) fn owns_caption(&self) -> bool {
        self.kind == LayoutKind::Button
            || (cfg!(exact_select_control) && self.kind == LayoutKind::Select)
    }

    fn leaf_key(&self) -> Result<Option<NodeKey>, CoreFault> {
        if self.is_caption {
            return Ok(None);
        }
        self.key.map(Some).ok_or(CoreFault::StaleSlot)
    }
}

impl super::CoreLayoutDriver {
    pub(crate) fn keeps_line_lengths(&self, kind: LayoutKind, style: &ComputedStyle) -> bool {
        !self.is_tier2_text(kind, style)
            && matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
            && self.measurer.borrow().uses_default_grid()
    }

    pub(crate) fn is_measured_leaf(kind: LayoutKind) -> bool {
        kind.is_text()
            || kind.is_form_control()
            || matches!(
                kind,
                LayoutKind::Button
                    | LayoutKind::Progress
                    | LayoutKind::ProgressBar
                    | LayoutKind::Image
                    | LayoutKind::Svg
                    | LayoutKind::WebView
                    | LayoutKind::Video
                    | LayoutKind::NativeView
            )
    }

    pub(crate) fn make_leaf(
        &self,
        id: SlotId,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &DriverText,
        markdown: bool,
    ) -> Rc<dyn MeasureLeaf> {
        let natural = self.intrinsic.get(&id).copied();
        let reservation = self.reservations.get(&id).cloned();
        #[cfg(exact_select_control)]
        let reservation = self.option_labels(id, kind).or(reservation);
        let label = matches!(kind, LayoutKind::Text | LayoutKind::AbsentText);
        let transform = style.text_transform();
        let text = if label && transform != 0 {
            let transformed = exact_core::style_ir::apply_text_transform(text, transform);
            DriverText::from_owned(transformed.into_owned())
        } else {
            text.clone()
        };
        let font = font_size(kind, style).with_markdown(markdown);
        let (measured_kind, text, reservation) =
            if kind == LayoutKind::TextArea && style.content_sized_field() {
                let value = if text.is_empty() {
                    reservation.as_deref().unwrap_or("")
                } else {
                    &text
                };
                // Keep a caret line in an empty editor and after a final hard break.
                let measured = if value.is_empty() || value.ends_with('\n') {
                    DriverText::from_owned(format!("{value}\u{200b}"))
                } else if text.is_empty() {
                    DriverText::from_owned(value.into())
                } else {
                    text
                };
                (LayoutKind::Text, measured, None)
            } else {
                (kind, text, reservation)
            };
        let leaf = CoreLeaf::with_natural(
            measured_kind,
            text,
            reservation,
            font,
            natural,
            None,
            self.measurer.clone(),
            self.asked.clone(),
        );
        if let Some(runs) = self
            .text_runs
            .get(&id)
            .filter(|_| matches!(kind, LayoutKind::Text | LayoutKind::AbsentText))
        {
            let typography = self
                .typography
                .is_some()
                .then(|| style.measurement_typography())
                .flatten();
            Rc::new(MultiRunLeaf {
                base: leaf,
                typography,
                runs: runs.clone(),
            })
        } else {
            match self.typography {
                Some(attach) => attach(leaf, style),
                None => Rc::new(leaf),
            }
        }
    }

    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    pub(crate) fn refresh_text_leaves(&mut self) {
        let leaves: Vec<_> = self
            .nodes
            .iter()
            .filter_map(|(_, meta)| {
                let key = meta.key?;
                let kind = meta.kind;
                #[cfg(not(exact_host_appkit))]
                if kind != LayoutKind::Button {
                    return None;
                }
                if meta.is_caption
                    || !self.uses_measured_leaf(kind, &meta.style)
                    || !(kind.is_text() || kind.is_form_control() || kind == LayoutKind::Button)
                {
                    return None;
                }
                Some((*self.key_to_slot.find(&key)?, key, kind))
            })
            .collect();
        for (id, key, kind) in leaves {
            if kind == LayoutKind::Button && self.native_button_sizing {
                self.mark_button_dirty(id);
            } else {
                self.refresh_leaf(id, key);
            }
        }
    }

    pub(crate) fn refresh_leaf(&mut self, id: SlotId, key: NodeKey) {
        self.save_meta(id);
        let meta = self.nodes.find(&super::slot_key(id)).unwrap();
        let leaf = self.make_leaf(id, meta.kind, &meta.style, &meta.text, meta.markdown);
        self.job.txn_set_leaf(key, Some(leaf));
        let meta = self.nodes.find_mut(&super::slot_key(id)).unwrap();
        meta.leaf_stale = false;
        self.releafed.push(id);
    }

    pub(crate) fn clear_text_runs(&mut self, id: SlotId) {
        if self.text_runs.contains_key(&id) {
            if self.txn_active && self.text_runs_before.is_none() {
                self.text_runs_before = Some(self.text_runs.clone());
            }
            self.text_runs.remove(&id);
        }
    }

    pub(crate) fn set_slot_text_runs(
        &mut self,
        id: SlotId,
        runs: Option<alloc::boxed::Box<[OwnedTextRun]>>,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&super::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        if !matches!(kind, LayoutKind::Text | LayoutKind::AbsentText) {
            return Err(CoreFault::TypeMismatch);
        }
        let next: Option<Rc<[OwnedTextRun]>> = match runs {
            Some(boxed) => {
                if boxed.is_empty() {
                    None
                } else {
                    for run in boxed.iter() {
                        if !run.size.is_finite()
                            || run.size <= 0.
                            || run.leading.is_some_and(|l| !l.is_finite() || l < 0.)
                            || !run.letter_spacing.is_finite()
                        {
                            return Err(CoreFault::MalformedStyle);
                        }
                    }
                    Some(Rc::from(boxed))
                }
            }
            None => None,
        };
        if self.text_runs.get(&id).map(|r| r.as_ref()) == next.as_deref() {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        if self.txn_active && self.text_runs_before.is_none() {
            self.text_runs_before = Some(self.text_runs.clone());
        }
        match next {
            Some(runs) => {
                self.text_runs.insert(id, runs);
            }
            None => {
                self.text_runs.remove(&id);
            }
        }
        if let Some(key) = key {
            if self.is_tier2_text(kind, &meta.style) {
                self.sync_inline_text_runs(id, key, kind, &meta.style.clone(), &meta.text.clone());
            } else {
                self.refresh_leaf(id, key);
            }
        }
        Ok(())
    }

    pub(crate) fn clear_intrinsic(&mut self, id: SlotId) {
        if self.intrinsic.contains_key(&id) {
            if self.txn_active && self.intrinsic_before.is_none() {
                self.intrinsic_before = Some(self.intrinsic.clone());
            }
            self.intrinsic.remove(&id);
        }
    }

    pub(crate) fn set_image_intrinsic(
        &mut self,
        id: SlotId,
        size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&super::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        if !matches!(
            kind,
            LayoutKind::Image
                | LayoutKind::Svg
                | LayoutKind::WebView
                | LayoutKind::Field
                | LayoutKind::TextArea
                | LayoutKind::NativeView
        ) {
            return Err(CoreFault::TypeMismatch);
        }
        if let Some((w, h)) = size {
            if !(w.is_finite() && h.is_finite() && w > 0. && h > 0.) {
                return Err(CoreFault::MalformedStyle);
            }
        }
        if self.intrinsic.get(&id).copied() == size {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        if self.txn_active && self.intrinsic_before.is_none() {
            self.intrinsic_before = Some(self.intrinsic.clone());
        }
        if let Some(pair) = size {
            self.intrinsic.insert(id, pair);
        } else {
            self.intrinsic.remove(&id);
        }
        if let Some(key) = key {
            self.refresh_leaf(id, key);
        } else if kind == LayoutKind::Image {
            self.mark_button_dirty(id);
        }
        Ok(())
    }
}

pub(crate) type Typography = fn(CoreLeaf, &ComputedStyle) -> Rc<dyn MeasureLeaf>;

pub(crate) fn enable_typography(driver: &mut super::CoreLayoutDriver) {
    driver.typography = Some(|base, style| match style.measurement_typography() {
        Some(typography) => Rc::new(TypographicLeaf { base, typography }),
        None => Rc::new(base),
    });
}

impl super::CoreLayoutDriver {
    fn is_fixed_text(&self, meta: &super::NodeMeta, changed: &DriverText, had_runs: bool) -> bool {
        let definite = |v: exact_core::style_ir::StyleValue| {
            matches!(
                v,
                exact_core::style_ir::StyleValue::Length(_)
                    | exact_core::style_ir::StyleValue::Points(_)
            )
        };
        !had_runs
            && meta.kind == LayoutKind::Text
            && meta.key.is_some()
            && definite(meta.style.width)
            && definite(meta.style.height)
            && meta.style.shrink() == 0.0
            && meta.style.flex_basis == exact_core::style_ir::StyleValue::Auto
            && meta.style.align_self == 0
            // A baseline-aligned parent can read a different baseline at the same size.
            && !meta.parent.and_then(|p| self.nodes.find(&super::slot_key(p)))
                .is_some_and(|pm| pm.style.align == exact_core::style_ir::Align::Baseline)
            && !meta.text.is_empty()
            && !changed.is_empty()
            && !meta.text.contains('\n')
            && !changed.contains('\n')
    }

    pub(crate) fn apply_text_leaf(
        &mut self,
        id: SlotId,
        changed: DriverText,
        had_runs: bool,
    ) -> Result<(), CoreFault> {
        let meta = self.nodes.find(&super::slot_key(id)).unwrap();
        let measured = !meta.is_caption && self.uses_measured_leaf(meta.kind, &meta.style);
        let fixed_text = measured && self.is_fixed_text(meta, &changed, had_runs);
        let leaf = if measured && !fixed_text {
            let key = meta.key.ok_or(CoreFault::StaleSlot)?;
            Some((
                key,
                self.make_leaf(id, meta.kind, &meta.style, &changed, meta.markdown),
            ))
        } else {
            None
        };
        if meta.is_caption {
            self.mark_button_dirty(id);
        }
        let slot = super::slot_key(id);
        let meta = self.nodes.find_mut(&slot).unwrap();
        // A later box edit gets its own record. Rollback restores that box
        // before restoring its original label.
        if self.txn_active && !self.meta_saved.contains(&slot) && self.text_saved.insert(slot) {
            self.undo.push(super::DriverUndo::Text {
                slot: id,
                text: core::mem::take(&mut meta.text),
                stale: meta.leaf_stale,
            });
        }
        meta.text = changed;
        if let Some((key, leaf)) = leaf {
            self.job.txn_set_leaf(key, Some(leaf));
            meta.leaf_stale = false;
            self.releafed.push(id);
        } else if fixed_text {
            meta.leaf_stale = true;
        } else {
            self.sync_slot_inline_text(id)?;
        }
        Ok(())
    }

    pub(crate) fn releaf_stale_children(&mut self, parent_key: NodeKey) {
        for child in self.job.tree().children(parent_key).to_vec() {
            let Some(&slot) = self.key_to_slot.find(&child) else {
                continue;
            };
            let Some(meta) = self.nodes.find(&super::slot_key(slot)) else {
                continue;
            };
            if !meta.leaf_stale
                || meta.is_caption
                || !self.uses_measured_leaf(meta.kind, &meta.style)
            {
                continue;
            }
            self.refresh_leaf(slot, child);
        }
    }
}

/// Select the extended measurement payload for a product with typography declarations.
pub fn with_typography(driver: Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, String> {
    let mut driver = (driver as Box<dyn core::any::Any>)
        .downcast::<super::CoreLayoutDriver>()
        .map_err(|_| "typography requires the core layout driver")?;
    enable_typography(&mut driver);
    Ok(driver)
}

struct TypographicLeaf {
    base: CoreLeaf,
    typography: TypographyRows,
}

/// The leaf a node with these measurement typography rows is given.
#[cfg(test)]
pub(crate) fn styled(base: CoreLeaf, typography: TypographyRows) -> Rc<dyn MeasureLeaf> {
    Rc::new(TypographicLeaf { base, typography })
}

impl MeasureLeaf for TypographicLeaf {
    fn first_line(&self) -> i32 {
        self.base.first_line()
    }

    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base.measure_with(known, Some(&self.typography), None)
    }
}

struct MultiRunLeaf {
    base: CoreLeaf,
    typography: Option<TypographyRows>,
    runs: Rc<[OwnedTextRun]>,
}

impl MeasureLeaf for MultiRunLeaf {
    fn first_line(&self) -> i32 {
        self.base.first_line()
    }

    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base
            .measure_with(known, self.typography.as_ref(), Some(&self.runs))
    }
}

#[cfg(test)]
mod tests;
