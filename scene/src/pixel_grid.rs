//! Place scene boxes on physical pixels without changing layout or scroll offsets.
use super::{IdMap, Snapshot};
use alloc::vec::Vec;

/// A display's snapped placements. A parent keeps its fractional layout origin so
/// rounding local coordinates cannot accumulate down a chain of nested boxes.
#[derive(Default)]
pub struct PixelGrid {
    scale: f64,
    origins: IdMap<u32, [f64; 2]>,
    stack: Vec<u32>,
    changed: Vec<u32>,
}

// Half a pixel belongs to the next pixel even to the left of the window.
fn nearest(value: f64) -> f64 {
    let fraction = value % 1.;
    if fraction >= 0.5 {
        value - fraction + 1.
    } else if fraction < -0.5 {
        value - fraction - 1.
    } else {
        value - fraction
    }
}

impl PixelGrid {
    fn origin(&self, s: &Snapshot, id: u32) -> Option<[f64; 2]> {
        let [x, y] = match s.parent(id) {
            Some(p) => *self.origins.get(&p)?,
            None => [0., 0.],
        };
        let node = &s.item(id)?.node;
        // Discard only translations exact on both the 1/64-point layout grid
        // and the display grid. At 2x, even a half point carries the whole subtree.
        Some([x + f64::from(node.x), y + f64::from(node.y)].map(|p| {
            if self.scale == 2. {
                p - nearest(2. * p) * 0.5
            } else if self.scale % 1. == 0. {
                p - nearest(p)
            } else {
                p
            }
        }))
    }

    /// Run after a successful apply. Supply the nodes whose local frame or
    /// parent changed. Return the placements invalidated by inherited changes.
    pub fn update(
        &mut self,
        s: &Snapshot,
        whole: bool,
        scale: f64,
        dirty: &[u32],
        removed: impl IntoIterator<Item = u32>,
    ) -> &[u32] {
        self.changed.clear();
        let scale = if scale.is_finite() && scale > 0. { scale } else { 1. };
        if whole || scale != self.scale {
            self.scale = scale;
            self.origins.clear();
            self.stack.extend(s.roots());
            while let Some(id) = self.stack.pop() {
                let xy = self.origin(s, id).expect("validated scene preorder");
                self.origins.insert(id, xy);
                if !whole {
                    self.changed.push(id);
                }
                self.stack.extend(&s.item(id).unwrap().children);
            }
            return &self.changed;
        }
        for id in removed {
            self.origins.remove(&id);
        }
        // Invalidate before resolving anything. A changed descendant can precede
        // its parent in a delta. Removing an origin also marks the node visited.
        for &id in dirty {
            if self.origins.get(&id).copied() != self.origin(s, id) {
                self.stack.push(id);
            }
        }
        while let Some(id) = self.stack.pop() {
            if self.origins.remove(&id).is_some() {
                if let Some(item) = s.item(id) {
                    self.changed.push(id);
                    self.stack.extend(&item.children);
                }
            }
        }
        for &id in dirty.iter().chain(&self.changed) {
            if self.origins.contains_key(&id) || s.item(id).is_none() {
                continue;
            }
            let mut at = Some(id);
            while let Some(i) = at {
                if self.origins.contains_key(&i) {
                    break;
                }
                self.stack.push(i);
                at = s.parent(i);
            }
            while let Some(i) = self.stack.pop() {
                let xy = self.origin(s, i).expect("validated scene ancestry");
                self.origins.insert(i, xy);
            }
        }
        &self.changed
    }

    /// The rectangle is relative to the actual mount parent, which may skip
    /// viewless nodes. Snap both absolute edges before taking their difference.
    pub fn frame(&self, parent: Option<u32>, rect: [f64; 4]) -> [f64; 4] {
        let scale = self.scale;
        if scale == 0. {
            return rect;
        }
        let [px, py] = parent.and_then(|id| self.origins.get(&id)).copied().unwrap_or_default();
        let [x, y, w, h] = rect;
        let pixel = |p: f64| nearest(nearest(p * 64.) * scale / 64.);
        let (l, t) = (pixel(px + x), pixel(py + y));
        [
            (l - pixel(px)) / scale,
            (t - pixel(py)) / scale,
            (pixel(px + x + w) - l) / scale,
            (pixel(py + y + h) - t) / scale,
        ]
    }
}

#[cfg(test)]
#[path = "pixel_grid_tests.rs"]
mod tests;
