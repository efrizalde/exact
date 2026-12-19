use super::*;
use crate::CoreLayoutDriver;

impl CoreLayoutDriver {
    pub(crate) fn refresh_select(&mut self, id: SlotId, key: NodeKey) {
        self.refresh_leaf(id, key);
        // A column can reuse the previous cross size when the control's height is unchanged.
        if let Some(parent) = self.job.tree().parent(key) {
            self.job.mark_dirty(parent);
        }
    }

    /// Each option can become the title without changing the pop-up's size.
    pub(super) fn option_labels(&self, id: SlotId, kind: LayoutKind) -> Option<Rc<str>> {
        if kind != LayoutKind::Select || !self.native_button_sizing {
            return None;
        }
        let select = self.nodes.find(&crate::slot_key(id))?;
        let current = self.reservations.get(&id).map_or("", |s| s.as_ref());
        let mut matched = false;
        let mut labels = String::new();
        for child in select.captions.iter().flat_map(|ids| ids.iter()) {
            let Some(option) = self.nodes.find(&crate::slot_key(*child)) else {
                continue;
            };
            let value = self
                .reservations
                .get(child)
                .filter(|s| !s.is_empty())
                .map_or(&*option.text, |s| s.as_ref());
            matched |= current == value;
            let title = match (&*option.text, value) {
                ("", "") => continue,
                ("", value) => value,
                (label, _) => label,
            };
            labels.push_str(title);
            labels.push('\n');
        }
        if !matched {
            labels.push_str(current);
        }
        Some(Rc::from(labels))
    }
}

impl CoreLeaf {
    pub(super) fn select_size(
        &self,
        default: [i32; 2],
        font: MeasureFont<'_>,
    ) -> Result<[i32; 2], LeafFailure> {
        if self.kind != LayoutKind::Select {
            return Ok(default);
        }
        if let Some((m, _)) = self.intrinsic.get() {
            return Ok([m.width, m.height]);
        }
        let Some((w, h)) = self.reservation_bounds(&self.measurer.borrow(), font)? else {
            return Ok(default);
        };
        // UIKit can add title insets for some scripts even with zero configured insets.
        let m = Measurement {
            width: default[0].max(w.saturating_add(40 * 64)),
            height: default[1].max(h),
            ..Measurement::default()
        };
        self.intrinsic.set(Some((m, None)));
        Ok([m.width, m.height])
    }
}
