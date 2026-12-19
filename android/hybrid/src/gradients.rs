//! Resolve the scene's light and dark ramps before sending them to the canvas.

use crate::delta::{rgba_to_argb, MASK_ALL, MASK_PAINT};
use exact_scene::{LinearGradient, Revision, Table};
use std::collections::BTreeMap;

const GRADIENT_TAIL_MAGIC: u32 = 0x4558_4752;

impl crate::Session {
    pub(crate) fn encode_gradient_tail(
        &mut self,
        buf: &mut Vec<u8>,
        whole: bool,
        rev: Option<&Revision>,
        node_entries: &[(u32, u8)],
        ignore_colour_scope: bool,
    ) {
        let snapshot = &self.snapshot;
        let schemes = &mut self.gradient_schemes;
        let mut removals = Vec::new();
        if whole {
            schemes.clear();
        } else if let Some(rev) = rev {
            for removal in &rev.removals {
                let Some(Table::LinearGradient | Table::Node) = Table::of(removal.table) else {
                    continue;
                };
                let id = removal.key as u32;
                if snapshot.row::<LinearGradient>(id).is_none() && schemes.remove(&id).is_some() {
                    removals.push(id);
                }
            }
        }

        let mut upserts = BTreeMap::new();
        let mut consider = |id, force: bool| {
            let Some((row, _)) = snapshot.row::<LinearGradient>(id) else {
                return;
            };
            let dark =
                crate::material::effective_dark(snapshot, id, self.dark, ignore_colour_scope);
            // A scope change and a solid fill change both set MASK_PAINT. Only a
            // different ramp needs to cross the wire for an unchanged gradient.
            if !force
                && schemes
                    .get(&id)
                    .is_some_and(|&old| old == dark || row.light == row.dark)
            {
                return;
            }
            schemes.insert(id, dark);
            upserts.insert(id, (row, if dark { &row.dark } else { &row.light }));
        };
        if let Some(rev) = rev.filter(|_| !whole) {
            for row in &rev.gradients {
                consider(row.node, true);
            }
        }
        for &(id, mask) in node_entries {
            if mask & MASK_PAINT != 0 {
                consider(id, mask == MASK_ALL);
            }
        }
        if upserts.is_empty() && removals.is_empty() {
            return;
        }

        buf.extend_from_slice(&GRADIENT_TAIL_MAGIC.to_le_bytes());
        buf.push(u8::from(whole));
        buf.extend_from_slice(&(removals.len() as u32).to_le_bytes());
        for id in removals {
            buf.extend_from_slice(&id.to_le_bytes());
        }
        buf.extend_from_slice(&(upserts.len() as u32).to_le_bytes());
        for (id, (row, ramp)) in upserts {
            buf.extend_from_slice(&id.to_le_bytes());
            for v in [row.start_x, row.start_y, row.end_x, row.end_y] {
                buf.extend_from_slice(&v.to_le_bytes());
            }
            buf.push(ramp.count as u8);
            for stop in &ramp.stops[..ramp.count as usize] {
                buf.extend_from_slice(&stop.at.to_le_bytes());
                buf.extend_from_slice(&rgba_to_argb(stop.rgba).to_le_bytes());
            }
        }
    }
}
