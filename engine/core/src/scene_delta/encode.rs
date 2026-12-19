use super::{EditRecord, Page, SceneDelta, StoredEdit, Tree, ROOT_SHIFT};
use crate::{shared::Handle, slot::SlotId, CoreFault};
use alloc::vec::Vec;

// The root and each child consume one nibble of a slot number.
const LEVELS: usize = ROOT_SHIFT as usize / 4 + 1;
pub(super) struct TreeCursor<'a, T> {
    tree: &'a Tree<T>,
    stack: [Option<(Handle<Page<T>>, usize)>; LEVELS],
    depth: usize,
}

impl<'a, T: Clone> TreeCursor<'a, T> {
    pub(super) fn new(tree: &'a Tree<T>) -> Self {
        let mut stack = [const { None }; LEVELS];
        stack[0] = tree.root.as_ref().map(|link| (link.page.clone(), 0));
        Self {
            tree,
            stack,
            depth: usize::from(tree.root.is_some()),
        }
    }

    pub(super) fn next_mapped<R>(&mut self, map: impl FnOnce(&T) -> R) -> Option<R> {
        while self.depth != 0 {
            let top = self.depth - 1;
            let (page, next) = self.stack[top].as_mut().unwrap();
            let child = match &*page.get() {
                Page::Branch(links) => links[*next..].iter().find_map(|link| {
                    *next += 1;
                    link.as_ref().map(|child| child.page.clone())
                }),
                Page::Leaf { occupied, rows } => {
                    let remaining = occupied.checked_shr(*next as u32).unwrap_or(0);
                    if remaining != 0 {
                        let at = *next + remaining.trailing_zeros() as usize;
                        *next = at + 1;
                        let row = rows[at].as_ref().expect("occupied row");
                        return Some(map(&self.tree.read_row(row)));
                    }
                    None
                }
            };
            if let Some(child) = child {
                self.stack[self.depth] = Some((child, 0));
                self.depth += 1;
            } else {
                self.stack[top] = None;
                self.depth -= 1;
            }
        }
        None
    }
}

