//! A plain text root fills its viewport's width and has no children or edges.
//! Its one measured leaf therefore settles the entire layout.
use super::{font_size, ComputedStyle, CoreFault, DriverText, LayoutKind, SlotId, TextEdit};
use alloc::boxed::Box;
use core::task::Poll;
use exact_core::layout_seam::{
    Constraints, DriverStats, FontSize, LayoutDelta, LayoutDriver, LayoutFlush, LayoutRefusalKey,
    LayoutRetirement, MeasureFont, Rect, TextSource,
};

pub fn driver_text_root() -> Box<dyn LayoutDriver> {
    Box::<TextRoot>::default()
}

#[derive(Clone)]
struct Label {
    id: SlotId,
    text: DriverText,
    font: FontSize,
    width: i32,
    dirty: bool,
    published: Option<LayoutDelta>,
}

#[derive(Default)]
struct TextRoot {
    label: Option<Label>,
    before: Option<Label>,
    edit: Option<TextEdit>,
    grid: bool,
}

impl TextRoot {
    fn label(&mut self, id: SlotId) -> Result<&mut Label, CoreFault> {
        self.label
            .as_mut()
            .filter(|l| l.id == id)
            .ok_or(CoreFault::StaleSlot)
    }
}

impl LayoutDriver for TextRoot {
    fn retire(self: Box<Self>) -> LayoutRetirement {
        Box::new(|| true)
    }

    fn set_text_source(&mut self, source: &TextSource) {
        self.grid = source.uses_default_grid();
    }

    fn begin(&mut self) {
        self.before = self.label.clone();
    }

    fn commit(&mut self) -> bool {
        self.before = None;
        true
    }

    fn rollback(&mut self) -> Option<u64> {
        self.edit = None;
        self.label = self.before.take();
        Some(1)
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
        if parent.is_some() || kind != LayoutKind::Text || self.label.is_some() {
            return Err(CoreFault::InvalidPlan);
        }
        let Poll::Ready(value) =
            TextEdit::poll(&mut self.edit, "mount", id, text, None, self.grid)?
        else {
            return Ok(false);
        };
        self.label = Some(Label {
            id,
            text: value.ok_or(CoreFault::InvalidPlan)?,
            font: font_size(kind, style),
            width: root_space.ok_or(CoreFault::InvalidPlan)?.width,
            dirty: true,
            published: None,
        });
        Ok(true)
    }

    fn unmount(&mut self, id: SlotId) -> Result<bool, CoreFault> {
        self.label(id)?;
        self.label = None;
        Ok(true)
    }

    fn place_before(&mut self, _: SlotId, _: SlotId, _: Option<SlotId>) -> Result<(), CoreFault> {
        Err(CoreFault::InvalidPlan)
    }

    fn set_kind(&mut self, _: SlotId, _: LayoutKind) -> Result<(), CoreFault> {
        Err(CoreFault::InvalidPlan)
    }

    fn set_text(&mut self, _: SlotId, _: &str) -> Result<bool, CoreFault> {
        Err(CoreFault::InvalidPlan)
    }

    fn set_root_font(&mut self, _: exact_core::style_ir::BodyFont) -> Result<bool, CoreFault> {
        // There are no rem lengths. The core sends the inherited font through set_style.
        Ok(false)
    }

    fn set_style(&mut self, id: SlotId, style: &ComputedStyle) -> Result<(), CoreFault> {
        let label = self.label(id)?;
        let next = font_size(LayoutKind::Text, style);
        label.dirty |= label.font != next;
        label.font = next;
        Ok(())
    }

    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    fn remeasure_text(&mut self) {
        if let Some(label) = &mut self.label {
            label.dirty = true;
        }
    }

    fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        let label = self.label(id)?;
        label.dirty |= label.width != space.width;
        label.width = space.width;
        Ok(())
    }

    fn flush<'a>(
        &'a mut self,
        text: &'a TextSource,
        emit: &'a mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> LayoutFlush<'a> {
        Box::pin(async move { self.flush_sync(text, emit) })
    }

    fn flush_sync(
        &mut self,
        text: &TextSource,
        emit: &mut dyn FnMut(LayoutDelta) -> Result<(), CoreFault>,
    ) -> Result<DriverStats, CoreFault> {
        let Some(label) = self.label.as_mut().filter(|l| l.dirty) else {
            return Ok(DriverStats::default());
        };
        let font = MeasureFont {
            size: label.font,
            typography: None,
            runs: None,
        };
        let m = super::leaf::text_at_width(&label.text, text, font, label.width, || Ok(None))
            .map_err(|_| CoreFault::LayoutRefused(LayoutRefusalKey::Leaf))?;
        let delta = LayoutDelta {
            id: label.id,
            rect: Rect {
                x: 0,
                y: 0,
                width: label.width,
                height: m.height,
            },
            baseline: m.baseline,
            first_line: m.baseline,
            participates: true,
            interior: None,
        };
        if label.published != Some(delta) {
            emit(delta)?;
            label.published = Some(delta);
        }
        label.dirty = false;
        Ok(DriverStats {
            solver_work: 1,
            nodes_revalidated: 1,
            host_measurements: 1,
            #[cfg(debug_assertions)]
            measured_leaf_questions: 1,
            ..DriverStats::default()
        })
    }
}
