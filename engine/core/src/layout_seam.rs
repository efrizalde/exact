//! Style cascade, DOM links and delegated layout seam in slot pages.
//! `exact-core` owns no layout solver: geometry is delegated through [`LayoutDriver`].
pub mod driver;
pub mod env;
pub use env::{LayoutEnv, LayoutRegions, SegmentRect, ViewportFold};
pub(crate) mod insets;
pub use insets::{
    enable as enable_insets, enable_with_env as enable_layout_env, FontCalculation, FontResolver,
};
#[cfg(exact_button_metrics)]
mod button;
pub mod eligibility;
#[cfg(exact_button_metrics)]
pub use button::{ButtonMetrics, ButtonRequest};
mod kind;
pub use kind::{form_control_size, native_button_size, LayoutKind};
mod points;
use points::{points, GridLines};
pub use points::{Collapsed, MeasurePoints, OwnedTextRun, PointFrame, TextRequest, TextRunSpan};
mod runs;
mod session;
pub use driver::{
    DriverStats, LayoutDelta, LayoutDriver, LayoutDriverFactory, LayoutFlush, LayoutInterior,
    LayoutRefusalKey, LayoutRetirement, OwnerBlock, ScrollBounds,
};
pub use session::SessionInputs;
#[cfg(exact_tier2_text)]
pub use session::ShaperAttachHook;
pub use session::TextSource;
pub(crate) use session::{InlineChanges, LayoutLinks};

use crate::{
    journal::TxnJournal,
    scene_delta::Text,
    shared::{Handle, Pool},
    slot::PagedColumn,
    style_ir::*,
    CoreFault, SlotId,
};
use alloc::{boxed::Box, vec::Vec};
use core::cell::Ref;

/// Maximum layout depth accepted by admission.
pub const MAX_LAYOUT_DEPTH: u16 = 128;
/// The grid solver's limit on the tracks of one axis (LLP 1186): a bare grid takes a
/// row for each in-flow child.
pub const GRID_TRACK_LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Constraints {
    pub width: i32,
    pub height: i32,
}
impl Constraints {
    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }
    /// Convert a positive host viewport to the solver's nearest 1/64 point.
    pub fn from_points(width: f32, height: f32) -> Option<Self> {
        fn length(points: f32) -> Option<i32> {
            let rounded = f64::from(points) * 64. + 0.5;
            (1. ..f64::from(i32::MAX) + 1.)
                .contains(&rounded)
                .then_some(rounded as i32)
        }
        Some(Self::new(length(width)?, length(height)?))
    }
    fn validate(self) -> Result<Self, CoreFault> {
        if self.width < 0 || self.height < 0 {
            return Err(CoreFault::OutOfBounds);
        }
        Ok(self)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measurement {
    pub width: i32,
    pub height: i32,
    pub baseline: i32,
}
/// Round a nonnegative point length to the signed layout grid, checking its range.
pub fn point_units(v: f32) -> Result<i32, CoreFault> {
    let scaled = f64::from(v) * 64. + 0.5;
    (v >= 0. && scaled < f64::from(i32::MAX) + 1.)
        .then_some(scaled as i32)
        .ok_or(CoreFault::OutOfBounds)
}
/// The fixed layout input, and the resolved text style a point-space host measures with:
/// its exact size, effective weight and line height.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FontSize {
    pub units: i32,
    point_bits: u32,
    pub weight: u16,
    pub direction: Direction,
    pub alignment: u8,
    /// Bit 0: field, bits 1..=3: white_space (0..=4), bit 4: text_overflow, bit 5: single-line editor, bit 6: Markdown.
    flags: u8,
    /// A named style's leading times the size; `None` is normal.
    leading_bits: u32,
    pub face: crate::style_ir::TextFace,
}
impl FontSize {
    pub fn points(self) -> f32 {
        f32::from_bits(self.point_bits)
    }
    pub fn leading(self) -> Option<f32> {
        (self.leading_bits != u32::MAX).then(|| f32::from_bits(self.leading_bits))
    }
    pub fn field(self) -> bool {
        self.flags & 1 != 0
    }
    pub fn with_markdown(mut self, enabled: bool) -> Self {
        self.flags = (self.flags & !64) | (u8::from(enabled) << 6);
        self
    }
    pub fn white_space(self) -> u8 {
        (self.flags >> 1) & 0x7
    }
    pub fn text_overflow(self) -> u8 {
        (self.flags >> 4) & 0x1
    }
}
const _: () = assert!(core::mem::size_of::<FontSize>() <= 24);

