use super::*;

/// Rare leaf metadata (live-time reservations, replaced natural sizes, native button chrome)
/// boxed lazily so plain text leaves pay one null pointer instead of 32 bytes inline.
pub(super) struct LeafExtras {
    pub(super) reservation: Option<Rc<str>>,
    pub(super) natural: Option<(f32, f32)>,
    pub(super) button_chrome: Option<ButtonChrome>,
}

impl CoreLeaf {
    #[inline(always)]
    pub(super) fn reservation(&self) -> Option<&str> {
        self.extras.as_deref()?.reservation.as_deref()
    }
    #[inline(always)]
    pub(super) fn natural(&self) -> Option<(f32, f32)> {
        self.extras.as_deref()?.natural
    }
    #[inline(always)]
    pub(super) fn button_chrome(&self) -> Option<ButtonChrome> {
        self.extras.as_deref()?.button_chrome
    }

    pub(super) fn reservation_bounds(
        &self,
        measurer: &TextSource,
        font: MeasureFont<'_>,
    ) -> Result<Option<(i32, i32)>, LeafFailure> {
        let Some(res) = self.reservation() else {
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
}

impl crate::CoreLayoutDriver {
    pub(crate) fn clear_reservation(&mut self, id: SlotId) {
        if self.reservations.contains_key(&id) {
            if self.txn_active && self.reservations_before.is_none() {
                self.reservations_before = Some(self.reservations.clone());
            }
            self.reservations.remove(&id);
        }
    }

    pub(crate) fn set_leaf_reservation(
        &mut self,
        id: SlotId,
        reservation: Option<&str>,
    ) -> Result<(), CoreFault> {
        let Some(meta) = self.nodes.find(&crate::slot_key(id)) else {
            return Ok(());
        };
        let kind = meta.kind;
        let popup = cfg!(exact_select_control) && kind == LayoutKind::Select;
        let editor = matches!(kind, LayoutKind::TextArea | LayoutKind::Field)
            && meta.style.content_sized_field();
        if !popup && !editor && !matches!(kind, LayoutKind::Text | LayoutKind::AbsentText) {
            return Ok(());
        }
        if self.reservations.get(&id).map(|s| s.as_ref()) == reservation {
            return Ok(());
        }
        let key = meta.leaf_key()?;
        if self.txn_active && self.reservations_before.is_none() {
            self.reservations_before = Some(self.reservations.clone());
        }
        match reservation {
            Some(text) => {
                self.reservations.insert(id, Rc::from(text));
            }
            None => {
                self.reservations.remove(&id);
            }
        }
        if popup || (cfg!(exact_select_control) && meta.is_caption) {
            self.mark_button_dirty(id);
        } else if let Some(key) = key {
            if !self.is_tier2_text(kind, &meta.style) {
                self.refresh_leaf(id, key);
            }
        }
        Ok(())
    }
}
