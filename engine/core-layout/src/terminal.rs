//! Terminal cell-quantized layout driver wrapper (LLP 1211 D2).
//!
//! Linked only through `exact_core_link::terminal()` (`Links.layout` function pointer),
//! costing zero bytes in non-terminal web, iOS, and Android builds (P9).

use crate::{templates::Track, CoreLayoutDriver};
use alloc::{boxed::Box, collections::BTreeMap, string::String, vec::Vec};
use exact_core::{
    layout_seam::{
        Constraints, DriverStats, LayoutDelta, LayoutDriver, LayoutEnv, LayoutFlush, LayoutKind,
        LayoutRetirement, OwnedTextRun, OwnerBlock, TextSource,
    },
    style_ir::{BodyFont, ComputedStyle, StyleValue},
    CoreFault, SlotId,
};

const COL_PX: f32 = 8.0;
const ROW_PX: f32 = 16.0;
const COL_RAW: i32 = 8 * 64;
const ROW_RAW: i32 = 16 * 64;

fn round_half_away(x: f64) -> f64 {
    let mag = x.abs();
    if !x.is_finite() || mag >= 4_503_599_627_370_496.0 {
        return x;
    }
    let trunc = (mag as u64) as f64;
    let rounded = trunc + f64::from(u8::from(mag - trunc >= 0.5));
    if x.is_sign_negative() {
        -rounded
    } else {
        rounded
    }
}

/// Round a point-valued `StyleValue` to whole cells (`COL_RAW` or `ROW_RAW`).
/// Percentages, `auto`, and calculations pass through unchanged.
fn snap_cell(value: StyleValue, cell_px: f32, cell_raw: i32) -> StyleValue {
    match value {
        StyleValue::Length(raw) => {
            if raw == 0 {
                StyleValue::Length(0)
            } else {
                let cells = round_half_away(f64::from(raw) / f64::from(cell_raw));
                let snapped = (cells as i64).saturating_mul(i64::from(cell_raw));
                let clamped = snapped.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
                StyleValue::Length(clamped)
            }
        }
        StyleValue::Points(bits) => {
            let px = f32::from_bits(bits);
            if px == 0.0 || !px.is_finite() {
                value
            } else {
                let snapped =
                    (round_half_away(f64::from(px) / f64::from(cell_px)) as f32) * cell_px;
                StyleValue::Points(snapped.to_bits())
            }
        }
        other => other,
    }
}

/// Apply terminal cell-box rules to a `ComputedStyle` before `layout/` solves it:
/// - Terminal boxes use `border-box` sizing so `width="100%"` with borders or padding
///   fits inside the viewport without clipping the right edge.
/// - Any drawn border side occupies one full cell (`16` px top/bottom, `8` px left/right).
/// - Point padding, margin, and gap quantize to whole cells on their axis.
pub(crate) fn quantize_terminal_style(style: &ComputedStyle) -> ComputedStyle {
    let mut out = style.clone();
    out.border_box = true;
    let painted = style.painted_border();
    let uniform = style.border.length(0).ok().flatten().unwrap_or(0).max(0);
    // Clear uniform border so per-side quantized widths govern each edge cleanly.
    out.border = StyleValue::Length(0);
    for side in 0..4 {
        let (px, raw) = if side == 0 || side == 2 {
            (ROW_PX, ROW_RAW)
        } else {
            (COL_PX, COL_RAW)
        };
        if uniform > 0 || painted[side] > 0.0 {
            if out.border_style[side] == 0 {
                out.border_style[side] = 1;
            }
            out.border_width[side] = px.to_bits();
        } else {
            out.border_width[side] = 0.0f32.to_bits();
        }
        out.padding[side] = snap_cell(out.padding[side], px, raw);
        out.margin[side] = snap_cell(out.margin[side], px, raw);
    }
    // Gap: [row_gap, column_gap].
    out.gap[0] = snap_cell(out.gap[0], ROW_PX, ROW_RAW);
    out.gap[1] = snap_cell(out.gap[1], COL_PX, COL_RAW);
    out
}

/// In terminal mode, buttons size to their text caption in cells rather than a fixed
/// 44 px mobile touch target.
fn terminal_kind(kind: LayoutKind) -> LayoutKind {
    match kind {
        LayoutKind::Button
        | LayoutKind::Image
        | LayoutKind::Dialog
        | LayoutKind::Popover
        | LayoutKind::WebView
        | LayoutKind::Video
        | LayoutKind::NativeView
        | LayoutKind::Canvas
        | LayoutKind::Svg => LayoutKind::Container,
        other if other.is_form_control() => LayoutKind::Container,
        other => other,
    }
}

