//! A child subscribes once, under the exact set of inputs it inherits. Every
//! member of a selected list consumes the change, even if several inputs changed.
use super::*;
use crate::slot::{try_box, CompactSlot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Subscribers {
    #[default]
    Empty,
    One((u16, SlotId)),
    Many(Box<[Vec<(u16, SlotId)>; 1]>),
}

const _: () = assert!(core::mem::size_of::<Subscribers>() <= 16);

impl Subscribers {
    pub(super) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(match self {
            Self::Empty => Self::Empty,
            Self::One(pair) => Self::One(*pair),
            Self::Many(boxed) => {
                let mut heads = Vec::new();
                heads.try_reserve_exact(boxed[0].len())?;
                heads.extend_from_slice(&boxed[0]);
                Self::Many(try_box(heads)?)
            }
        })
    }
    fn entries(&self) -> &[(u16, SlotId)] {
        match self {
            Self::Empty => &[],
            Self::One(pair) => core::slice::from_ref(pair),
            Self::Many(boxed) => &boxed[0],
        }
    }
    fn head(&self, mask: u16) -> Option<SlotId> {
        let entries = self.entries();
        entries
            .binary_search_by_key(&mask, |r| r.0)
            .ok()
            .map(|i| entries[i].1)
    }
    fn set(&mut self, mask: u16, head: Option<SlotId>) -> Result<(), CoreFault> {
        let index = self.entries().binary_search_by_key(&mask, |r| r.0);
        match (index, head) {
            (Ok(i), Some(id)) => match self {
                Self::Empty => unreachable!(),
                Self::One(pair) => pair.1 = id,
                Self::Many(boxed) => boxed[0][i].1 = id,
            },
            (Ok(i), None) => match self {
                Self::Empty => unreachable!(),
                Self::One(_) => *self = Self::Empty,
                Self::Many(boxed) => {
                    boxed[0].remove(i);
                    if let [pair] = boxed[0].as_slice() {
                        *self = Self::One(*pair);
                    }
                }
            },
            (Err(i), Some(id)) => match self {
                Self::Empty => *self = Self::One((mask, id)),
                Self::One(pair) => {
                    let mut heads = Vec::new();
                    heads.try_reserve_exact(2)?;
                    heads.push(*pair);
                    heads.insert(i, (mask, id));
                    *self = Self::Many(try_box(heads)?);
                }
                Self::Many(boxed) => {
                    boxed[0].try_reserve(1)?;
                    boxed[0].insert(i, (mask, id));
                }
            },
            (Err(_), None) => {}
        }
        Ok(())
    }
}
impl LayoutSeam {
    pub(super) fn subscribe(
        &mut self,
        id: SlotId,
        old: u16,
        new: u16,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if old == new {
            return Ok(());
        }
        let Some(parent) = self.row(id)?.parent else {
            return Ok(());
        };
        if old != 0 {
            let row = self.row(id)?;
            let (prev, next) = (row.inherit_prev.get(), row.inherit_next.get());
            if let Some(prev) = prev {
                self.edit(prev, j)?.inherit_next = CompactSlot::from_option(next);
            } else {
                self.edit(parent, j)?.subscribers.set(old, next)?;
            }
            if let Some(next) = next {
                self.edit(next, j)?.inherit_prev = CompactSlot::from_option(prev);
            }
        }
        let head = if new == 0 {
            None
        } else {
            let head = self.row(parent)?.subscribers.head(new);
            if let Some(next) = head {
                self.edit(next, j)?.inherit_prev = CompactSlot::some(id);
            }
            self.edit(parent, j)?.subscribers.set(new, Some(id))?;
            head
        };
        let row = self.edit(id, j)?;
        row.inherit_prev = CompactSlot::NONE;
        row.inherit_next = CompactSlot::from_option(head);
        Ok(())
    }

    pub(super) fn enqueue_readers(
        &self,
        heads: &Subscribers,
        changes: u16,
        todo: &mut Vec<SlotId>,
    ) -> Result<(), CoreFault> {
        if changes == 0 {
            return Ok(());
        }
        for &(mask, head) in heads.entries() {
            if mask & changes == 0 {
                continue;
            }
            let mut child = Some(head);
            while let Some(id) = child {
                todo.try_reserve(1)?;
                todo.push(id);
                child = self.row(id)?.inherit_next.get();
            }
        }
        Ok(())
    }
}
