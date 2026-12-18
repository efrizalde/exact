//! Opt-in Tier-2 inline text layout and glyph-line wire encoding for `CoreLayoutDriver`
//! (`LLP 1186.003` D4). Default Tier-1 drivers leave `CoreLayoutDriver::inline` as `None`
//! so Tier-1 plans link zero inline shaping or wire-encoding overhead (`P9`).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::ops::Range;

/// Session-local shared shaper forwarding `exact_layout::Shaper` to one `Rc<RefCell<_>>`.
struct SharedShaper(Rc<RefCell<dyn Shaper>>);

impl Shaper for SharedShaper {
    fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
        self.0.borrow_mut().shape(req)
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        self.0.borrow_mut().metrics(font)
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        self.0.borrow_mut().fallback(text, style, lang)
    }
    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        self.0.borrow_mut().word_boundaries(text, lang)
    }
    fn capabilities(&self) -> ShaperCapabilities {
        self.0.borrow().capabilities()
    }
}

/// Session-local slot populated once by [`attach_shaper`] before the first layout turn.
pub(crate) type LateShaperSlot = Rc<RefCell<Option<Rc<RefCell<dyn Shaper>>>>>;

/// Late-bound `Shaper` wrapper held by emit-selected `driver_*_tier2` factories.
struct LateShaper(LateShaperSlot);

impl LateShaper {
    fn with_shaper<R>(&self, f: impl FnOnce(&mut dyn Shaper) -> R) -> R {
        let shaper = self
            .0
            .borrow()
            .as_ref()
            .cloned()
            .expect("Tier-2 layout driver invoked before attach_shaper");
        let mut guard = shaper.borrow_mut();
        f(&mut *guard)
    }
}

impl Shaper for LateShaper {
    fn shape(&mut self, req: &ShapeRequest<'_>) -> ShapedRun {
        self.with_shaper(|s| s.shape(req))
    }
    fn metrics(&mut self, font: FontId) -> FontMetrics {
        self.with_shaper(|s| s.metrics(font))
    }
    fn fallback(
        &mut self,
        text: &str,
        style: &FontStyle,
        lang: Lang,
    ) -> Vec<(Range<usize>, FontId)> {
        self.with_shaper(|s| s.fallback(text, style, lang))
    }
    fn word_boundaries(&mut self, text: &str, lang: Lang) -> Option<Segmentation> {
        self.with_shaper(|s| s.word_boundaries(text, lang))
    }
    fn capabilities(&self) -> ShaperCapabilities {
        let shaper = self
            .0
            .borrow()
            .as_ref()
            .cloned()
            .expect("Tier-2 layout driver invoked before attach_shaper");
        let guard = shaper.borrow();
        guard.capabilities()
    }
}

/// Function pointer installed only by `driver_all_with_inline` so Tier-1
/// builds (`hello`) link zero bytes of `exact-text` (`P9`).
type TightWidthFn =
    fn(&mut dyn Shaper, &str, &TextStyle, Direction, LayoutUnit, LayoutUnit) -> Option<i32>;

/// Per-session settled inline line IDs, host shaper, multi-run synthetic
/// inline children, and environment revision tracked transactionally for Tier-2 text.
pub(crate) struct InlineState {
    native_hyphens: Option<u16>,
    pub(crate) shaper: Rc<RefCell<dyn Shaper>>,
    pub(crate) tight_width: TightWidthFn,
    pub(crate) env_revision: u64,
    pub(crate) lines: BTreeMap<SlotId, LinesId>,
    pub(crate) lines_before: Option<BTreeMap<SlotId, LinesId>>,
    pub(crate) run_children: BTreeMap<SlotId, Vec<NodeKey>>,
    pub(crate) run_children_before: Option<BTreeMap<SlotId, Vec<NodeKey>>>,
}

impl InlineState {
    fn new(shaper: Rc<RefCell<dyn Shaper>>) -> Self {
        Self {
            shaper,
            native_hyphens: None,
            tight_width: tight_width_with_exact_text,
            env_revision: 0,
            lines: BTreeMap::new(),
            lines_before: None,
            run_children: BTreeMap::new(),
            run_children_before: None,
        }
    }
}