pub(crate) struct TerminalLayoutDriver(pub(crate) CoreLayoutDriver);

/// Full solver set (block + flex + grid) with terminal cell-quantized borders, spaces,
/// and button sizing (LLP 1211 D2).
pub fn driver_terminal() -> Box<dyn LayoutDriver> {
    let mut driver = crate::inspectable_driver();
    driver.set_terminal_tables();
    Box::new(TerminalLayoutDriver(driver))
}

/// Select extended measurement typography on a terminal layout driver (LLP 1211 D2).
pub fn with_typography(driver: Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, String> {
    let mut driver = (driver as Box<dyn core::any::Any>)
        .downcast::<TerminalLayoutDriver>()
        .map_err(|_| String::from("terminal typography requires the terminal layout driver"))?;
    crate::leaf::enable_typography(&mut driver.0);
    Ok(driver)
}

/// Install grid column templates on a terminal layout driver while preserving cell quantization.
pub fn install_grid_templates(
    driver: Box<dyn LayoutDriver>,
    rows: BTreeMap<u32, Vec<Track>>,
) -> Result<Box<dyn LayoutDriver>, String> {
    let driver = (driver as Box<dyn core::any::Any>)
        .downcast::<TerminalLayoutDriver>()
        .map_err(|_| String::from("terminal grid templates require the terminal layout driver"))?;
    Ok(Box::new(TerminalLayoutDriver(driver.0.with_columns(rows))))
}

macro_rules! forward_driver {
    ($(fn $name:ident(&mut self $(, $arg:ident: $ty:ty)*) $(-> $ret:ty)?;)*) => {
        $(
            fn $name(&mut self $(, $arg: $ty)*) $(-> $ret)? {
                self.0.$name($($arg),*)
            }
        )*
    };
}

impl LayoutDriver for TerminalLayoutDriver {
    fn retire(self: Box<Self>) -> LayoutRetirement {
        Box::new(self.0).retire()
    }
    fn mount(
        &mut self,
        id: SlotId,
        parent: Option<SlotId>,
        kind: LayoutKind,
        style: &ComputedStyle,
        text: &str,
        root_space: Option<Constraints>,
    ) -> Result<bool, CoreFault> {
        let style = quantize_terminal_style(style);
        self.0
            .mount(id, parent, terminal_kind(kind), &style, text, root_space)
    }
    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault> {
        let style = quantize_terminal_style(style);
        self.0.set_style(id, &style)
    }
    fn set_kind(&mut self, id: SlotId, kind: LayoutKind) -> Result<(), CoreFault> {
        self.0.set_kind(id, terminal_kind(kind))
    }
    fn flush<'a>(
        &'a mut self,
        text: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a> {
        self.0.flush(text, emit)
    }
    fn flush_sync(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> Result<DriverStats, CoreFault> {
        self.0.flush_sync(text, emit)
    }
    forward_driver! {
        fn begin(&mut self);
        fn commit(&mut self) -> bool;
        fn rollback(&mut self) -> Option<u64>;
        fn set_text_source(&mut self, text: &TextSource);
        fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault>;
        fn place_before(&mut self, id: SlotId, parent: SlotId, before: Option<SlotId>) -> Result<(), CoreFault>;
        fn set_text(&mut self, id: SlotId, text: &str) -> Result<bool, CoreFault>;
        fn set_text_runs(&mut self, id: SlotId, runs: Option<Box<[OwnedTextRun]>>) -> Result<(), CoreFault>;
        fn set_intrinsic_size(&mut self, id: SlotId, size: Option<(f32, f32)>) -> Result<(), CoreFault>;
        fn set_table_span(&mut self, id: SlotId, row: bool, span: Option<u32>) -> Result<(), CoreFault>;
        fn set_text_reservation(&mut self, id: SlotId, reservation: Option<&str>) -> Result<(), CoreFault>;
        fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault>;
        fn set_insets(&mut self, insets: [i32; 4]) -> Result<(), CoreFault>;
        fn set_root_font(&mut self, body: BodyFont) -> Result<bool, CoreFault>;
        fn set_env(&mut self, env: &LayoutEnv) -> Result<(), CoreFault>;
        fn set_owner(&mut self, id: SlotId, owner: Option<OwnerBlock>, container: Option<(i32, Option<i32>)>);
        fn set_covered(&mut self, id: SlotId, covered: bool) -> Result<(), CoreFault>;
    }
}
