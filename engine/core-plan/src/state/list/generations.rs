//! Collection view numbers and core slots have separate lifetimes. A mount takes the
//! generation after the one most lately retired: a row's content then its wrapper, then
//! the spacers, and last the departed subtrees retire in the order they left.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

#[derive(Clone, Default)]
pub(in crate::state) struct Mounts {
    retired: Vec<u32>,
    pub(in crate::state) live: BTreeMap<SlotId, u32>,
}

#[derive(Default)]
pub(super) struct Walk {
    pending: Vec<SlotId>,
}

impl Walk {
    pub(super) fn subtree<'a, 's>(
        &'a mut self,
        turn: &'a Turn<'s>,
        root: SlotId,
    ) -> impl Iterator<Item = SlotId> + use<'a, 's> {
        self.pending.clear();
        self.pending.push(root);
        core::iter::from_fn(move || {
            let node = self.pending.pop()?;
            if let Some(children) = turn.collection(node) {
                let start = self.pending.len();
                self.pending.extend(children.iter());
                self.pending[start..].reverse();
            }
            Some(node)
        })
    }
}

impl Mounts {
    pub(super) fn keep_or_take(&mut self, node: SlotId) {
        if !self.live.contains_key(&node) {
            self.take(node);
        }
    }

    /// The generation after the last is 1, and never zero: no mount is refused for its
    /// number.
    fn take(&mut self, node: SlotId) {
        let generation = match self.retired.pop().unwrap_or(0).wrapping_add(1) {
            0 => 1,
            next => next,
        };
        self.live.insert(node, generation);
    }
    fn retire(&mut self, removed: &[SlotId]) {
        for node in removed {
            self.retired.push(self.live.remove(node).unwrap_or(1));
        }
    }
    pub(super) fn exchange(
        &mut self,
        mounted: &mut [Mounted],
        mut inserted: Vec<SlotId>,
        retired: &[SlotId],
        walk: &mut Walk,
        turn: &Turn<'_>,
    ) {
        // Inserts follow the final order of children without a slot. Keep
        // the spacers in the receipt until the rows have their generations.
        let mut vacant = mounted.iter_mut().filter(|m| m.slot.is_none());
        inserted.retain(|&id| {
            let m = vacant.next().expect("inserted wrapper");
            m.slot = Some(id);
            if matches!(m.child, Child::Space(..)) {
                return true;
            }
            for node in walk.subtree(turn, id).skip(1) {
                self.take(node);
            }
            self.take(id);
            false
        });
        debug_assert!(vacant.next().is_none());
        for id in inserted {
            self.take(id);
        }
        self.retire(retired);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshing_retained_rows_keeps_their_slots_without_reading_the_order_again() {
        let plan = contract::compile(r##"component App:
  state rows: number[] = []
  state tint = false
  action load(data: number[]):
    rows = data
  action change:
    tint = !tint
  view:
    list listStyle="none" virtualized=true estimated-item-height=24 height=360 width=120 testId="list":
      for i in rows key=i:
        view height=24 background-color=(tint ? "#ffffff" : "#000000")
"##).unwrap();
        let mut s = crate::boot(&plan, 1, Constraints::new(120 * 64, 360 * 64)).unwrap();
        let id = s.target("list").unwrap();
        let data = Value::list((0..200).map(|i| Value::Number(i as f64)).collect());
        s.action(exact_plan::ActionsId(0), &[data]).unwrap();
        for offset in [1200., 1440., 1200.] {
            for _ in 0..5 {
                if s.report_window(id, offset).unwrap().measured {
                    break;
                }
            }
            let held = s.list(id).unwrap().mounts.live.clone();
            assert!(held.len() > 64);
            let before = s.core().order_counters(id).tree_steps;
            s.action(exact_plan::ActionsId(1), &[]).unwrap();
            assert_eq!(s.core().order_counters(id).tree_steps, before);
            let list = s.list(id).unwrap();
            assert_eq!(list.mounts.live, held);
            let order = s.reader().child_order(id);
            assert_eq!(order.len() as usize, list.mounted.len());
            for (at, m) in list.mounted.iter().enumerate() {
                assert_eq!(m.slot, order.get(at as u32));
            }
        }
    }

    /// The generation after the last is 1, as the current engine's slot wraps
    /// (`kernel/src/arena.rs`, `alloc`), and the turn that mounts it is not refused.
    #[test]
    fn the_generation_after_the_last_is_one() {
        let mut mounts = Mounts {
            retired: vec![u32::MAX, 7],
            live: BTreeMap::new(),
        };
        let [first, second] = [0, 1].map(|slot| SlotId {
            slot,
            generation: 0,
        });
        mounts.take(first);
        mounts.take(second);
        assert_eq!([mounts.live[&first], mounts.live[&second]], [8, 1]);
    }
}