fn tight_width_with_exact_text(
    shaper: &mut dyn Shaper,
    text: &str,
    style: &TextStyle,
    direction: Direction,
    max_w: LayoutUnit,
    prec: LayoutUnit,
) -> Option<i32> {
    let items = exact_text::items::Items::plain(text);
    let styles = [style.clone()];
    let settings = exact_text::lines::Settings {
        width: max_w,
        direction,
        ..Default::default()
    };
    let prepared = exact_text::lines::Prepared::new(&items, &styles, settings, shaper).ok()?;
    let tight = prepared
        .core
        .tight_width_exact(max_w, prec, Some(shaper))
        .ok()?;
    Some(tight.raw())
}

fn default_balance_policy() -> exact_text::lines::BalancePolicy {
    exact_text::lines::BalancePolicy {
        max_lines: 6,
        select: exact_text_balance::search,
    }
}

fn tier2_block_frame(kind: &QuestionKind, slot: &LateShaperSlot) -> Box<dyn SolverFrame> {
    Box::new(
        exact_layout_block::BlockFrame::new(kind)
            .with_paragraph_clamping()
            .with_block_alignment()
            .with_font_services(Box::new(LateShaper(slot.clone())))
            .with_inline_policies(None, Some(default_balance_policy())),
    )
}

pub(super) fn finish_tier2<const BUTTONS: bool>(mut reg: SolverRegistry) -> Box<dyn LayoutDriver> {
    let slot = LateShaperSlot::default();
    let shaper = slot.clone();
    let buttons = if BUTTONS {
        let buttons = ButtonMap::default();
        let button_boxes = buttons.clone();
        let flex = reg.flex;
        let grid = reg.grid;
        reg = reg.with_configured_factory(move |q| {
            if let Some(&(fits, inner)) = button_boxes.borrow().get(&q.node) {
                let node = q.node;
                let slot = shaper.clone();
                let frame =
                    exact_layout_block::ButtonFrame::new(&q.kind, fits, move |k| match inner {
                        Solver::Flex => flex(node, k),
                        Solver::Grid => grid(node, k),
                        _ => Ok(tier2_block_frame(k, &slot)),
                    });
                return Some(Ok(Box::new(frame.with_clamped_labels())));
            }
            (q.solver == Solver::Block).then(|| Ok(tier2_block_frame(&q.kind, &shaper)))
        });
        Some(buttons)
    } else {
        reg = reg.with_configured_factory(move |q| {
            (q.solver == Solver::Block).then(|| Ok(tier2_block_frame(&q.kind, &shaper)))
        });
        None
    };
    let mut driver = CoreLayoutDriver::new(reg, buttons);
    driver.late_shaper = Some(slot);
    Box::new(driver)
}

/// Block-only driver with the solvers' inline phase (links `exact-text` and
/// `exact-text-tables`). No plan selects it: it is the reading of what that phase weighs.
pub fn driver_block_with_inline() -> Box<dyn LayoutDriver> {
    let mut reg = SolverRegistry::new(exact_layout_block::block_factory);
    reg.register_measured_leaves();
    Box::new(CoreLayoutDriver::new(reg, None))
}

/// Attach a session-local host `Shaper` to a Tier-2 `CoreLayoutDriver` constructed by
/// `driver_*_tier2` (`LLP 1236.000` D1, `P9`, `P12`).
pub fn attach_shaper(
    driver: Box<dyn LayoutDriver>,
    shaper: Rc<RefCell<dyn Shaper>>,
) -> Result<Box<dyn LayoutDriver>, String> {
    attach_shaper_with_label_breaks(driver, shaper, None)
}

