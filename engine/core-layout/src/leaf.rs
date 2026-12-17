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
    reservation: Option<Rc<str>>,
    font: FontSize,
    natural: Option<(f32, f32)>,
    /// Fallback allowances for a native title (LLP 1258.003 D1).
    button_chrome: Option<ButtonChrome>,
    measurer: Rc<RefCell<TextSource>>,
    asked: Rc<Cell<u64>>,
    at_width: Cell<Option<(i32, Measurement)>>,
    intrinsic: Cell<Option<(Measurement, Measurement)>>,
    /// The first line's baseline from the content top as the host last measured it,
    /// which the box's own baseline (held inside its height) does not state.
    pub(crate) first_line: Rc<Cell<i32>>,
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
        Self {
            kind,
            text,
            reservation,
            font,
            natural,
            button_chrome,
            measurer,
            asked,
            at_width: Cell::new(None),
            intrinsic: Cell::new(None),
            first_line: Rc::default(),
        }
    }

    fn reservation_bounds(
        &self,
        measurer: &TextSource,
        font: MeasureFont<'_>,
    ) -> Result<Option<(i32, i32)>, LeafFailure> {
        let Some(res) = self.reservation.as_deref() else {
            return Ok(None);
        };
        let mut max_w = 0i32;
        let mut max_h = 0i32;
        for line in res.lines() {
            let (mut cand, pts) = measurer
                .unwrapped(line, font, i32::MAX)
                .map_err(|_| LeafFailure::InvalidReply)?;
            if let Some(p) = pts {
                if p[0] >= 0. {
                    if let Ok(u) = LayoutUnit::from_f64(f64::from(p[0]), Rounding::Ceil) {
                        cand.width = cand.width.max(u.raw());
                    }
                }
            }
            if cand.width < 0 || cand.height < 0 {
                return Err(LeafFailure::InvalidReply);
            }
            max_w = max_w.max(cand.width);
            max_h = max_h.max(cand.height);
        }
        Ok(Some((max_w, max_h)))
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
                    .natural
                    .map(|(w, h)| (points(w), points(h)))
                    .unwrap_or_default();
                if let Some(chrome) = self.button_chrome {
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
                m.ratio = self.natural.map(|(w, h)| f64::from(w) / f64::from(h));
                return Ok(m);
            }
            LayoutKind::NativeView => {
                let (iw, ih, has_natural) = if let Some((w, h)) = self.natural {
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
                    .natural
                    .filter(|&(w, h)| w > 0.0 && h > 0.0)
                    .map(|(w, h)| f64::from(w) / f64::from(h));
                return Ok(m);
            }
            LayoutKind::WebView => {
                if let Some((w, h)) = self.natural {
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
                let Some((w, h)) = self.natural else {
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
                    if let Some((rows, _)) = self.natural {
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
                // A line within one layout unit of its offer fits (LLP 1186, the
                // solvers' `exact_layout_unit::fits`): the host is asked at the offer
                // and that allowance, and the box keeps the offered width.
                // The hostless grid answers from the text's retained summary.
                let offer = w.raw().saturating_add(1);
                let mut m = if runs.is_none() {
                    self.text
                        .measure(&measurer, font, offer)
                        .unwrap_or_else(|| measurer.receipt(&self.text, font, offer).map(|r| r.0))
                } else {
                    measurer.receipt(&self.text, font, offer).map(|r| r.0)
                }
                .map_err(|_| LeafFailure::InvalidReply)?;
                if let Some((_, res_h)) = self.reservation_bounds(&measurer, font)? {
                    m.height = m.height.max(res_h);
                }
                if m.width < 0 || m.height < 0 || m.baseline < 0 || m.baseline > m.height {
                    return Err(LeafFailure::InvalidReply);
                }
                self.at_width.set(Some((w.raw(), m)));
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

impl MeasureLeaf for CoreLeaf {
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
    ) -> (Rc<dyn MeasureLeaf>, Rc<Cell<i32>>) {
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
        let first_line = leaf.first_line.clone();
        let leaf: Rc<dyn MeasureLeaf> = if let Some(runs) = self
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
        };
        (leaf, first_line)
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
        let (leaf, cell) = self.make_leaf(id, meta.kind, &meta.style, &meta.text, meta.markdown);
        self.job.txn_set_leaf(key, Some(leaf));
        let meta = self.nodes.find_mut(&super::slot_key(id)).unwrap();
        meta.first_line = Some(cell);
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
        // shortcut: checks direct parent baseline alignment; multi-level/contents/table baseline
        // inheritance still uses the initial leaf's baseline, which only differs on fallback fonts.
        let parent_baseline = meta
            .parent
            .and_then(|p| self.nodes.find(&super::slot_key(p)))
            .is_some_and(|pm| pm.style.align == exact_core::style_ir::Align::Baseline);
        !had_runs
            && meta.kind == LayoutKind::Text
            && !meta.is_caption
            && definite(meta.style.width)
            && definite(meta.style.height)
            && meta.style.shrink() == 0.0
            && meta.style.flex_basis == exact_core::style_ir::StyleValue::Auto
            && meta.style.align_self == 0
            && !parent_baseline
            && meta.first_line.is_some()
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
        let fixed_text = self.is_fixed_text(meta, &changed, had_runs);
        let leaf =
            if !meta.is_caption && self.uses_measured_leaf(meta.kind, &meta.style) && !fixed_text {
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
        self.save_meta(id);
        let meta = self.nodes.find_mut(&super::slot_key(id)).unwrap();
        meta.text = changed;
        if let Some((key, (leaf, cell))) = leaf {
            self.job.txn_set_leaf(key, Some(leaf));
            meta.first_line = Some(cell);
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
    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base
            .measure_with(known, self.typography.as_ref(), Some(&self.runs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_core::{
        layout_seam::{Constraints, SessionInputs, TextRequest},
        style_ir::{StyleOperand, StylePropId, StyleValue},
    };

    #[test]
    fn plain_text_leaf_attaches_only_measurement_typography() {
        assert_eq!(std::mem::size_of::<FontSize>(), 24);
        assert!(std::mem::size_of::<CoreLeaf>() < std::mem::size_of::<TypographicLeaf>());
        let measure = |declaration| {
            let seen = Rc::new(RefCell::new(Vec::new()));
            let captured = seen.clone();
            let measure = Rc::new(move |r: &TextRequest<'_>| {
                captured.borrow_mut().push(r.typography);
                [10., 20., 15.]
            });
            let mut session = SessionInputs {
                measure: Some(measure),
                ..SessionInputs::from(1)
            }
            .session();
            session.set_layout_driver(Some(
                with_typography(crate::driver_block_without_inline()).unwrap(),
            ));
            session
                .turn(|turn| {
                    let id = turn.layout_node(
                        "text",
                        None,
                        LayoutKind::Text,
                        Constraints::new(100 * 64, 100 * 64),
                        Default::default(),
                    )?;
                    if let Some((property, value)) = declaration {
                        turn.set_style_value(id, property, Some(StyleOperand::Value(value)))?;
                    }
                    Ok(())
                })
                .unwrap();
            let requests = seen.borrow();
            assert!(!requests.is_empty());
            assert!(requests.iter().all(|r| *r == requests[0]));
            requests[0]
        };
        let plain = measure(None);
        assert_eq!(plain, TypographyRows::default());
        let decorated = measure(Some((StylePropId::TEXT_DECORATION, StyleValue::Keyword(1))));
        assert_eq!(plain, decorated);
        let spaced = measure(Some((
            StylePropId::LETTER_SPACING,
            StyleValue::Factor(2.0f32.to_bits()),
        )));
        assert_eq!(
            spaced,
            TypographyRows {
                spacing: 2.0f32.to_bits(),
                ..plain
            }
        );
    }

    #[test]
    fn multi_run_tier1_leaf_measures_distinct_runs_and_rolls_back() {
        use exact_core::style_ir::TextFace;
        let seen: Rc<RefCell<Vec<Vec<(String, f32, u16, f32)>>>> = Rc::new(RefCell::new(vec![]));
        let cap = seen.clone();
        let measure = Rc::new(move |r: &TextRequest<'_>| {
            if r.runs.is_empty() {
                cap.borrow_mut().push(vec![(
                    r.text.to_string(),
                    r.size,
                    r.weight,
                    f32::from_bits(r.typography.spacing),
                )]);
                [r.text.len() as f32 * r.size * 0.5, r.size * 1.2, r.size]
            } else {
                let mut rows = Vec::with_capacity(r.runs.len());
                let mut w = 0.0f32;
                let mut max_s = 0.0f32;
                for run in r.runs {
                    rows.push((
                        run.text.to_string(),
                        run.size,
                        run.weight,
                        run.letter_spacing,
                    ));
                    w += run.text.len() as f32 * (run.size * 0.5 + run.letter_spacing);
                    max_s = max_s.max(run.size);
                }
                cap.borrow_mut().push(rows);
                [w, max_s * 1.2, max_s]
            }
        });
        let mut session = SessionInputs {
            measure: Some(measure),
            ..SessionInputs::from(1)
        }
        .session();
        session.set_layout_driver(Some(
            with_typography(crate::driver_block_without_inline()).unwrap(),
        ));
        let mut text_id = SlotId::initial(0);
        session
            .turn(|turn| {
                text_id = turn.layout_node(
                    "Hello bold link",
                    None,
                    LayoutKind::Text,
                    Constraints::new(400 * 64, 400 * 64),
                    Default::default(),
                )?;
                Ok(())
            })
            .unwrap();
        let plain_out = session.layout_output(text_id).unwrap();
        seen.borrow_mut().clear();

        let runs = vec![
            OwnedTextRun {
                text: "Hello ".into(),
                size: 16.,
                weight: 400,
                face: TextFace::default(),
                leading: None,
                letter_spacing: 0.,
                ..Default::default()
            },
            OwnedTextRun {
                text: "bold ".into(),
                size: 24.,
                weight: 700,
                face: TextFace::default(),
                leading: None,
                letter_spacing: 1.5,
                ..Default::default()
            },
            OwnedTextRun {
                text: "link".into(),
                size: 16.,
                weight: 500,
                face: TextFace::default(),
                leading: None,
                letter_spacing: 0.,
                ..Default::default()
            },
        ];
        session
            .turn(|turn| turn.set_text_runs(text_id, Some(runs.clone().into_boxed_slice())))
            .unwrap();
        let multi_out = session.layout_output(text_id).unwrap();
        assert!(multi_out.rect.height > plain_out.rect.height);
        let calls = seen.borrow().clone();
        assert!(!calls.is_empty());
        assert_eq!(calls.last().unwrap().len(), 3);
        assert_eq!(calls.last().unwrap()[1].1, 24.);
        assert_eq!(calls.last().unwrap()[1].2, 700);
        assert_eq!(calls.last().unwrap()[1].3, 1.5);

        // Seeded refusal: invalid run size fails loudly and rolls back cleanly to prior runs.
        let bad_runs = vec![OwnedTextRun {
            text: "bad".into(),
            size: 0.,
            weight: 400,
            face: TextFace::default(),
            leading: None,
            letter_spacing: 0.,
            ..Default::default()
        }];
        let err = session.turn(|turn| {
            turn.set_text_runs(text_id, None)?;
            turn.set_text_runs(text_id, Some(bad_runs.into_boxed_slice()))
        });
        assert_eq!(
            err,
            Err(exact_core::CoreVerdict::Refused(
                exact_core::RefusalCause::Fault(CoreFault::MalformedStyle)
            ))
        );
        assert_eq!(session.layout_output(text_id).unwrap(), multi_out);

        // Clearing runs returns to exact single-run geometry.
        session
            .turn(|turn| turn.set_text_runs(text_id, None))
            .unwrap();
        assert_eq!(session.layout_output(text_id).unwrap(), plain_out);
    }

    #[test]
    fn fixed_text_skips_measurement_and_invalidates_on_change() {
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));
        let captured = seen.clone();
        let measure = Rc::new(move |r: &TextRequest<'_>| {
            captured.borrow_mut().push(r.text.to_string());
            let lines = r.text.split('\n').count().max(1) as f32;
            let max_chars = r.text.split('\n').map(str::len).max().unwrap_or(0) as f32;
            [max_chars * 10., 16. * lines, 14.]
        });
        let mut session = SessionInputs {
            measure: Some(measure),
            ..SessionInputs::from(1)
        }
        .session();
        session.set_layout_driver(Some(crate::driver_flex_without_inline()));

        let mut parent_id = SlotId::initial(0);
        let mut text_id = SlotId::initial(0);
        session
            .turn(|turn| {
                parent_id = turn.layout_node(
                    "parent",
                    None,
                    LayoutKind::Container,
                    Constraints::new(200 * 64, 100 * 64),
                    Default::default(),
                )?;
                turn.set_style_value(
                    parent_id,
                    StylePropId::DISPLAY,
                    Some(StyleOperand::Value(StyleValue::Display(
                        exact_core::style_ir::Display::Flex,
                    ))),
                )?;
                turn.set_style_value(
                    parent_id,
                    StylePropId::WIDTH,
                    Some(StyleOperand::Value(StyleValue::Points(200.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    parent_id,
                    StylePropId::HEIGHT,
                    Some(StyleOperand::Value(StyleValue::Points(100.0f32.to_bits()))),
                )?;
                text_id = turn.layout_node(
                    "text",
                    Some(parent_id),
                    LayoutKind::Text,
                    Constraints::default(),
                    Default::default(),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::WIDTH,
                    Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::HEIGHT,
                    Some(StyleOperand::Value(StyleValue::Points(20.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::SHRINK,
                    Some(StyleOperand::Value(StyleValue::Factor(0.0f32.to_bits()))),
                )?;
                turn.set_text(text_id, "100")?;
                Ok(())
            })
            .unwrap();
        let initial_out = session.layout_output(text_id).unwrap();
        assert_eq!(initial_out.rect.width, 80 * 64);
        assert_eq!(initial_out.rect.height, 20 * 64);
        let calls_after_mount = seen.borrow().len();

        // Single-line non-empty text update on fixed-size text skips measurement.
        session.turn(|turn| turn.set_text(text_id, "200")).unwrap();
        assert_eq!(
            seen.borrow().len(),
            calls_after_mount,
            "fixed-size single-line text update must not re-measure"
        );
        assert_eq!(session.layout_output(text_id).unwrap(), initial_out);

        // Changing style to auto width after a skipped leaf update invalidates and measures
        // the latest text ("200"), not the stale initial text ("100").
        session
            .turn(|turn| turn.set_style_value(text_id, StylePropId::WIDTH, None))
            .unwrap();
        assert!(seen.borrow().len() > calls_after_mount);
        assert_eq!(seen.borrow().last().map(String::as_str), Some("200"));

        // Restoring fixed width and updating to multiline invalidates and measures.
        session
            .turn(|turn| {
                turn.set_style_value(
                    text_id,
                    StylePropId::WIDTH,
                    Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
                )
            })
            .unwrap();
        let before_multiline = seen.borrow().len();
        session
            .turn(|turn| turn.set_text(text_id, "line1\nline2"))
            .unwrap();
        assert!(seen.borrow().len() > before_multiline);
        assert_eq!(
            seen.borrow().last().map(String::as_str),
            Some("line1\nline2")
        );

        // Updating back to single-line, then empty invalidates and measures.
        session.turn(|turn| turn.set_text(text_id, "300")).unwrap();
        let before_empty = seen.borrow().len();
        session.turn(|turn| turn.set_text(text_id, "")).unwrap();
        assert!(seen.borrow().len() > before_empty);
        assert_eq!(seen.borrow().last().map(String::as_str), Some(""));

        // Parent switching to baseline alignment invalidates a stale fixed-text child.
        session.turn(|turn| turn.set_text(text_id, "400")).unwrap();
        let before_fixed = seen.borrow().len();
        session.turn(|turn| turn.set_text(text_id, "500")).unwrap();
        assert_eq!(seen.borrow().len(), before_fixed);
        session
            .turn(|turn| {
                turn.set_style_value(
                    parent_id,
                    StylePropId::ALIGN,
                    Some(StyleOperand::Value(StyleValue::Align(
                        exact_core::style_ir::Align::Baseline,
                    ))),
                )
            })
            .unwrap();
        assert!(seen.borrow().len() > before_fixed);
        assert_eq!(seen.borrow().last().map(String::as_str), Some("500"));

        // Non-fixed cases must NOT skip measurement: percent width, shrinkable flex item,
        // and non-auto flex-basis.
        session
            .turn(|turn| {
                turn.set_style_value(parent_id, StylePropId::ALIGN, None)?;
                turn.set_style_value(
                    text_id,
                    StylePropId::WIDTH,
                    Some(StyleOperand::Value(StyleValue::Percent(5000))),
                )
            })
            .unwrap();
        let before_pct = seen.borrow().len();
        session.turn(|turn| turn.set_text(text_id, "600")).unwrap();
        assert!(seen.borrow().len() > before_pct);

        session
            .turn(|turn| {
                turn.set_style_value(
                    text_id,
                    StylePropId::WIDTH,
                    Some(StyleOperand::Value(StyleValue::Points(80.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::SHRINK,
                    Some(StyleOperand::Value(StyleValue::Factor(1.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::FLEX_GROW,
                    Some(StyleOperand::Value(StyleValue::Factor(1.0f32.to_bits()))),
                )
            })
            .unwrap();
        let before_shrink = seen.borrow().len();
        session.turn(|turn| turn.set_text(text_id, "700")).unwrap();
        assert!(seen.borrow().len() > before_shrink);

        session
            .turn(|turn| {
                turn.set_style_value(
                    text_id,
                    StylePropId::SHRINK,
                    Some(StyleOperand::Value(StyleValue::Factor(0.0f32.to_bits()))),
                )?;
                turn.set_style_value(
                    text_id,
                    StylePropId::FLEX_BASIS,
                    Some(StyleOperand::Value(StyleValue::Points(0.0f32.to_bits()))),
                )
            })
            .unwrap();
        let before_basis = seen.borrow().len();
        session.turn(|turn| turn.set_text(text_id, "800")).unwrap();
        assert!(seen.borrow().len() > before_basis);
    }

    #[test]
    fn native_button_caption_sizing_fits_label_when_policy_enabled_and_preserves_default_off() {
        use exact_core::style_ir::{Display, FlexDirection, StyleIr, StyleRule, StyleSite};

        let row = [
            (StylePropId::DISPLAY, StyleValue::Display(Display::Flex)),
            (
                StylePropId::FLEX_DIRECTION,
                StyleValue::FlexDirection(FlexDirection::Row),
            ),
        ]
        .map(|(property, value)| StyleRule {
            selector: Default::default(),
            specificity: 0,
            order: 0,
            property,
            operand: StyleOperand::Value(value),
        });
        let row_site = StyleSite::new(StyleIr::compile(&row).unwrap());
        let widths = |enabled, depth, point_width: Option<f32>| {
            let mut inputs = SessionInputs::from(1);
            inputs.native_button_sizing = enabled;
            if let Some(width) = point_width {
                inputs.measure = Some(Rc::new(move |_| [width, 20., 16.]));
            }
            let mut s = inputs.session();
            s.set_layout_driver(Some(crate::driver_all_without_inline()));
            let (button, caption, symbol) = s
                .turn(|t| {
                    let root = t.layout_node(
                        "",
                        None,
                        LayoutKind::Container,
                        Constraints::new(600 * 64, 200 * 64),
                        row_site.clone(),
                    )?;
                    let mut child = |parent, kind, text| {
                        t.layout_node(
                            text,
                            Some(parent),
                            kind,
                            Constraints::default(),
                            StyleSite::default(),
                        )
                    };
                    let button = child(root, LayoutKind::Button, "")?;
                    let mut holder = button;
                    for _ in 0..depth {
                        holder = child(holder, LayoutKind::Container, "")?;
                    }
                    let caption = child(holder, LayoutKind::Text, "Save Changes to Workspace")?;
                    let symbol = child(holder, LayoutKind::Image, "")?;
                    // An unmeasured sibling must not erase the consuming cell's size.
                    child(holder, LayoutKind::Image, "")?;
                    Ok((button, caption, symbol))
                })
                .unwrap();
            let before = s.layout_output(button).unwrap().rect.width;
            s.turn(|t| t.set_text(caption, "OK")).unwrap();
            let short = s.layout_output(button).unwrap().rect.width;
            s.turn(|t| t.set_intrinsic_size(symbol, Some((122., 46.))))
                .unwrap();
            let face = s.layout_output(button).unwrap().rect;
            if enabled {
                assert_eq!((face.width, face.height), (122 * 64, 46 * 64));
            } else {
                assert_eq!(face.width, short);
            }
            s.turn(|t| t.set_intrinsic_size(symbol, None)).unwrap();
            assert_eq!(s.layout_output(button).unwrap().rect.width, short);
            (before, short)
        };
        assert_eq!(widths(false, 0, None), (64 * 64, 64 * 64));
        let (long, short) = widths(true, 0, None);
        assert!(long > 160 * 64 && short < long, "{long} -> {short}");
        assert_eq!(widths(true, 63, None), (long, short));

        // A 41.4 pt title draws at 41⅔ pt on a 3× screen. Both button edges
        // can round independently, so keep enough room even when centered.
        assert_eq!(widths(true, 0, Some(41.4)).0, 66 * 64);
        assert_eq!(widths(true, 0, Some(42.)).0, 66 * 64);

        // A symbol alone has the same shrink limit as a titled face.
        for (available, expected) in [(200, 122), (88, 88), (40, 64)] {
            let mut inputs = SessionInputs::from(1);
            inputs.native_button_sizing = true;
            let mut s = inputs.session();
            s.set_layout_driver(Some(crate::driver_all_without_inline()));
            let button = s
                .turn(|t| {
                    let root = t.layout_node(
                        "",
                        None,
                        LayoutKind::Container,
                        Constraints::new(available * 64, 200 * 64),
                        row_site.clone(),
                    )?;
                    let button = t.layout_node(
                        "",
                        Some(root),
                        LayoutKind::Button,
                        Constraints::default(),
                        StyleSite::default(),
                    )?;
                    let symbol = t.layout_node(
                        "",
                        Some(button),
                        LayoutKind::Image,
                        Constraints::default(),
                        StyleSite::default(),
                    )?;
                    t.set_intrinsic_size(symbol, Some((122., 46.)))?;
                    Ok(button)
                })
                .unwrap();
            assert_eq!(
                s.layout_output(button).unwrap().rect.width,
                expected * 64,
                "row {available}"
            );
        }
    }

    #[test]
    fn webview_leaf_accepts_intrinsic_size_and_updates_auto_height() {
        let mut session = SessionInputs::from(1).session();
        session.set_layout_driver(Some(crate::driver_block_without_inline()));
        let mut wv = SlotId::initial(0);
        session
            .turn(|turn| {
                wv = turn.layout_node(
                    "",
                    None,
                    LayoutKind::WebView,
                    Constraints::new(600 * 64, 800 * 64),
                    Default::default(),
                )?;
                Ok(())
            })
            .unwrap();
        let initial = session.layout_output(wv).unwrap();
        assert_eq!(initial.rect.width, 300 * 64);
        assert_eq!(initial.rect.height, 150 * 64);

        session
            .turn(|turn| turn.set_intrinsic_size(wv, Some((600.0, 420.0))))
            .unwrap();
        let resized = session.layout_output(wv).unwrap();
        assert_eq!(resized.rect.width, 600 * 64);
        assert_eq!(resized.rect.height, 420 * 64);
    }
}
