//! Windowed Android lists use the scene's outstanding requests (LLP 1172.002.001).
use crate::Session;
use exact_engine_api::{placement_observation, scroll_observation, Engine, Event, Verdict};
use exact_scene::{ScrollExtent, ScrollPlacement, Target};

impl Session {
    /// The mounted children can end before the list's trailing padding.
    pub(crate) fn list_extent_height(&self, id: u32) -> Option<f32> {
        self.engine.list_placement(id)?;
        let (extent, _) = self.snapshot.row::<ScrollExtent>(id)?;
        Some(extent.height)
    }

    /// Include the mount even before its first request. A drag on a start-aligned
    /// list can precede both the first prepend and the first pin at the end.
    pub(crate) fn encode_placements(&self, buf: &mut Vec<u8>) {
        let start = buf.len();
        buf.extend_from_slice(b"EXLP");
        buf.extend_from_slice(&0u32.to_le_bytes());
        let mut count = 0u32;
        for &id in self.prev_quiet.keys() {
            if self.engine.list_placement(id).is_none() {
                continue;
            }
            let Some(item) = self.snapshot.item(id) else {
                continue;
            };
            count += 1;
            buf.extend_from_slice(&id.to_le_bytes());
            buf.extend_from_slice(&item.node.generation.to_le_bytes());
            if let Some((row, _)) = self.snapshot.row::<ScrollPlacement>(id) {
                buf.extend_from_slice(&row.sequence.to_le_bytes());
                buf.extend_from_slice(&row.input_epoch.to_le_bytes());
                buf.extend_from_slice(&row.kind.to_le_bytes());
                buf.extend_from_slice(&row.run.to_le_bytes());
                buf.extend_from_slice(&row.total.to_le_bytes());
            } else {
                buf.extend_from_slice(&0u32.to_le_bytes());
            }
        }
        buf[start + 4..start + 8].copy_from_slice(&count.to_le_bytes());
    }

    pub(crate) fn placement_answer(&mut self, target: Target, ack: exact_core_plan::PlacementAck) {
        let h = self.snapshot.header;
        let (record, value) = placement_observation(
            h.session,
            h.generation,
            target,
            [ack.sequence, ack.epoch, ack.run],
            ack.applied,
            ack.offset,
            ack.cancelled,
        );
        if self.engine.post(Event::Observed { record, value }) == Verdict::Queued {
            self.drain_engine();
        }
    }

    pub(crate) fn list_scroll(
        &mut self,
        target: Target,
        offset: f64,
        maximum: f64,
        live: bool,
        completed: bool,
        now_ms: u64,
    ) {
        let h = self.snapshot.header;
        let (record, value) =
            scroll_observation(h.session, h.generation, target, offset, maximum, completed);
        if self.engine.post(Event::Observed { record, value }) == Verdict::Queued {
            self.engine.set_scroll_interactive(live);
            self.drain_engine();
            self.engine.set_scroll_interactive(false);
            self.pump_loader(now_ms);
        }
    }
}

#[cfg(all(test, exact_android_canvas))]
#[path = "placement_tests.rs"]
mod tests;