/// Keep paragraphs requesting the host's hyphenation keyword on its measured
/// label path. Other paragraphs continue to use the attached inline shaper.
pub fn attach_shaper_with_label_breaks(
    driver: Box<dyn LayoutDriver>,
    shaper: Rc<RefCell<dyn Shaper>>,
    native_hyphens: Option<u16>,
) -> Result<Box<dyn LayoutDriver>, String> {
    let mut driver = (driver as Box<dyn core::any::Any>)
        .downcast::<CoreLayoutDriver>()
        .map_err(|_| String::from("attach_shaper requires CoreLayoutDriver"))?;
    let Some(slot) = driver.late_shaper.as_ref() else {
        return Err(String::from(
            "attach_shaper requires a Tier-2 driver constructor (driver_*_tier2)",
        ));
    };
    *slot.borrow_mut() = Some(shaper.clone());
    driver
        .job
        .set_shaper(Some(Box::new(SharedShaper(shaper.clone()))));
    let mut inline = InlineState::new(shaper);
    inline.native_hyphens = native_hyphens;
    driver.inline = Some(Box::new(inline));
    Ok(driver)
}

/// Full Tier-2 solver set (block + inline + flex + grid + `ButtonFrame` + measured leaves
/// for controls/images) wired to a session-local host `Shaper` (`LLP 1186.003` D4, `P12`).
pub fn driver_all_with_inline(shaper: Rc<RefCell<dyn Shaper>>) -> Box<dyn LayoutDriver> {
    attach_shaper(driver_all_tier2(), shaper).expect("driver_all_tier2 accepts attach_shaper")
}

/// Map a core `TextFace` (`family`, `slant`) onto a portable `FontId`:
/// default sans upright stays `FontId(0)` so existing callers pay zero overhead,
/// built-in serif/monospace/rounded/italic map onto `FontId::generic(...)`, and
/// custom plan font stacks (`family >= 8`) map onto `FontId::custom_stack(...)`.
fn face_font_id(face: exact_core::style_ir::TextFace, size: f32) -> FontId {
    let italic = face.slant != 0;
    if face.family >= 8 {
        return FontId::custom_stack(face.family, italic).at_size(size);
    }
    let family = match face.family {
        3 | 4 => 1u8, // ui-serif / serif
        5 | 6 => 2u8, // ui-monospace / monospace
        7 => 3u8,     // ui-rounded
        _ => 0u8,     // system-ui / sans-serif
    };
    if family == 0 && !italic {
        FontId(0).at_size(size)
    } else {
        FontId::generic(family, italic).at_size(size)
    }
}

/// Convert a core `ComputedStyle` into a Tier-2 `exact_layout::TextStyle`.
pub(crate) fn text_style(kind: LayoutKind, style: &ComputedStyle) -> TextStyle {
    let size = font_size(kind, style).points();
    let weight = match (style.text.weight, style.text.start.weight) {
        (0, 0) => 400,
        (0, start) => start,
        (own, _) => own,
    };
    let text_align = match style.text.alignment {
        1 => TextAlign::Left,
        2 => TextAlign::Center,
        3 => TextAlign::Right,
        4 => TextAlign::Justify,
        6 => TextAlign::End,
        _ => TextAlign::Start,
    };
    let typo = style.typography();
    let white_space = match typo.whitespace {
        2 => WhiteSpace::Nowrap,
        4 => WhiteSpace::Pre,
        1 => WhiteSpace::PreWrap,
        3 => WhiteSpace::PreLine,
        _ => WhiteSpace::Normal,
    };
    let overflow_wrap = match typo.overflow_wrap {
        1 => OverflowWrap::BreakWord,
        2 => OverflowWrap::Anywhere,
        _ => OverflowWrap::Normal,
    };
    let spacing_px = f32::from_bits(typo.spacing);
    let letter_spacing = if spacing_px.is_finite() && spacing_px != 0.0 {
        LayoutUnit::saturating_from_f64(f64::from(spacing_px), Rounding::NearestAway)
            .unwrap_or(LayoutUnit::ZERO)
    } else {
        LayoutUnit::ZERO
    };
    let line_height = style
        .text
        .start
        .line_height(size)
        .filter(|h| h.is_finite() && *h > 0.0)
        .and_then(|h| LayoutUnit::saturating_from_f64(f64::from(h), Rounding::NearestAway).ok());
    let text_wrap = if typo.text_wrap_style == 1 {
        TextWrap::Balance
    } else if white_space == WhiteSpace::Nowrap {
        TextWrap::Nowrap
    } else {
        TextWrap::Wrap
    };
    TextStyle {
        font: FontStyle {
            font: face_font_id(style.text.face, size),
            size,
            weight,
            features: FeatureSetId(0),
        },
        white_space,
        text_wrap,
        overflow_wrap,
        text_align,
        letter_spacing,
        line_height,
        ..TextStyle::default()
    }
}