/// The compact font and any extra rows borrowed for one measurement.
#[derive(Clone, Copy)]
pub struct MeasureFont<'a> {
    pub size: FontSize,
    pub typography: Option<&'a TypographyRows>,
    pub runs: Option<&'a [OwnedTextRun]>,
}
/// Resolve a node's host text measurement inputs from its kind and computed style.
pub use points::font_size;
/// The host boundary of text measurement. Every method is the host's to answer; a hostless
/// grid measurer answers through [`Grid`].
pub trait TextMeasurer {
    /// A text node's measurement, with its exact point receipt when the host has one.
    fn receipt(
        &self,
        text: &str,
        size: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    /// A field's measurement from its one- or two-line sample.
    fn field_receipt(
        &self,
        multiline: bool,
        size: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    /// A measurement without wrapping.
    fn unwrapped(
        &self,
        text: &str,
        size: MeasureFont<'_>,
        available: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    fn min_content(&self, text: &str, size: MeasureFont<'_>) -> Result<Measurement, CoreFault>;
    /// The host answers in points, and positions follow its receipts.
    fn point_geometry(&self) -> bool;
}
/// A hostless measurer on the 1/64 grid: one question, no point receipts.
pub trait GridMeasure {
    fn measure(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<Measurement, CoreFault>;
}
/// Field samples a measurer answers for a one- and two-line field.
pub const FIELD_SAMPLES: [&str; 2] = [
    "00000000000000000000",
    "00000000000000000000\n00000000000000000000",
];
/// A grid measurer at the host boundary.
pub struct Grid<M>(pub M);
impl<M: GridMeasure> TextMeasurer for Grid<M> {
    fn receipt(
        &self,
        text: &str,
        size: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        Ok((self.0.measure(text, size, width)?, None))
    }
    fn field_receipt(
        &self,
        multiline: bool,
        size: MeasureFont<'_>,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        let sample = FIELD_SAMPLES[usize::from(multiline)];
        Ok((self.0.measure(sample, size, width)?, None))
    }
    fn unwrapped(
        &self,
        text: &str,
        size: MeasureFont<'_>,
        available: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        Ok((self.0.measure(text, size, available)?, None))
    }
    fn min_content(&self, text: &str, size: MeasureFont<'_>) -> Result<Measurement, CoreFault> {
        self.0.measure(text, size, 0)
    }
    fn point_geometry(&self) -> bool {
        false
    }
}
/// `white-space` values that suppress soft wrapping, in the kernel's wire order.
const WHITE_SPACE_NOWRAP: u8 = 2;
const WHITE_SPACE_PRE: u8 = 4;
/// The grid measurer hostless fixtures link as their text measurer.
pub const MONOSPACE: Grid<Monospace> = Grid(Monospace);
pub struct Monospace;
impl GridMeasure for Monospace {
    fn measure(
        &self,
        text: &str,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<Measurement, CoreFault> {
        let mut grid = GridLines::new(font, width);
        if grid.nowrap {
            let mut collapsed = Collapsed::default();
            collapsed.push(text);
            grid.line(collapsed.length(), 1)?;
        } else {
            for each in text.split('\n') {
                grid.line(each.chars().count(), 1)?;
            }
        }
        grid.finish()
    }
}
impl Monospace {
    /// The grid's measurement from a summary of the text: each distinct length of a line
    /// between line feeds with how many lines have it, and the text's [`Collapsed`] length.
    /// It equals [`GridMeasure::measure`] over the text, in work bounded by the summary.
    pub fn summarized(
        lengths: &[(usize, usize)],
        collapsed: usize,
        font: MeasureFont<'_>,
        width: i32,
    ) -> Result<Measurement, CoreFault> {
        let mut grid = GridLines::new(font, width);
        if grid.nowrap {
            grid.line(collapsed, 1)?;
        } else {
            for &(length, count) in lengths {
                grid.line(length, count)?;
            }
        }
        grid.finish()
    }
}
fn mul(a: i32, b: i32) -> Result<i32, CoreFault> {
    a.checked_mul(b).ok_or(CoreFault::IntegerOverflow)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutCounters {
    pub solver_work: u64,
    pub nodes_measured: u64,
    pub containers_laid_out: u64,
    pub boundary_short_circuits: u64,
    pub rollback_records_replayed: u64,
    pub child_visits: u64,
    pub line_item_reads: u64,
    pub restyle_visits: u64,
    /// The words of the set of named boxes that a body change read to find them.
    pub named_reads: u64,
    /// Root-mask checks performed when skipping roots already restyled on a body change.
    pub named_root_checks: u64,
    pub custom_property_steps: u64,
    /// Host text questions: receipts, unwrapped and minimum-content measurements.
    pub host_measurements: u64,
    /// Questions the delegated solver asked its children's solvers.
    pub solver_questions: u64,
    #[cfg(debug_assertions)]
    pub measured_leaf_questions: u64,
}
/// A committed scroll container's inner clip and furthest offsets in pixels.
pub struct ScrollPort {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub horizontal_maximum: f64,
    pub maximum: f64,
    /// Resolved physical padding in top, right, bottom, left order.
    pub padding: [f32; 4],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutOutput {
    pub precise: Option<PointFrame>,
    #[cfg(exact_typography)]
    pub(crate) content_baseline: u32,
    pub text: crate::style_ir::TextPresentation,
    pub appearance: u8,
    pub relative: bool,
    pub parent: Option<SlotId>,
    pub rect: Rect,
    pub baseline: i32,
    pub color: u32,
    pub dark: u32,
    pub font_size: i32,
    pub direction: Direction,
    pub display: Display,
}
/// What a host is given beside a node's layout where the node has it, held apart from the
/// record so that a node with neither pays nothing (`1190/quiet-head`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extended {
    /// Body size in binary32 bits for a root-relative paint, or zero without one.
    pub paint_body: u32,
    /// The border a host paints, resolved to the widths and colours a paint is built
    /// from, which can differ where the layout units do not.
    pub border: BorderPaint,
    scroll_bounds: ScrollBounds,
    #[cfg(exact_native)]
    pub field_insets: [i32; 4],
    pub typography: crate::style_ir::TypographyRows,
    pub interactive: Option<bool>,
    /// Native decoration propagated through ancestors, kept beside the authored wire row.
    #[cfg(exact_typography)]
    pub decoration: u8,
    /// Packed scroll-snap state (low nibble type, high nibble align), kept beside the wire row.
    pub snap: u8,
    /// Keep scroll presence and indicator policy in their wire bits. This leaves
    /// room for a frozen root size without growing the stored extension.
    scroll_flags: u8,
}
// The reporting axis can change at identical bounds. Keep it for change
// detection beside snap state, outside the layout wire format.
const HORIZONTAL_SCROLL: u8 = 1 << 7;

impl Extended {
    /// Extra fields kept beside the wire row for change detection and native projection.
    pub(crate) fn has_extra(&self) -> bool {
        #[cfg(exact_typography)]
        if self.decoration != 0 {
            return true;
        }
        #[cfg(exact_native)]
        if self.field_insets != [0; 4] {
            return true;
        }
        self.snap != 0 || self.horizontal_scroll()
    }
    /// The nonempty sections, in wire order: border, scroll bounds, typography,
    /// pointer events and root paint. Indicator width occupies bits 4–5 with no payload.
    pub(crate) fn bits(&self) -> u8 {
        u8::from(self.border.painted())
            | (self.scroll_flags & !HORIZONTAL_SCROLL)
            | u8::from(self.typography != Default::default()) << 2
            | u8::from(self.interactive.is_some()) << 3
            | u8::from(self.paint_body != 0) << 6
    }
    /// The bytes that follow a record's layout for these bits.
    pub(crate) fn wire_size(bits: u8) -> usize {
        usize::from(bits != 0)
            + usize::from(bits & 1) * 49
            + usize::from(bits >> 1 & 1) * 28
            + usize::from(bits >> 2 & 1) * 11
            + usize::from(bits >> 3 & 1)
            + usize::from(bits >> 6 & 1) * 4
    }
}
#[cfg(not(exact_typography))]
const _: () = assert!(core::mem::size_of::<LayoutOutput>() <= 88);

impl LayoutOutput {
    const PINNED_BOTTOM: u8 = 1 << 6;

    /// A height change moves the top edge of an absolute box with only a bottom inset.
    #[cfg(exact_native)]
    pub fn pinned_bottom(&self) -> bool {
        self.appearance & Self::PINNED_BOTTOM != 0
    }

    pub(crate) fn wire_size(self) -> usize {
        38 + usize::from(self.precise.is_some()) * 20
            + usize::from(self.has_presentation()) * 5
            + usize::from(self.text.start != Default::default()) * 7
            + usize::from(cfg!(exact_typography)) * 4
            + self.text.face.wire_size(self.text.ink_flags())
    }
    /// The first line's baseline in points as bits, which a host's text style is given.
    #[cfg(exact_typography)]
    pub fn first_line(self) -> u32 {
        self.content_baseline
    }
    /// The clip a host draws a scroll container's children in and its furthest
    /// offsets, from this record and the scroll bounds beside it.
    pub fn scroll_port(self, extended: Option<Extended>) -> ScrollPort {
        let s = extended.and_then(|e| e.scroll()).unwrap_or(ScrollBounds {
            left: 0,
            top: 0,
            width: self.rect.width,
            height: self.rect.height,
            overflow_width: self.rect.width,
            overflow_height: self.rect.height,
            overflow_bottom: self.rect.height,
            padding: [0; 4],
        });
        let (horizontal_maximum, maximum) = s.travel();
        ScrollPort {
            left: points(s.left),
            top: points(s.top),
            width: points(s.width),
            height: points(s.height),
            horizontal_maximum,
            maximum,
            padding: s.padding.map(points),
        }
    }
    pub(crate) fn has_presentation(self) -> bool {
        self.text != Default::default() || self.relative || self.appearance != 0
    }
    #[inline]
    pub fn sticky_top_edge(self) -> bool {
        self.appearance & (1 << 5) != 0
    }
    #[inline]
    pub fn sticky(self) -> bool {
        self.appearance & (1 << 4) != 0
    }
}
/// A product with a border-style declaration retains its painted sides.
pub type BorderReader = fn(&ComputedStyle) -> crate::style_ir::BorderPaint;
pub fn read_border(style: &ComputedStyle) -> crate::style_ir::BorderPaint {
    style.border_paint()
}
mod inheritance;
use inheritance::Subscribers;
use session::StoredStyle;
/// A computed style as its rows hold it: an entry of the seam's pool, which a refused
/// allocation leaves as it was.
#[derive(Clone)]
pub(crate) struct Shared(Handle<StoredStyle>);
impl Shared {
    fn get(&self) -> Ref<'_, ComputedStyle> {
        Ref::map(self.0.get(), StoredStyle::get)
    }
    #[inline]
    fn ptr_key(&self) -> usize {
        core::ptr::from_ref(&*self.get()) as usize
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct MountKey {
    site: usize,
    parent_style: usize,
    kind: LayoutKind,
    is_last: bool,
}
#[derive(Clone)]
struct KeptStyle {
    style: Shared,
    memo: Option<MountKey>,
}
impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        self.0.identical(&other.0) || *self.get() == *other.get()
    }
}
impl Eq for Shared {}
impl core::fmt::Debug for Shared {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.get().fmt(f)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayoutRow {
    reads_body: bool,
    kind: LayoutKind,
    text: Text,
    site: StyleSite,
    state: SelectorState,
    /// One allocation for the boxes styled alike ([`LayoutSeam::shared`]).
    style: Shared,
    inline: InlineStyle,
    parent: Option<SlotId>,
    first: Option<SlotId>,
    last: Option<SlotId>,
    prev: Option<SlotId>,
    next: Option<SlotId>,
    subscribers: Subscribers,
    inherit_prev: Option<SlotId>,
    inherit_next: Option<SlotId>,
    space: Constraints,
    #[cfg(exact_typography)]
    content_baseline: u32,
    rect: Rect,
    baseline: i32,
    interior: Option<LayoutInterior>,
    participates: bool,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    let layout = if cfg!(exact_typography) { 296 } else { 288 };
    let extension = if cfg!(exact_native) { 136 } else { 120 };
    assert!(core::mem::size_of::<LayoutRow>() <= layout);
    assert!(core::mem::size_of::<Extended>() <= extension);
};
/// A box before its first style: what a mount is given.
pub(crate) struct Unstyled {
    pub kind: LayoutKind,
    pub text: Text,
    pub site: StyleSite,
    pub parent: Option<SlotId>,
    pub space: Constraints,
}
impl LayoutRow {
    #[inline]
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self {
            text: self.text.clone(),
            site: self.site.clone(),
            state: self.state.try_copy()?,
            style: self.style.clone(),
            subscribers: self.subscribers.try_copy()?,
            inline: self.inline.try_copy()?,
            ..*self
        })
    }
    fn output(&self) -> LayoutOutput {
        use crate::style_ir::StyleValue::{Auto, Length};
        let style = &*self.style.get();
        let sticky_top = style.position == 3
            && matches!(style.insets, [Length(0), Auto, Auto, Auto])
            && matches!(style.margin, [Length(0), _, Length(0), _]);
        let pinned_bottom = cfg!(exact_native)
            && style.position == 2
            && style.insets[0] == Auto
            && style.insets[2] != Auto;
        LayoutOutput {
            precise: None,
            #[cfg(exact_typography)]
            content_baseline: self.content_baseline,
            text: style.text,
            appearance: style.appearance
                | (u8::from(style.appearance != 0 && style.written(StylePropId::APPEARANCE)) << 3)
                | (u8::from(style.position == 3) << 4)
                | (u8::from(sticky_top) << 5)
                | if pinned_bottom {
                    LayoutOutput::PINNED_BOTTOM
                } else {
                    0
                },
            relative: style.relative,
            parent: self.parent,
            rect: self.rect,
            baseline: self.baseline,
            color: style.color,
            dark: style.dark,
            font_size: style.font_size,
            direction: style.direction,
            display: style.display,
        }
    }
    fn extended(&self, borders: Option<BorderReader>, body: BodyFont) -> Option<Extended> {
        let e = Extended {
            paint_body: if self.reads_body {
                body.points().to_bits()
            } else {
                0
            },
            border: borders.map_or_else(Default::default, |read| read(&self.style.get())),
            #[cfg(exact_native)]
            field_insets: match self.interior {
                Some(LayoutInterior::FieldInsets(edges)) => edges,
                _ => [0; 4],
            },
            scroll_bounds: match self.interior {
                Some(LayoutInterior::Scroll(bounds)) => bounds,
                _ => ScrollBounds::default(),
            },
            typography: self.style.get().typography(),
            interactive: self.style.get().interactive(),
            #[cfg(exact_typography)]
            decoration: self.style.get().effective_decoration(),
            snap: self.style.get().snap(),
            scroll_flags: self.scroll_flags(),
        };
        (e.bits() != 0 || e.has_extra()).then_some(e)
    }
}
/// The styles the seam keeps for the next box styled alike.
const KEPT: usize = 32;
#[derive(Default)]
pub struct LayoutSeam {
    #[cfg(test)]
    output_reads: core::cell::Cell<usize>,
    #[cfg(test)]
    recomputed: usize,
    token_work: crate::style_ir::TokenWork,
    /// The session's column of the kernel's text-style table, by its index.
    column: u8,
    pub(crate) body: BodyFont,
    border_grid: Option<BorderGrid>,
    /// The named styles' link and the mounted boxes whose size starts from a named style,
    /// behind one pointer that a session whose links select no named style leaves empty.
    /// The marked boxes are the body's dependents wherever they are mounted, since a
    /// named style is read at the body: a body change visits these and no other box.
    /// Each mark is journaled, so a refused turn leaves the set as the turn before left
    /// it; a session that mounts no such box holds no word.
    pub(crate) named: Option<Box<named::Held>>,
    insets: Option<Box<insets::Insets>>,
    needs_flush: bool,
    /// The pool every row's style is an entry of, the styles of the boxes most recently
    /// styled, and the place of the oldest of them. A turn's replacements are journaled:
    /// a refused turn leaves the committed list. The place of the style last found is where
    /// the next search starts: the boxes of a list are styled alike in runs, and a row's
    /// boxes in one order.
    pool: Pool<StoredStyle>,
    styles: Vec<KeptStyle>,
    oldest: u8,
    last: u8,
    pub(crate) rows: PagedColumn<LayoutRow>,
    #[cfg(debug_assertions)]
    counters: LayoutCounters,
}
impl LayoutSeam {
    #[inline]
    fn clear_mount_memo(&mut self) {
        for kept in &mut self.styles {
            kept.memo = None;
        }
    }
    pub(crate) fn begin(&mut self, driver: &mut Option<Box<dyn LayoutDriver>>) {
        #[cfg(debug_assertions)]
        {
            self.counters = LayoutCounters::default();
            self.token_work.0.set(0);
        }
        self.clear_mount_memo();
        self.needs_flush = false;
        if let Some(d) = driver.as_mut() {
            d.begin();
        }
    }
    pub(crate) fn commit(&mut self, driver: &mut Option<Box<dyn LayoutDriver>>) {
        self.clear_mount_memo();
        self.needs_flush = false;
        if let Some(d) = driver.as_mut() {
            while !d.commit() {}
        }
    }
    pub(crate) async fn commit_async(&mut self, driver: &mut Option<Box<dyn LayoutDriver>>) {
        self.clear_mount_memo();
        self.needs_flush = false;
        if let Some(d) = driver.as_mut() {
            while !d.commit() {
                crate::stepped::yield_checkpoint().await;
            }
        }
    }
    pub(crate) fn rollback(&mut self, driver: &mut Option<Box<dyn LayoutDriver>>) {
        self.clear_mount_memo();
        self.needs_flush = false;
        if let Some(d) = driver.as_mut() {
            let replayed = loop {
                if let Some(n) = d.rollback() {
                    break n;
                }
            };
            #[cfg(debug_assertions)]
            {
                self.counters.rollback_records_replayed += replayed;
            }
            #[cfg(not(debug_assertions))]
            let _ = replayed;
        }
    }
    pub(crate) async fn rollback_async(&mut self, driver: &mut Option<Box<dyn LayoutDriver>>) {
        self.clear_mount_memo();
        self.needs_flush = false;
        if let Some(d) = driver.as_mut() {
            let replayed = loop {
                if let Some(n) = d.rollback() {
                    break n;
                }
                crate::stepped::yield_checkpoint().await;
            };
            #[cfg(debug_assertions)]
            {
                self.counters.rollback_records_replayed += replayed;
            }
            #[cfg(not(debug_assertions))]
            let _ = replayed;
        }
    }
    pub(crate) fn rollback_row(
        &mut self,
        slot: u32,
        old: Option<(u32, LayoutRow)>,
    ) -> Result<(), CoreFault> {
        *self.rows.rows.get_mut(slot).ok_or(CoreFault::OutOfBounds)? = old;
        #[cfg(debug_assertions)]
        {
            self.counters.rollback_records_replayed += 1;
        }
        Ok(())
    }
    pub(crate) fn rollback_page(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.rows.rows.discard_page(slot)?;
        #[cfg(debug_assertions)]
        {
            self.counters.rollback_records_replayed += 1;
        }
        Ok(())
    }
    pub fn counters(&self) -> LayoutCounters {
        #[cfg(debug_assertions)]
        {
            LayoutCounters {
                custom_property_steps: self.token_work.0.get(),
                ..self.counters
            }
        }
        #[cfg(not(debug_assertions))]
        {
            Default::default()
        }
    }
    pub(crate) fn parent(&self, id: SlotId) -> Result<Option<SlotId>, CoreFault> {
        Ok(self.row(id)?.parent)
    }
    pub fn output(&self, id: SlotId) -> Option<LayoutOutput> {
        #[cfg(test)]
        self.output_reads.set(self.output_reads.get() + 1);
        self.rows.get(id).map(LayoutRow::output)
    }
    pub fn extended(&self, id: SlotId) -> Option<Extended> {
        self.extended_with(id, Some(read_border))
    }
    pub(super) fn extended_with(
        &self,
        id: SlotId,
        borders: Option<BorderReader>,
    ) -> Option<Extended> {
        self.rows.get(id)?.extended(borders, self.body)
    }
    pub fn style(&self, id: SlotId) -> Option<Ref<'_, ComputedStyle>> {
        self.rows.get(id).map(|r| r.style.get())
    }
    /// A computed style as a row holds it: the allocation of the last box styled alike,
    /// among the last few styled, or a new one in the place of the oldest. The rows of a
    /// list hold one between them, and a row's record and its preimage are that much
    /// smaller. A new entry keeps the driver's exact copy when available. The journal
    /// holds the displaced entry until the turn commits.
    #[inline]
    fn shared(
        &mut self,
        style: ComputedStyle,
        memo: Option<MountKey>,
        retained: Option<alloc::rc::Rc<ComputedStyle>>,
        j: &mut TxnJournal,
    ) -> Result<Shared, CoreFault> {
        let mut at = usize::from(self.last);
        for _ in 0..self.styles.len() {
            if at >= self.styles.len() {
                at = 0;
            }
            let held = &mut self.styles[at];
            if *held.style.get() == style {
                if memo.is_some() {
                    held.memo = memo;
                }
                self.last = at as u8;
                return Ok(held.style.clone());
            }
            at += 1;
        }
        j.reserve_one()?;
        if self.styles.capacity() == 0 {
            self.styles.try_reserve_exact(KEPT)?;
        }
        let shared = Shared(self.pool.put(StoredStyle::new(style, retained)?)?);
        let entry = KeptStyle {
            style: shared.clone(),
            memo,
        };
        let full = self.styles.len() == KEPT;
        let (at, replaced) = match self.styles.get_mut(usize::from(self.oldest)) {
            Some(place) if full => {
                let at = self.oldest;
                self.oldest = (at + 1) % KEPT as u8;
                (at, Some(core::mem::replace(place, entry).style))
            }
            _ => {
                self.styles.extend(Some(entry));
                ((self.styles.len() - 1) as u8, None)
            }
        };
        j.record(crate::journal::Undo::Style(at, replaced));
        self.last = at;
        Ok(shared)
    }
    /// Put back what a refused turn's new style replaced among those kept.
    pub(crate) fn rollback_style(&mut self, at: u8, replaced: Option<Shared>) {
        match (replaced, self.styles.get_mut(usize::from(at))) {
            (Some(old), Some(place)) => {
                *place = KeptStyle {
                    style: old,
                    memo: None,
                };
                self.oldest = at;
            }
            _ => self.styles.truncate(usize::from(at)),
        }
        self.clear_mount_memo();
    }
    pub(crate) fn require_container(&self, id: SlotId) -> Result<(), CoreFault> {
        let kind = self.row(id)?.kind;
        if kind.is_leaf() && kind != LayoutKind::Select {
            return Err(CoreFault::TypeMismatch);
        }
        Ok(())
    }
    pub(crate) fn is_text_paragraph(&self, id: SlotId) -> bool {
        self.row(id)
            .is_ok_and(|r| matches!(r.kind, LayoutKind::Text | LayoutKind::AbsentText))
    }
    pub(crate) fn row(&self, id: SlotId) -> Result<&LayoutRow, CoreFault> {
        self.rows.get(id).ok_or(CoreFault::StaleSlot)
    }
    fn log(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<(), CoreFault> {
        j.before_layout(id, &mut self.rows)
    }
    fn edit(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<&mut LayoutRow, CoreFault> {
        self.log(id, j)?;
        self.rows
            .rows
            .get_mut(id.slot)
            .and_then(Option::as_mut)
            .filter(|(g, _)| *g == id.generation)
            .map(|(_, r)| r)
            .ok_or(CoreFault::StaleSlot)
    }
    fn mount(
        &mut self,
        id: SlotId,
        new: Unstyled,
        text_str: &str,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let Unstyled {
            kind,
            text,
            site,
            parent,
            space,
        } = new;
        let (mut state, mut prev) = (SelectorState::default(), None);
        if let Some(p) = parent {
            let parent = self.row(p)?;
            if !parent.kind.accepts_child(kind) {
                return Err(CoreFault::TypeMismatch);
            }
            prev = parent.last;
            if let Some(prev) = prev {
                let row = self.edit(prev, j)?;
                row.next = Some(id);
                if row.site.last(&mut row.state, false)? {
                    self.restyle(prev, j, driver)?;
                }
            }
            let parent = self.edit(p, j)?;
            parent.first = parent.first.or(Some(id));
            parent.last = Some(id);
            site.last(&mut state, true)?;
        }
        #[cfg(debug_assertions)]
        {
            self.counters.restyle_visits += 1;
        }
        let inline = InlineStyle::default();
        let mount_key = self.insets.is_none().then(|| MountKey {
            site: site.ptr_key(),
            parent_style: parent
                .and_then(|p| self.rows.get(p))
                .map_or(0, |r| r.style.ptr_key()),
            kind,
            is_last: parent.is_some(),
        });
        let memo_hit = mount_key.and_then(|key| {
            let mut at = usize::from(self.last);
            for _ in 0..self.styles.len() {
                if at >= self.styles.len() {
                    at = 0;
                }
                if self.styles[at].memo == Some(key) {
                    self.last = at as u8;
                    return Some(self.styles[at].style.clone());
                }
                at += 1;
            }
            None
        });
        let (style, named, inherits) = if let Some(hit) = memo_hit {
            let (named, inherits) = {
                let s = hit.get();
                (s.named, s.inherits)
            };
            (hit, named, inherits)
        } else {
            let parent_style = parent.and_then(|p| self.style(p));
            let style = site.compute(
                &state,
                &inline,
                parent_style.as_deref(),
                self.column(),
                kind,
                self.body,
                &self.token_work,
                self.insets.as_deref(),
                self.border_grid,
            )?;
            let cacheable = mount_key.filter(|_| {
                !style.has_tokens() && parent_style.as_deref().is_none_or(|p| !p.has_tokens())
            });
            drop(parent_style);
            let (named, inherits) = (style.named, style.inherits);
            if let Some(insets) = &mut self.insets {
                insets.mark(id, None, Some(&style), j)?;
            }
            let style = self.shared(style, cacheable, None, j)?;
            (style, named, inherits)
        };
        let root_space = parent.is_none().then_some(space);
        if let Some(d) = driver.as_mut() {
            let style = style.get();
            while !d.mount(id, parent, kind, &style, text_str, root_space)? {}
        }
        self.log(id, j)?;
        self.depends(id, false, named, j)?;
        let row = LayoutRow {
            reads_body: false,
            kind,
            text,
            site,
            state,
            style,
            inline,
            parent,
            subscribers: Default::default(),
            inherit_next: None,
            inherit_prev: None,
            first: None,
            last: None,
            prev,
            next: None,
            space,
            #[cfg(exact_typography)]
            content_baseline: 0,
            rect: Rect::default(),
            baseline: 0,
            interior: None,
            participates: false,
        };
        self.rows.insert(id, row)?;
        self.subscribe(id, 0, inherits, j)?;
        self.sync_paragraph_runs(id, parent, driver)?;
        self.needs_flush = true;
        Ok(())
    }
    pub(crate) fn place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
        _forward: Option<bool>,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let row = self.row(id)?;
        if row.parent != Some(parent) || before == Some(id) {
            return Err(CoreFault::StaleBase);
        }
        let (prev, next) = (row.prev, row.next);
        if next == before {
            return Ok(());
        }
        if let Some(b) = before {
            if self.row(b)?.parent != Some(parent) {
                return Err(CoreFault::StaleBase);
            }
        }
        let was_last = self.row(parent)?.last;
        if let Some(prev) = prev {
            self.edit(prev, j)?.next = next;
        } else {
            self.edit(parent, j)?.first = next;
        }
        if let Some(next) = next {
            self.edit(next, j)?.prev = prev;
        } else {
            self.edit(parent, j)?.last = prev;
        }
        let left = if let Some(b) = before {
            self.row(b)?.prev
        } else {
            self.row(parent)?.last
        };
        if let Some(l) = left {
            self.edit(l, j)?.next = Some(id);
        } else {
            self.edit(parent, j)?.first = Some(id);
        }
        if let Some(b) = before {
            self.edit(b, j)?.prev = Some(id);
        } else {
            self.edit(parent, j)?.last = Some(id);
        }
        let r = self.edit(id, j)?;
        r.prev = left;
        r.next = before;
        let last = self.row(parent)?.last;
        if was_last != last {
            if let Some(l) = was_last {
                self.last(l, false, j, driver)?;
            }
            if let Some(l) = last {
                self.last(l, true, j, driver)?;
            }
        }
        if let Some(d) = driver.as_mut() {
            let mut next = before;
            while let Some(b) = next {
                if self
                    .rows
                    .get(b)
                    .is_some_and(|r| r.kind.is_top_layer() || r.kind == LayoutKind::Metadata)
                {
                    next = self.rows.get(b).and_then(|r| r.next);
                } else {
                    break;
                }
            }
            d.place_before(id, parent, next)?;
        }
        self.sync_paragraph_runs(id, Some(parent), driver)?;
        self.needs_flush = true;
        Ok(())
    }
    pub(crate) fn unmount(
        &mut self,
        id: SlotId,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let Some(row) = self.rows.get(id) else {
            return Ok(());
        };
        let (parent, prev, next, mut child) = (row.parent, row.prev, row.next, row.first);
        let (named, inherits) = {
            let style = row.style.get();
            if let Some(insets) = &mut self.insets {
                insets.mark(id, Some(&style), None, j)?;
            }
            (style.named || row.reads_body, style.inherits)
        };
        self.clear_mount_memo();
        self.subscribe(id, inherits, 0, j)?;
        self.depends(id, named, false, j)?;
        if let Some(p) = parent {
            if let Some(prev) = prev {
                self.edit(prev, j)?.next = next;
            } else {
                self.edit(p, j)?.first = next;
            }
            if let Some(next) = next {
                self.edit(next, j)?.prev = prev;
            } else {
                self.edit(p, j)?.last = prev;
                if let Some(prev) = prev {
                    self.last(prev, true, j, driver)?;
                }
            }
        }
        if let Some(d) = driver.as_mut() {
            while !d.unmount(id)? {}
        }
        while let Some(c) = child {
            let row = self.edit(c, j)?;
            row.inherit_next = None;
            row.inherit_prev = None;
            child = row.next;
            row.parent = None;
            row.prev = None;
            row.next = None;
            let space = row.space;
            row.site.last(&mut row.state, false)?;
            if let Some(d) = driver.as_mut() {
                d.constrain_root(c, space)?;
            }
            self.restyle(c, j, driver)?;
        }
        self.log(id, j)?;
        self.rows.remove(id);
        self.sync_paragraph_runs(id, parent, driver)?;
        self.needs_flush = true;
        Ok(())
    }
    pub(crate) fn current_text(&self, id: SlotId) -> Option<&Text> {
        let row = self.rows.get(id)?;
        row.kind.is_text().then_some(&row.text)
    }
    pub(crate) async fn unmount_async(
        &mut self,
        id: SlotId,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let Some(row) = self.rows.get(id) else {
            return Ok(());
        };
        let (parent, prev, next, mut child) = (row.parent, row.prev, row.next, row.first);
        let (named, inherits) = {
            let style = row.style.get();
            (style.named || row.reads_body, style.inherits)
        };
        self.clear_mount_memo();
        self.subscribe(id, inherits, 0, j)?;
        self.depends(id, named, false, j)?;
        if let Some(p) = parent {
            if let Some(prev) = prev {
                self.edit(prev, j)?.next = next;
            } else {
                self.edit(p, j)?.first = next;
            }
            if let Some(next) = next {
                self.edit(next, j)?.prev = prev;
            } else {
                self.edit(p, j)?.last = prev;
                if let Some(prev) = prev {
                    self.last(prev, true, j, driver)?;
                }
            }
        }
        if let Some(d) = driver.as_mut() {
            while !d.unmount(id)? {
                crate::stepped::yield_checkpoint().await;
            }
        }
        let mut promoted = 0usize;
        while let Some(c) = child {
            if promoted != 0 && promoted % 4 == 0 {
                crate::stepped::yield_checkpoint().await;
            }
            promoted += 1;
            let row = self.edit(c, j)?;
            row.inherit_next = None;
            row.inherit_prev = None;
            child = row.next;
            row.parent = None;
            row.prev = None;
            row.next = None;
            let space = row.space;
            row.site.last(&mut row.state, false)?;
            if let Some(d) = driver.as_mut() {
                d.constrain_root(c, space)?;
            }
            self.restyle(c, j, driver)?;
        }
        self.log(id, j)?;
        self.rows.remove(id);
        self.sync_paragraph_runs(id, parent, driver)?;
        self.needs_flush = true;
        Ok(())
    }
    pub(crate) fn set_text(
        &mut self,
        id: SlotId,
        text: &Text,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        if self
            .rows
            .get(id)
            .is_some_and(|r| r.kind.is_text() && r.text != *text)
        {
            self.edit(id, j)?.text = text.clone();
            if let Some(d) = driver.as_mut() {
                text.with_str(|s| {
                    while !d.set_text(id, s)? {}
                    Ok::<_, CoreFault>(())
                })?;
            }
            self.sync_paragraph_runs(id, None, driver)?;
            self.needs_flush = true;
        }
        Ok(())
    }
    fn last(
        &mut self,
        id: SlotId,
        on: bool,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let row = self.edit(id, j)?;
        if row.site.last(&mut row.state, on)? {
            self.restyle(id, j, driver)?;
        }
        Ok(())
    }
    /// A body change visits roots, registered readers and their inheriting descendants.
    pub(crate) fn set_body(
        &mut self,
        roots: &[SlotId],
        body: BodyFont,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        if body == self.body {
            return Ok(());
        }
        j.before_body(self.body)?;
        self.body = body;
        if let Some(driver) = driver.as_deref_mut() {
            self.needs_flush |= driver.set_root_font(body)?;
        }
        self.clear_mount_memo();
        for &root in roots {
            self.restyle(root, j, driver)?;
        }
        if let Some(held) = &self.insets {
            for id in held.root_font_readers()? {
                if !roots.contains(&id) {
                    self.restyle(id, j, driver)?;
                }
            }
        }
        // The marked boxes are the link's to visit: a session without it has none.
        if let Some(visit) = self.named.as_deref().map(named::Held::restyle) {
            visit(self, roots, j, driver)?;
        }
        Ok(())
    }
    /// The session's column with the named styles' link it holds.
    fn column(&self) -> named::FontColumn {
        named::FontColumn::held(self.column, self.named.as_deref())
    }
    /// Take the session's column and hold the named styles' link its links select: a
    /// session is linked once, as it is made.
    pub(crate) fn link(&mut self, column: named::FontColumn, styles: Option<named::NamedStyles>) {
        self.column = column.index() as u8;
        self.clear_mount_memo();
        if let Some(styles) = styles {
            self.named.get_or_insert_with(|| styles.hold());
        }
    }
    /// The named styles' link the session holds, which the literal parser asks.
    pub(crate) fn names(&self) -> Option<named::NamedStyles> {
        self.named.as_deref().map(named::Held::link)
    }
    /// Count a word of the set of named boxes read to find them.
    #[inline]
    pub(crate) fn count_named_read(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counters.named_reads += 1;
        }
    }
    /// Count a root-mask check while skipping roots already restyled on a body change.
    #[inline]
    pub(crate) fn count_named_root_check(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counters.named_root_checks += 1;
        }
    }
    /// Mark a box whose style starts from a named style, or no longer does, as a dependent
    /// of the body. The set is made and grows through the named styles' link, which a
    /// session that can mount such a box holds.
    fn depends(
        &mut self,
        id: SlotId,
        was: bool,
        is: bool,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if was == is {
            return Ok(());
        }
        let held = self.named.as_deref_mut();
        held.ok_or(CoreFault::InvalidPlan)?.mark(id.slot, is, j)
    }
    /// Mark a slot's box as named where it is not, and unmark it where it is: a mark and
    /// its undo are the one step.
    pub(crate) fn mark_named(&mut self, slot: u32) {
        if let Some(held) = self.named.as_deref_mut() {
            held.toggle(slot);
        }
    }
    pub(crate) fn restyle(
        &mut self,
        id: SlotId,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        self.restyle_from(id, None, j, driver)
    }
    fn restyle_from(
        &mut self,
        id: SlotId,
        mut ready: Option<Shared>,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        self.clear_mount_memo();
        let mut next = Some(id);
        let mut todo: Vec<SlotId> = Vec::new();
        while let Some(id) = next.take().or_else(|| todo.pop()) {
            #[cfg(debug_assertions)]
            {
                self.counters.restyle_visits += 1;
            }
            let reads_body = self.row(id)?.reads_body;
            if reads_body {
                // The paint basis can change while the computed style stays fixed.
                self.log(id, j)?;
            }
            let shared = ready.take();
            #[cfg(test)]
            if shared.is_none() {
                self.recomputed += 1;
            }
            let row = self.row(id)?;
            let borrowed = shared.as_ref().map(Shared::get);
            let mut fresh = None;
            let new = match borrowed.as_deref() {
                Some(style) => style,
                None => fresh.insert(row.site.compute(
                    &row.state,
                    &row.inline,
                    row.parent.and_then(|p| self.style(p)).as_deref(),
                    self.column(),
                    row.kind,
                    self.body,
                    &self.token_work,
                    self.insets.as_deref(),
                    self.border_grid,
                )?),
            };
            let (changes, was, relayout) = {
                let old = row.style.get();
                if new == &*old {
                    continue;
                }
                let relayout = !new.layout_equal(&old);
                (
                    new.inherited_changes(&old),
                    (old.inherits, old.named),
                    relayout,
                )
            };
            if changes != 0 {
                self.enqueue_readers(&row.subscribers, changes, &mut todo)?;
            }
            if let Some(insets) = &mut self.insets {
                let old = self.rows.get(id).ok_or(CoreFault::StaleSlot)?.style.get();
                insets.mark(id, Some(&old), Some(new), j)?;
            }
            self.subscribe(id, was.0, new.inherits, j)?;
            if !reads_body {
                self.depends(id, was.1, new.named, j)?;
            }
            let retained = match driver.as_mut() {
                Some(d) if relayout => d.set_and_retain_style(id, new)?,
                _ => None,
            };
            drop(borrowed);
            let new = match shared {
                Some(style) => style,
                None => self.shared(fresh.unwrap(), None, retained, j)?,
            };
            self.edit(id, j)?.style = new;
            self.needs_flush |= relayout;
            self.sync_paragraph_runs(id, None, driver)?;
        }
        Ok(())
    }
    fn apply_delta(
        rows: &mut PagedColumn<LayoutRow>,
        j: &mut TxnJournal,
        delta: LayoutDelta,
    ) -> Result<(), CoreFault> {
        let Some(cur) = rows.get(delta.id) else {
            return Ok(());
        };
        // A text's first line is published beside its box: a baseline that moves
        // inside a box whose own baseline is held at its height is a change.
        #[cfg(exact_typography)]
        let first_line = cur.content_baseline == points(delta.first_line).to_bits();
        #[cfg(not(exact_typography))]
        let first_line = true;
        if cur.rect == delta.rect
            && cur.baseline == delta.baseline
            && cur.participates == delta.participates
            && cur.interior == delta.interior
            && first_line
        {
            return Ok(());
        }
        j.before_layout(delta.id, rows)?;
        let r = rows
            .rows
            .get_mut(delta.id.slot)
            .and_then(Option::as_mut)
            .filter(|(g, _)| *g == delta.id.generation)
            .map(|(_, r)| r)
            .ok_or(CoreFault::StaleSlot)?;
        r.rect = delta.rect;
        r.baseline = delta.baseline;
        r.participates = delta.participates;
        r.interior = delta.interior;
        #[cfg(exact_typography)]
        {
            r.content_baseline = points(delta.first_line).to_bits();
        }
        Ok(())
    }
    fn record_flush_stats(&mut self, stats: DriverStats) {
        #[cfg(debug_assertions)]
        {
            self.counters.solver_work += stats.solver_work;
            self.counters.nodes_measured += stats.nodes_revalidated;
            self.counters.containers_laid_out += stats.full_roots;
            self.counters.boundary_short_circuits += stats.short_circuits;
            self.counters.child_visits += stats.child_questions;
            self.counters.solver_questions += stats.child_questions;
            self.counters.measured_leaf_questions += stats.measured_leaf_questions;
            self.counters.host_measurements += stats.host_measurements;
        }
        #[cfg(not(debug_assertions))]
        let _ = stats;
        self.needs_flush = false;
    }
    pub(crate) fn flush(
        &mut self,
        j: &mut TxnJournal,
        links: &mut LayoutLinks,
    ) -> Result<(), CoreFault> {
        if !self.needs_flush {
            return Ok(());
        }
        let Some(driver) = links.driver.as_mut() else {
            return Err(CoreFault::InvalidPlan);
        };
        let stats = {
            let rows = &mut self.rows;
            let mut emit = |delta: LayoutDelta| Self::apply_delta(rows, j, delta);
            driver.flush_sync(&links.text, &mut emit)?
        };
        self.record_flush_stats(stats);
        Ok(())
    }
    pub(crate) async fn flush_async(
        &mut self,
        j: &mut TxnJournal,
        links: &mut LayoutLinks,
    ) -> Result<(), CoreFault> {
        if !self.needs_flush {
            return Ok(());
        }
        let Some(driver) = links.driver.as_mut() else {
            return Err(CoreFault::InvalidPlan);
        };
        let stats = {
            let rows = &mut self.rows;
            let mut emit = |delta: LayoutDelta| Self::apply_delta(rows, j, delta);
            driver.flush(&links.text, &mut emit).await?
        };
        self.record_flush_stats(stats);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests;