impl SceneDelta {
    pub fn encode(&self) -> Result<Vec<u8>, CoreFault> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(self.pending.bytes)?;
        let mut fault = Ok(());
        self.pending.edits.for_each_while(|record| {
            if let Err(err) = self.encode_record(record, &mut bytes) {
                fault = Err(err);
                return false;
            }
            true
        });
        fault?;
        if let Some(children) = &self.pending.children {
            children.for_each_while(|splices| {
                splices.encode_into(&mut bytes);
                true
            });
        }
        #[cfg(test)]
        if self.unwritten_border {
            return Ok(bytes);
        }
        debug_assert_eq!(bytes.len(), self.pending.bytes);
        Ok(bytes)
    }

    fn encode_record(&self, record: &EditRecord, bytes: &mut Vec<u8>) -> Result<(), CoreFault> {
        let is_updated = matches!(record.edit, StoredEdit::Updated(_));
        let has_splice = !record.directed && (!is_updated || record.promoted);
        let id = match &record.edit {
            StoredEdit::Created(h) | StoredEdit::Updated(h) => {
                h.read(|n| -> Result<SlotId, CoreFault> {
                    let fields = if n.properties.present() { 0x80 } else { 0 };
                    let (ext_bits, beside) =
                        if n.layout.is_some() && (record.extended & !EditRecord::ORIGINAL) != 0 {
                            self.extended(n.id)
                        } else {
                            (0, None)
                        };
                    let mut tag = fields;
                    if let Some(layout) = n.layout {
                        if layout.precise.is_some() {
                            tag |= 0x20;
                        }
                        if layout.has_presentation() {
                            tag |= 0x40;
                        }
                        if ext_bits != 0 {
                            tag |= 0x10;
                        }
                    }
                    tag |= match (&record.edit, has_splice, n.layout.is_some()) {
                        (StoredEdit::Created(_), false, true) => 7,
                        (StoredEdit::Created(_), false, false) => 6,
                        (StoredEdit::Updated(_), true, _) => 10,
                        (StoredEdit::Created(_), true, true) => 4,
                        (StoredEdit::Updated(_), false, true) => 5,
                        (StoredEdit::Created(_), true, false) => 1,
                        (StoredEdit::Updated(_), false, false) => 2,
                        (StoredEdit::Removed(_), _, _) => unreachable!(),
                    };
                    bytes.push(tag);
                    bytes.extend_from_slice(&n.id.slot.to_le_bytes());
                    bytes.extend_from_slice(&n.id.generation.to_le_bytes());
                    bytes.extend_from_slice(
                        &u32::try_from(n.text.len())
                            .map_err(|_| CoreFault::OutOfBounds)?
                            .to_le_bytes(),
                    );
                    n.text.0.read(|v| bytes.extend_from_slice(v.as_bytes()));
                    if let Some(layout) = n.layout {
                        let parent = layout.parent.unwrap_or(SlotId {
                            slot: u32::MAX,
                            generation: 0,
                        });
                        bytes.extend_from_slice(&parent.slot.to_le_bytes());
                        bytes.extend_from_slice(&parent.generation.to_le_bytes());
                        for v in [
                            layout.rect.x,
                            layout.rect.y,
                            layout.rect.width,
                            layout.rect.height,
                            layout.baseline,
                            if layout.text.precise_size == 0 {
                                layout.font_size
                            } else {
                                layout.text.precise_size as i32
                            },
                        ] {
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                        bytes.extend_from_slice(&layout.color.to_le_bytes());
                        bytes.extend_from_slice(&[layout.direction as u8, layout.display as u8]);
                        if layout.has_presentation() {
                            bytes.extend_from_slice(&[
                                layout.text.flags(),
                                layout.text.alignment,
                                layout.appearance | u8::from(layout.relative) << 2,
                            ]);
                            bytes.extend_from_slice(&layout.text.weight.to_le_bytes());
                            let start = layout.text.start;
                            if start != Default::default() {
                                bytes.push(u8::from(start.weight_said) | start.leading_flags());
                                bytes.extend_from_slice(&start.weight.to_le_bytes());
                                bytes.extend_from_slice(&start.leading.to_le_bytes());
                            }
                            layout
                                .text
                                .face
                                .encode(layout.text.ink_flags(), layout.dark, bytes);
                        }
                        if let Some(frame) = layout.precise {
                            for v in frame.bits() {
                                bytes.extend_from_slice(&v.to_le_bytes());
                            }
                        }
                        #[cfg(exact_typography)]
                        bytes.extend_from_slice(&layout.content_baseline.to_le_bytes());
                        if ext_bits != 0 {
                            let beside = beside.unwrap_or_default();
                            bytes.push(ext_bits);
                            if ext_bits & 1 != 0 {
                                let border = beside.border;
                                for w in border.widths {
                                    bytes.extend_from_slice(&w.to_le_bytes());
                                }
                                for (light, dark) in border.colours {
                                    bytes.extend_from_slice(&light.to_le_bytes());
                                    bytes.extend_from_slice(&dark.to_le_bytes());
                                }
                                bytes.push(border.roles);
                            }
                            if let Some(s) = beside.scroll().filter(|_| ext_bits & 2 != 0) {
                                for v in [
                                    s.left,
                                    s.top,
                                    s.width,
                                    s.height,
                                    s.overflow_width,
                                    s.overflow_height,
                                    s.overflow_bottom,
                                ] {
                                    bytes.extend_from_slice(&v.to_le_bytes());
                                }
                            }
                            if ext_bits & 4 != 0 {
                                let t = beside.typography;
                                bytes.extend_from_slice(&t.spacing.to_le_bytes());
                                bytes.extend_from_slice(&t.clamp.to_le_bytes());
                                bytes.extend_from_slice(&[t.whitespace, t.overflow, t.decoration]);
                            }
                            if let Some(interactive) = beside.interactive {
                                bytes.push(interactive.into());
                            }
                            if ext_bits & 64 != 0 {
                                bytes.extend_from_slice(&beside.paint_body.to_le_bytes());
                            }
                        }
                    }
                    n.properties.encode(bytes);
                    Ok(n.id)
                })?
            }
            StoredEdit::Removed(id) => {
                bytes.push(if has_splice { 3 } else { 8 });
                bytes.extend_from_slice(&id.slot.to_le_bytes());
                bytes.extend_from_slice(&id.generation.to_le_bytes());
                *id
            }
        };
        if has_splice {
            let index = self.head.nodes.rank(id.slot)
                - self.head.directed.as_ref().map_or(0, |t| t.rank(id.slot));
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        Ok(())
    }
}