/// Build a `TextStyle` for one styled span inside a multi-run Tier-2 paragraph.
fn run_text_style(base: &TextStyle, run: &OwnedTextRun) -> TextStyle {
    let size = run.size;
    let weight = if run.weight != 0 {
        run.weight
    } else {
        base.font.weight
    };
    let font = if run.face.family != 0 || run.face.slant != 0 {
        face_font_id(run.face, size)
    } else {
        base.font.font.at_size(size)
    };
    let letter_spacing = if run.letter_spacing.is_finite() && run.letter_spacing != 0.0 {
        LayoutUnit::saturating_from_f64(f64::from(run.letter_spacing), Rounding::NearestAway)
            .unwrap_or(base.letter_spacing)
    } else {
        base.letter_spacing
    };
    let line_height = run
        .leading
        .filter(|h| h.is_finite() && *h > 0.0)
        .and_then(|h| LayoutUnit::saturating_from_f64(f64::from(h), Rounding::NearestAway).ok())
        .or(base.line_height);
    TextStyle {
        font: FontStyle {
            font,
            size,
            weight,
            features: base.font.features,
        },
        letter_spacing,
        line_height,
        ..base.clone()
    }
}

/// Per-span rich presentation override carried into `EXGL` v3 run headers.
#[derive(Clone, Debug)]
pub(crate) struct RunPresentation {
    pub range: Range<usize>,
    pub size: f32,
    pub color_rgba: u32,
    pub decorations: u8,
}

/// Shaped block ellipsis metrics appended to a line-clamped Tier-2 final line
/// when source text continues past the clamped line count.
pub(crate) struct ClampedEllipsis {
    face: u32,
    gid: u16,
    advance: f32,
    x_offset: f32,
    y_offset: f32,
    max_width_px: f32,
}

/// Encode settled `LineRecord`s into a UTF-8 Base64 `EXGL` v3 glyph-line payload
/// via the single-source `exact_scene::exgl` codec generated from `scene/tables/exgl.json`
/// (`P11`, `P15`, `LLP 1236.000` D2).
pub(crate) fn encode_glyph_lines(
    records: &[LineRecord],
    font_size_px: f32,
    default_decorations: u8,
    source_text: &str,
    rtl: bool,
    runs: &[RunPresentation],
    ellipsis: Option<&ClampedEllipsis>,
) -> String {
    use exact_scene::exgl::{ExglDocument, ExglGlyph, ExglLine, ExglRun};
    let default_size_bits = font_size_px.to_bits();
    let style_for = |source_start: usize| -> (u32, u32, u8) {
        for r in runs {
            if source_start >= r.range.start && source_start < r.range.end {
                let deco = if r.decorations != 0 {
                    r.decorations
                } else {
                    default_decorations
                };
                return (r.size.to_bits(), r.color_rgba, deco);
            }
        }
        (default_size_bits, 0, default_decorations)
    };
    let last_line_index = records.len().saturating_sub(1);
    let mut lines = Vec::with_capacity(records.len());
    for (line_idx, line) in records.iter().enumerate() {
        let mut exgl_runs = Vec::new();
        let mut i = 0;
        while i < line.glyphs.len() {
            let face = line.glyphs[i].face;
            let (sz_bits, color_rgba, decorations) = style_for(line.glyphs[i].source.start);
            let mut end = i + 1;
            while end < line.glyphs.len()
                && line.glyphs[end].face == face
                && style_for(line.glyphs[end].source.start) == (sz_bits, color_rgba, decorations)
            {
                end += 1;
            }
            let mut glyphs = Vec::with_capacity(end - i);
            for g in &line.glyphs[i..end] {
                let gid = u16::try_from(g.glyph.id).unwrap_or(0);
                let src_start = u32::try_from(g.source.start).unwrap_or(0);
                let src_end = u32::try_from(g.source.end).unwrap_or(src_start);
                glyphs.push(ExglGlyph {
                    gid,
                    x: g.position.x.raw() as f32 / 64.0 + g.glyph.x_offset,
                    y: g.position.y.raw() as f32 / 64.0 - g.glyph.y_offset,
                    advance: g.glyph.advance,
                    source_start: src_start,
                    source_end: src_end,
                });
            }
            exgl_runs.push(ExglRun {
                face_index: face,
                size_bits: sz_bits,
                color_rgba,
                decorations,
                glyphs,
            });
            i = end;
        }
        let origin_x = line.origin.x.raw() as f32 / 64.0;
        let origin_y = line.origin.y.raw() as f32 / 64.0;
        let baseline = line.baseline.raw() as f32 / 64.0;
        let mut used = line.used.raw() as f32 / 64.0;
        if line_idx == last_line_index {
            if let Some(el) = ellipsis {
                let mut trimmed = used;
                if el.max_width_px > 0.0 && trimmed + el.advance > el.max_width_px {
                    'trim: while let Some(last_run) = exgl_runs.last_mut() {
                        while let Some(popped) = last_run.glyphs.pop() {
                            trimmed = (trimmed - popped.advance).max(0.0);
                            if trimmed + el.advance <= el.max_width_px {
                                break 'trim;
                            }
                        }
                        exgl_runs.pop();
                    }
                }
                let el_x = exgl_runs
                    .last()
                    .and_then(|r| r.glyphs.last())
                    .map_or(origin_x, |g| g.x + g.advance);
                let el_y = origin_y + baseline - el.y_offset;
                let el_src = line.source.end.min(source_text.len()) as u32;
                let el_glyph = ExglGlyph {
                    gid: el.gid,
                    x: el_x + el.x_offset,
                    y: el_y,
                    advance: el.advance,
                    source_start: el_src,
                    source_end: el_src,
                };
                if let Some(last_run) = exgl_runs.last_mut().filter(|r| r.face_index == el.face) {
                    last_run.glyphs.push(el_glyph);
                } else {
                    exgl_runs.push(ExglRun {
                        face_index: el.face,
                        size_bits: default_size_bits,
                        color_rgba: 0,
                        decorations: default_decorations,
                        glyphs: vec![el_glyph],
                    });
                }
                used = trimmed + el.advance;
            }
        }
        lines.push(ExglLine {
            origin_x,
            origin_y,
            baseline,
            used,
            height: line.height.raw() as f32 / 64.0,
            runs: exgl_runs,
        });
    }
    let doc = ExglDocument {
        version: exact_scene::exgl::MAX_VERSION,
        rtl,
        source_text: String::from(source_text),
        lines,
    };
    exact_scene::exgl::encode_base64(&exact_scene::exgl::encode_v3(&doc))
}

impl CoreLayoutDriver {
    pub(crate) fn is_tier2_text(&self, kind: LayoutKind, style: &ComputedStyle) -> bool {
        use exact_core::style_ir::{StylePropId, StyleValue};
        let Some(inline) = &self.inline else {
            return false;
        };
        matches!(kind, LayoutKind::Text | LayoutKind::AbsentText)
            && !(cfg!(any(exact_tier2_text, test))
                && inline.native_hyphens.is_some_and(|value| {
                    style.extension(StylePropId::HYPHENS) == Some(StyleValue::Keyword(value))
                }))
    }

    // A style change can move a live paragraph between the two solvers.
    // Remove the old inputs before installing the new ones in the same turn.
    pub(crate) fn switch_paragraph(
        &mut self,
        id: SlotId,
        key: NodeKey,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) -> Result<(), CoreFault> {
        if self.is_tier2_text(kind, style) {
            self.job.txn_set_leaf(key, None);
            let meta = self.nodes.find_mut(&slot_key(id)).unwrap();
            meta.first_line = None;
            meta.leaf_stale = false;
            self.sync_slot_inline_text(id)?;
        } else {
            self.clear_inline_on_kind(id, key, kind, style);
            self.refresh_leaf(id, key);
        }
        Ok(())
    }

    pub(crate) fn uses_measured_leaf(&self, kind: LayoutKind, style: &ComputedStyle) -> bool {
        !self.is_tier2_text(kind, style) && Self::is_measured_leaf(kind)
    }

    pub(crate) fn sync_inline_text(
        &mut self,
        key: NodeKey,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &DriverText,
    ) {
        if !self.is_tier2_text(kind, style) {
            return;
        }
        if kind == LayoutKind::Text {
            self.job.txn_set_text_style(key, text_style(kind, style));
            self.job
                .txn_set_paragraph_limit(key, core::num::NonZeroU32::new(style.typography().clamp));
            let transform = style.text_transform();
            let text_str = if transform != 0 {
                exact_core::style_ir::apply_text_transform(&**text, transform).into_owned()
            } else {
                String::from(&**text)
            };
            self.job.txn_set_text(key, text_str);
        } else {
            self.job.txn_set_paragraph_limit(key, None);
            self.job.txn_set_text(key, String::new());
        }
    }

    pub(crate) fn sync_slot_inline_text(&mut self, id: SlotId) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&slot_key(id)) else {
            return Ok(());
        };
        if meta.is_caption || !self.is_tier2_text(meta.kind, &meta.style) {
            return Ok(());
        }
        let key = meta.key.ok_or(CoreFault::StaleSlot)?;
        let (kind, style, text) = (meta.kind, meta.style.clone(), meta.text.clone());
        let has_children = self
            .inline
            .as_ref()
            .is_some_and(|i| i.run_children.contains_key(&id));
        if self.text_runs.contains_key(&id) || has_children {
            self.sync_inline_text_runs(id, key, kind, &style, &text);
        } else {
            self.sync_inline_text(key, kind, &style, &text);
        }
        Ok(())
    }

    pub(crate) fn sync_inline_style(
        &mut self,
        id: SlotId,
        key: NodeKey,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) {
        if self.is_tier2_text(kind, style) {
            let base_ts = text_style(kind, style);
            self.job.txn_set_text_style(key, base_ts.clone());
            self.job
                .txn_set_paragraph_limit(key, core::num::NonZeroU32::new(style.typography().clamp));
            if let (Some(runs), Some(children)) = (
                self.text_runs.get(&id).cloned(),
                self.inline
                    .as_ref()
                    .and_then(|i| i.run_children.get(&id))
                    .cloned(),
            ) {
                for (child, run) in children.into_iter().zip(runs.iter()) {
                    self.job
                        .txn_set_text_style(child, run_text_style(&base_ts, run));
                }
            }
        }
    }

    /// Synchronizes synthetic `Display::Inline` child nodes for multi-run Tier-2
    /// styled spans (`set_text_runs`), reusing `layout/block`'s full CSS inline
    /// formatting context with transactional rollback (`P11`).
    pub(crate) fn sync_inline_text_runs(
        &mut self,
        id: SlotId,
        key: NodeKey,
        kind: LayoutKind,
        style: &ComputedStyle,
        fallback_text: &DriverText,
    ) {
        if !self.is_tier2_text(kind, style) {
            return;
        }
        let old_children = if let Some(inline) = self.inline.as_mut() {
            if self.txn_active && inline.run_children_before.is_none() {
                inline.run_children_before = Some(inline.run_children.clone());
            }
            inline.run_children.remove(&id).unwrap_or_default()
        } else {
            return;
        };
        for child in old_children {
            self.job.txn_remove_begin(child);
            while !self.job.txn_remove_step() {}
        }
        let base_ts = text_style(kind, style);
        self.job.txn_set_text_style(key, base_ts.clone());
        self.job
            .txn_set_paragraph_limit(key, core::num::NonZeroU32::new(style.typography().clamp));
        let runs = self.text_runs.get(&id).cloned();
        if let Some(runs) = runs.filter(|r| !r.is_empty()) {
            self.job.txn_set_text(key, String::new());
            let inline_box_style = BoxStyle {
                display: Display::Inline,
                ..BoxStyle::default()
            };
            let para_transform = style.text_transform();
            let mut created = Vec::with_capacity(runs.len());
            for run in runs.iter() {
                let child = self.job.txn_insert(Some(key), inline_box_style.clone());
                self.job
                    .txn_set_text_style(child, run_text_style(&base_ts, run));
                let run_text = if para_transform != 0 {
                    exact_core::style_ir::apply_text_transform(&*run.text, para_transform)
                        .into_owned()
                } else {
                    String::from(&*run.text)
                };
                self.job.txn_set_text(child, run_text);
                created.push(child);
            }
            if let Some(inline) = self.inline.as_mut() {
                inline.run_children.insert(id, created);
            }
            return;
        }
        if kind == LayoutKind::Text {
            let transform = style.text_transform();
            let text_str = if transform != 0 {
                exact_core::style_ir::apply_text_transform(&**fallback_text, transform).into_owned()
            } else {
                String::from(&**fallback_text)
            };
            self.job.txn_set_text(key, text_str);
        } else {
            self.job.txn_set_text(key, String::new());
        }
    }

    pub(crate) fn record_inline_lines(&mut self, slot: SlotId, lines: Option<LinesId>) {
        let Some(inline) = self.inline.as_mut() else {
            return;
        };
        let changed = inline.lines.get(&slot).copied() != lines;
        if !changed {
            return;
        }
        if self.txn_active && inline.lines_before.is_none() {
            inline.lines_before = Some(inline.lines.clone());
        }
        match lines {
            Some(id) => {
                inline.lines.insert(slot, id);
            }
            None => {
                inline.lines.remove(&slot);
            }
        }
    }

    pub(crate) fn clear_inline_lines(&mut self, slot: SlotId) {
        self.record_inline_lines(slot, None);
    }

    pub(crate) fn clear_inline_run_children(&mut self, slot: SlotId) {
        let old_children = if let Some(inline) = self.inline.as_mut() {
            if inline.run_children.contains_key(&slot) {
                if self.txn_active && inline.run_children_before.is_none() {
                    inline.run_children_before = Some(inline.run_children.clone());
                }
                inline.run_children.remove(&slot).unwrap_or_default()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        for child in old_children {
            self.job.txn_remove_begin(child);
            while !self.job.txn_remove_step() {}
        }
    }

    pub(crate) fn clear_inline_on_kind(
        &mut self,
        id: SlotId,
        key: NodeKey,
        kind: LayoutKind,
        style: &ComputedStyle,
    ) {
        if !matches!(kind, LayoutKind::Text | LayoutKind::AbsentText) {
            self.clear_text_runs(id);
        }
        if !self.is_tier2_text(kind, style) {
            self.clear_inline_lines(id);
            self.clear_inline_run_children(id);
            if self.inline.is_some() {
                self.job.txn_set_paragraph_limit(key, None);
                self.job.txn_set_text(key, String::new());
            }
        }
    }

    pub(crate) fn commit_inline(&mut self) {
        if let Some(inline) = self.inline.as_mut() {
            inline.lines_before = None;
            inline.run_children_before = None;
        }
    }

    pub(crate) fn rollback_inline(&mut self) {
        if let Some(inline) = self.inline.as_mut() {
            if let Some(before) = inline.lines_before.take() {
                inline.lines = before;
            }
            if let Some(before) = inline.run_children_before.take() {
                inline.run_children = before;
            }
        }
    }

    pub(crate) fn inline_env_revision(&self) -> EnvRevision {
        self.inline
            .as_ref()
            .map_or(EnvRevision(0), |s| EnvRevision(s.env_revision))
    }

    pub(crate) fn set_inline_env_revision(&mut self, rev: u64) {
        if let Some(inline) = self.inline.as_mut() {
            inline.env_revision = rev;
        }
    }

    /// Computes the exact minimal width (in 1/64 px) preserving the wrapped line
    /// count of a Tier-2 text slot at `max_width` (`LLP 1186.004` D4).
    pub(crate) fn compute_tight_text_width(
        &mut self,
        id: SlotId,
        max_width: i32,
        precision: i32,
    ) -> Option<i32> {
        let inline = self.inline.as_ref()?;
        let meta = self.nodes.find(&slot_key(id))?;
        if meta.kind != LayoutKind::Text
            || meta.text.is_empty()
            || !self.is_tier2_text(meta.kind, &meta.style)
        {
            return None;
        }
        let max_w = LayoutUnit::from_raw(max_width.max(0));
        let prec = LayoutUnit::from_raw(precision.max(1));
        let direction = if meta.style.direction == exact_core::style_ir::Direction::Rtl {
            Direction::Rtl
        } else {
            Direction::Ltr
        };
        let style = text_style(meta.kind, &meta.style);
        let mut shaper = inline.shaper.borrow_mut();
        (inline.tight_width)(&mut *shaper, &meta.text, &style, direction, max_w, prec)
    }

    pub(crate) fn encode_slot_glyph_lines(
        &self,
        id: SlotId,
        extra_decorations: u8,
    ) -> Option<String> {
        let inline = self.inline.as_ref()?;
        let lines_id = *inline.lines.get(&id)?;
        let meta = self.nodes.find(&slot_key(id))?;
        if !self.is_tier2_text(meta.kind, &meta.style) {
            return None;
        }
        let has_runs = self.text_runs.get(&id).is_some_and(|r| !r.is_empty());
        if meta.kind != LayoutKind::Text && !(meta.kind == LayoutKind::AbsentText && has_runs) {
            return None;
        }
        let size = font_size(meta.kind, &meta.style).points();
        let default_decorations = meta.style.text_decoration_line() | extra_decorations;
        let rtl = meta.style.direction == exact_core::style_ir::Direction::Rtl;
        let mut owned_source = String::new();
        let mut run_styles: Vec<RunPresentation> = Vec::new();
        let para_transform = meta.style.text_transform();
        let source_text: &str = if let Some(runs) =
            self.text_runs.get(&id).filter(|r| !r.is_empty())
        {
            for run in runs.iter() {
                let start = owned_source.len();
                if para_transform != 0 {
                    owned_source.push_str(&exact_core::style_ir::apply_text_transform(
                        &run.text,
                        para_transform,
                    ));
                } else {
                    owned_source.push_str(&run.text);
                }
                run_styles.push(RunPresentation {
                    range: start..owned_source.len(),
                    size: run.size,
                    color_rgba: run.color_rgba,
                    decorations: run.decorations,
                });
            }
            &owned_source
        } else if para_transform != 0 {
            owned_source =
                exact_core::style_ir::apply_text_transform(&meta.text, para_transform).into_owned();
            &owned_source
        } else {
            &meta.text
        };
        let typo = meta.style.typography();
        let clamp_limit = typo.clamp as usize;
        let single_line_ellipsis = clamp_limit == 0
            && typo.whitespace == 2
            && meta.style.overflow[0] == 1
            && typo.overflow == 1;
        let box_width_px = meta.size.width.raw() as f32 / 64.0;
        let ts =
            (clamp_limit > 0 || single_line_ellipsis).then(|| text_style(meta.kind, &meta.style));
        let env_rev = inline.env_revision;
        let shaper_rc = &inline.shaper;
        Some(self.job.with_lines(lines_id, |records| {
            let clamped_truncated = clamp_limit > 0
                && records.len() == clamp_limit
                && records
                    .last()
                    .is_some_and(|line| line.source.end < source_text.len());
            let single_line_overflow = single_line_ellipsis
                && box_width_px > 0.0
                && records.len() == 1
                && (records[0].used.raw() as f32 / 64.0) > box_width_px;
            let ellipsis = (clamped_truncated || single_line_overflow).then(|| {
                let ts = ts.as_ref().unwrap();
                let mut shaper = shaper_rc.borrow_mut();
                let input = exact_text::shaping::block_ellipsis(ts, env_rev);
                let run = shaper.shape(&input.request());
                run.glyphs.first().map(|g| ClampedEllipsis {
                    face: run.font.0,
                    gid: u16::try_from(g.id).unwrap_or(0),
                    advance: g.advance,
                    x_offset: g.x_offset,
                    y_offset: g.y_offset,
                    max_width_px: box_width_px,
                })
            });
            let ellipsis = ellipsis.flatten();
            encode_glyph_lines(
                records,
                size,
                default_decorations,
                source_text,
                rtl,
                &run_styles,
                ellipsis.as_ref(),
            )
        }))
    }
}

#[cfg(test)]
#[path = "inline_tests.rs"]
mod tests;
